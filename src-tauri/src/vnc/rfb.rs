//! RFB protocol pieces (RFC 6143, plus VeNCrypt and the ExtendedDesktopSize extension):
//! the version and security handshake, client messages, and server-init parsing.

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use zeroize::Zeroizing;

use super::auth;
use super::decode::{MAX_DIM, Wire, protocol};
use crate::ssh::client::SessionError;

pub trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}
pub type BoxStream = Box<dyn Stream>;

/// 32 bpp, depth 24, little-endian true colour, red/green/blue at bits 0/8/16: pixels
/// arrive as R, G, B, x bytes.
pub const PIXEL_FORMAT: [u8; 16] = [32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 0, 8, 16, 0, 0, 0];

pub mod encoding {
    pub const RAW: i32 = 0;
    pub const COPY_RECT: i32 = 1;
    pub const RRE: i32 = 2;
    pub const HEXTILE: i32 = 5;
    pub const ZRLE: i32 = 16;
    pub const CURSOR: i32 = -239;
    pub const DESKTOP_SIZE: i32 = -223;
    pub const LAST_RECT: i32 = -224;
    pub const DESKTOP_NAME: i32 = -307;
    pub const EXTENDED_DESKTOP_SIZE: i32 = -308;
}

/// Encodings we accept, most preferred first.
pub const ENCODINGS: &[i32] = &[
    encoding::COPY_RECT,
    encoding::ZRLE,
    encoding::HEXTILE,
    encoding::RRE,
    encoding::RAW,
    encoding::CURSOR,
    encoding::EXTENDED_DESKTOP_SIZE,
    encoding::DESKTOP_SIZE,
    encoding::LAST_RECT,
    encoding::DESKTOP_NAME,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Version {
    V3_3,
    V3_7,
    V3_8,
}

impl Version {
    pub fn as_str(self) -> &'static str {
        match self {
            Version::V3_3 => "3.3",
            Version::V3_7 => "3.7",
            Version::V3_8 => "3.8",
        }
    }

    fn wire(self) -> &'static [u8; 12] {
        match self {
            Version::V3_3 => b"RFB 003.003\n",
            Version::V3_7 => b"RFB 003.007\n",
            Version::V3_8 => b"RFB 003.008\n",
        }
    }
}

/// The version to speak, from the server's "RFB xxx.yyy\n". Per RFC 6143 7.1.1, unknown
/// minor versions of 3 (UltraVNC's 3.4/3.6) are treated as 3.3; anything newer than 3.8
/// (Apple's 3.889) as 3.8.
pub fn parse_version(b: &[u8; 12]) -> Result<Version, SessionError> {
    let text = std::str::from_utf8(b).unwrap_or("");
    let parsed = text
        .strip_prefix("RFB ")
        .and_then(|t| t.strip_suffix('\n'))
        .and_then(|t| t.split_once('.'))
        .and_then(|(maj, min)| Some((maj.parse::<u32>().ok()?, min.parse::<u32>().ok()?)));
    match parsed {
        Some((3, 7)) => Ok(Version::V3_7),
        Some((3, m)) if m >= 8 => Ok(Version::V3_8),
        Some((3, _)) => Ok(Version::V3_3),
        Some((m, _)) if m > 3 => Ok(Version::V3_8),
        _ => Err(protocol("the server is not a VNC server")),
    }
}

pub mod security {
    pub const NONE: u8 = 1;
    pub const VNC_AUTH: u8 = 2;
    pub const VENCRYPT: u8 = 19;
    pub const APPLE_ARD: u8 = 30;
    /// UltraVNC's own types: 17 ("Ultra") and 112-117 (MS Logon, SecureVNC plugin and
    /// friends). None of them is standard, and none is VeNCrypt.
    pub fn is_ultravnc(t: u8) -> bool {
        t == 17 || (112..=117).contains(&t)
    }
}

/// VeNCrypt subtypes. The TLS* ones are anonymous TLS (no certificate, so no way to
/// know who is at the other end) and Plain is no TLS at all; only X509* are used.
pub mod vencrypt {
    pub const PLAIN: u32 = 256;
    pub const TLS_NONE: u32 = 257;
    pub const TLS_VNC: u32 = 258;
    pub const TLS_PLAIN: u32 = 259;
    pub const X509_NONE: u32 = 260;
    pub const X509_VNC: u32 = 261;
    pub const X509_PLAIN: u32 = 262;

    pub fn name(t: u32) -> &'static str {
        match t {
            PLAIN => "Plain",
            TLS_NONE => "TLSNone",
            TLS_VNC => "TLSVnc",
            TLS_PLAIN => "TLSPlain",
            X509_NONE => "X509None",
            X509_VNC => "X509Vnc",
            X509_PLAIN => "X509Plain",
            _ => "unknown",
        }
    }
}

/// Error kind for "the server offers no security we are allowed to use".
pub const INSECURE: &str = "insecure";

const ALLOW_HINT: &str = "Set the connection's security to \"Allow unencrypted\" to connect anyway (only on a trusted network or through an SSH tunnel).";

/// Picks a top-level security type. Encrypted VeNCrypt first; plain VNC authentication
/// or no authentication only if `allow_insecure`. `skip_vencrypt` is set on a retry
/// after VeNCrypt offered no usable (X.509) subtype.
pub fn choose_security(
    offered: &[u8],
    allow_insecure: bool,
    skip_vencrypt: bool,
) -> Result<u8, SessionError> {
    if offered.contains(&security::VENCRYPT) && !skip_vencrypt {
        return Ok(security::VENCRYPT);
    }
    let insecure = [security::VNC_AUTH, security::NONE]
        .into_iter()
        .find(|t| offered.contains(t));
    match insecure {
        Some(t) if allow_insecure => Ok(t),
        Some(_) => Err(SessionError::new(
            INSECURE,
            format!("The server offers only unencrypted VNC. {ALLOW_HINT}"),
        )),
        None if offered == [security::APPLE_ARD] => Err(SessionError::new(
            "unsupported",
            "The server requires Apple Remote Desktop sign-in, which is not supported. Enable \"VNC viewers may control screen with password\" in the Mac's Screen Sharing settings.",
        )),
        None if offered.iter().any(|&t| security::is_ultravnc(t)) => Err(SessionError::new(
            "unsupported",
            format!(
                "The server is UltraVNC and offers only its own security types ({offered:?}), such as its SecureVNC encryption plugin. Nightprowl encrypts VNC with VeNCrypt, which UltraVNC does not support. Use a VNC server with VeNCrypt (for example TigerVNC), or turn off UltraVNC's encryption plugin and reach it through an SSH tunnel with \"Allow unencrypted\"."
            ),
        )),
        None => Err(SessionError::new(
            "unsupported",
            format!("the server offers no supported security type ({offered:?})"),
        )),
    }
}

/// Picks an X.509 VeNCrypt subtype; `None` if only anonymous TLS or Plain is offered.
/// With a username, Plain (username and password) is preferred over VNC authentication.
pub fn choose_vencrypt(offered: &[u32], has_username: bool) -> Option<u32> {
    let order: &[u32] = if has_username {
        &[
            vencrypt::X509_PLAIN,
            vencrypt::X509_VNC,
            vencrypt::X509_NONE,
        ]
    } else {
        &[
            vencrypt::X509_VNC,
            vencrypt::X509_NONE,
            vencrypt::X509_PLAIN,
        ]
    };
    order.iter().copied().find(|t| offered.contains(t))
}

/// The error when VeNCrypt has no usable subtype and there is nothing to fall back to.
pub fn no_x509_error(offered: &[u32]) -> SessionError {
    let names: Vec<&str> = offered.iter().map(|&t| vencrypt::name(t)).collect();
    SessionError::new(
        INSECURE,
        format!(
            "The server offers only anonymous TLS ({}), which cannot verify the server. Give it an X.509 certificate (X509Vnc or X509Plain), or: {ALLOW_HINT}",
            names.join(", ")
        ),
    )
}

pub fn wire_err(e: &std::io::Error) -> SessionError {
    SessionError::new("network", format!("could not send to the server: {e}"))
}

pub async fn send<S: AsyncWrite + Unpin>(s: &mut S, bytes: &[u8]) -> Result<(), SessionError> {
    s.write_all(bytes).await.map_err(|e| wire_err(&e))?;
    s.flush().await.map_err(|e| wire_err(&e))
}

/// A server-supplied reason string (u32 length + text), shortened and cleaned for display.
pub async fn read_reason<R: AsyncRead + Unpin>(w: &mut Wire<R>) -> Result<String, SessionError> {
    let len = usize::try_from(w.u32().await?).unwrap_or(usize::MAX);
    let keep = len.min(1024);
    let text = w.bytes(keep).await?;
    w.skip(len - keep).await?;
    Ok(clean_text(&text))
}

/// Lossy UTF-8 without control characters.
pub fn clean_text(b: &[u8]) -> String {
    String::from_utf8_lossy(b)
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Version exchange. Returns the version both sides speak.
pub async fn handshake_version<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut S,
) -> Result<Version, SessionError> {
    let mut b = [0u8; 12];
    Wire { inner: &mut *s }.fill(&mut b).await?;
    let v = parse_version(&b)?;
    send(s, v.wire()).await?;
    Ok(v)
}

/// The server's offered security types (3.3: the one it picked).
pub async fn read_security_types<S: AsyncRead + Unpin>(
    s: &mut S,
    version: Version,
) -> Result<Vec<u8>, SessionError> {
    let mut w = Wire { inner: s };
    let types = if version == Version::V3_3 {
        let t = w.u32().await?;
        if t == 0 {
            Vec::new()
        } else {
            vec![u8::try_from(t).unwrap_or(0)]
        }
    } else {
        let n = w.u8().await?;
        w.bytes(usize::from(n)).await?
    };
    if types.is_empty() {
        let reason = read_reason(&mut w).await?;
        return Err(SessionError::new(
            "protocol",
            format!("the server refused the connection: {reason}"),
        ));
    }
    Ok(types)
}

/// VeNCrypt version 0.2 negotiation; returns the offered subtypes.
pub async fn vencrypt_subtypes<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut S,
) -> Result<Vec<u32>, SessionError> {
    let (major, minor) = {
        let mut w = Wire { inner: &mut *s };
        (w.u8().await?, w.u8().await?)
    };
    if (major, minor) < (0, 2) {
        return Err(SessionError::new(
            "unsupported",
            format!("the server's VeNCrypt {major}.{minor} is too old"),
        ));
    }
    send(s, &[0, 2]).await?;
    let mut w = Wire { inner: &mut *s };
    if w.u8().await? != 0 {
        return Err(protocol("the server refused VeNCrypt 0.2"));
    }
    let n = w.u8().await?;
    let mut types = Vec::with_capacity(usize::from(n));
    for _ in 0..n {
        types.push(w.u32().await?);
    }
    Ok(types)
}

/// Sends the chosen subtype and waits for the server to be ready for TLS.
pub async fn vencrypt_select<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut S,
    subtype: u32,
) -> Result<(), SessionError> {
    send(s, &subtype.to_be_bytes()).await?;
    let ready = Wire { inner: &mut *s }.u8().await?;
    if ready == 0 {
        return Err(protocol("the server could not start TLS"));
    }
    Ok(())
}

fn need_password() -> SessionError {
    SessionError::new("secret_required", "the server asks for a password")
}

/// VNC authentication (DES challenge-response).
pub async fn vnc_auth<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut S,
    password: Option<&Zeroizing<String>>,
) -> Result<(), SessionError> {
    let password = password.ok_or_else(need_password)?;
    let mut challenge = [0u8; auth::CHALLENGE_LEN];
    Wire { inner: &mut *s }.fill(&mut challenge).await?;
    let response = Zeroizing::new(auth::response(password, &challenge));
    send(s, &*response).await
}

/// VeNCrypt Plain inside TLS: username and password lengths, then both.
pub async fn plain_auth<S: AsyncWrite + Unpin>(
    s: &mut S,
    username: &str,
    password: Option<&Zeroizing<String>>,
) -> Result<(), SessionError> {
    let password = password.ok_or_else(need_password)?;
    let too_long = || SessionError::new("invalid", "the username or password is too long");
    let ulen = u32::try_from(username.len()).map_err(|_| too_long())?;
    let plen = u32::try_from(password.len()).map_err(|_| too_long())?;
    let mut msg = Zeroizing::new(Vec::with_capacity(8 + username.len() + password.len()));
    msg.extend_from_slice(&ulen.to_be_bytes());
    msg.extend_from_slice(&plen.to_be_bytes());
    msg.extend_from_slice(username.as_bytes());
    msg.extend_from_slice(password.as_bytes());
    send(s, &msg).await
}

/// Reads SecurityResult if this version sends one for this method.
pub async fn security_result<S: AsyncRead + Unpin>(
    s: &mut S,
    version: Version,
    authenticated: bool,
) -> Result<(), SessionError> {
    let sent = match version {
        Version::V3_8 => true,
        Version::V3_7 | Version::V3_3 => authenticated,
    };
    if !sent {
        return Ok(());
    }
    let mut w = Wire { inner: s };
    if w.u32().await? == 0 {
        return Ok(());
    }
    let reason = if version == Version::V3_8 {
        read_reason(&mut w).await.unwrap_or_default()
    } else {
        String::new()
    };
    Err(SessionError::new(
        "auth_failed",
        if reason.is_empty() {
            "the server rejected the sign-in".to_owned()
        } else {
            format!("the server rejected the sign-in ({reason})")
        },
    ))
}

pub struct ServerInit {
    pub width: u16,
    pub height: u16,
    pub name: String,
}

/// ClientInit (shared: other viewers stay connected) and ServerInit.
pub async fn init<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut S,
) -> Result<ServerInit, SessionError> {
    send(s, &[1]).await?;
    let mut w = Wire { inner: &mut *s };
    let width = w.u16().await?;
    let height = w.u16().await?;
    let mut format = [0u8; 16];
    w.fill(&mut format).await?;
    let name = read_reason(&mut w).await?;
    check_size(width, height)?;
    Ok(ServerInit {
        width,
        height,
        name,
    })
}

pub fn check_size(width: u16, height: u16) -> Result<(), SessionError> {
    if width == 0 || height == 0 || width > MAX_DIM || height > MAX_DIM {
        return Err(protocol(format!(
            "the server's desktop size {width}x{height} is not supported"
        )));
    }
    Ok(())
}

pub fn set_pixel_format() -> Vec<u8> {
    let mut m = vec![0, 0, 0, 0];
    m.extend_from_slice(&PIXEL_FORMAT);
    m
}

pub fn set_encodings(encodings: &[i32]) -> Vec<u8> {
    let mut m = vec![2, 0];
    m.extend_from_slice(&u16::try_from(encodings.len()).unwrap_or(0).to_be_bytes());
    for e in encodings {
        m.extend_from_slice(&e.to_be_bytes());
    }
    m
}

pub fn update_request(incremental: bool, width: u16, height: u16) -> [u8; 10] {
    let [w0, w1] = width.to_be_bytes();
    let [h0, h1] = height.to_be_bytes();
    [3, u8::from(incremental), 0, 0, 0, 0, w0, w1, h0, h1]
}

pub fn key_event(down: bool, keysym: u32) -> [u8; 8] {
    let [k0, k1, k2, k3] = keysym.to_be_bytes();
    [4, u8::from(down), 0, 0, k0, k1, k2, k3]
}

/// ClientCutText: the local clipboard for the server. RFB clipboard text is Latin-1 with
/// LF line ends; other characters become '?'.
pub fn client_cut_text(text: &str) -> Zeroizing<Vec<u8>> {
    let text = Zeroizing::new(text.replace("\r\n", "\n"));
    let mut m = Zeroizing::new(Vec::with_capacity(8 + text.len()));
    m.extend_from_slice(&[6, 0, 0, 0, 0, 0, 0, 0]);
    m.extend(
        text.chars()
            .map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')),
    );
    let len = u32::try_from(m.len() - 8).unwrap_or(u32::MAX).to_be_bytes();
    m[4..8].copy_from_slice(&len);
    m
}

/// ServerCutText's Latin-1 text.
pub fn latin1_text(bytes: &[u8]) -> Zeroizing<String> {
    Zeroizing::new(bytes.iter().map(|&b| char::from(b)).collect())
}

pub fn pointer_event(buttons: u8, x: u16, y: u16) -> [u8; 6] {
    let [x0, x1] = x.to_be_bytes();
    let [y0, y1] = y.to_be_bytes();
    [5, buttons, x0, x1, y0, y1]
}

/// The server's first screen, from ExtendedDesktopSize; needed to ask for a new size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Screen {
    pub id: u32,
    pub flags: u32,
}

/// SetDesktopSize (ExtendedDesktopSize extension) with one screen covering the desktop.
pub fn set_desktop_size(width: u16, height: u16, screen: Screen) -> Vec<u8> {
    let mut m = vec![251, 0];
    m.extend_from_slice(&width.to_be_bytes());
    m.extend_from_slice(&height.to_be_bytes());
    m.extend_from_slice(&[1, 0]);
    m.extend_from_slice(&screen.id.to_be_bytes());
    m.extend_from_slice(&[0, 0, 0, 0]);
    m.extend_from_slice(&width.to_be_bytes());
    m.extend_from_slice(&height.to_be_bytes());
    m.extend_from_slice(&screen.flags.to_be_bytes());
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_text_is_latin1_with_lf() {
        assert_eq!(
            client_cut_text("é\r\n€").as_slice(),
            &[6, 0, 0, 0, 0, 0, 0, 3, 0xE9, b'\n', b'?']
        );
        assert_eq!(latin1_text(&[b'a', 0xE9]).as_str(), "aé");
    }

    #[test]
    fn versions() {
        assert_eq!(parse_version(b"RFB 003.008\n").unwrap(), Version::V3_8);
        assert_eq!(parse_version(b"RFB 003.889\n").unwrap(), Version::V3_8);
        assert_eq!(parse_version(b"RFB 003.007\n").unwrap(), Version::V3_7);
        assert_eq!(parse_version(b"RFB 003.006\n").unwrap(), Version::V3_3);
        assert_eq!(parse_version(b"RFB 004.001\n").unwrap(), Version::V3_8);
        assert!(parse_version(b"SSH-2.0-xyz\n").is_err());
    }

    #[test]
    fn security_choice_needs_encryption_unless_allowed() {
        use security::*;
        assert_eq!(
            choose_security(&[VNC_AUTH, VENCRYPT], false, false).unwrap(),
            VENCRYPT
        );
        assert_eq!(
            choose_security(&[VNC_AUTH, VENCRYPT], true, true).unwrap(),
            VNC_AUTH
        );
        let e = choose_security(&[VNC_AUTH, NONE], false, false).unwrap_err();
        assert_eq!(e.kind, INSECURE);
        assert_eq!(choose_security(&[NONE], true, false).unwrap(), NONE);
        assert_eq!(
            choose_security(&[APPLE_ARD], true, false).unwrap_err().kind,
            "unsupported"
        );
        let e = choose_security(&[17, 117, 115, 114], true, false).unwrap_err();
        assert_eq!(e.kind, "unsupported");
        assert!(e.message.contains("UltraVNC"));
    }

    #[test]
    fn vencrypt_choice_uses_only_x509() {
        use vencrypt::*;
        assert_eq!(choose_vencrypt(&[TLS_VNC, TLS_NONE, PLAIN], false), None);
        assert_eq!(
            choose_vencrypt(&[X509_NONE, X509_VNC, X509_PLAIN], false),
            Some(X509_VNC)
        );
        assert_eq!(
            choose_vencrypt(&[X509_VNC, X509_PLAIN], true),
            Some(X509_PLAIN)
        );
        assert_eq!(
            choose_vencrypt(&[X509_NONE, TLS_VNC], true),
            Some(X509_NONE)
        );
        assert!(no_x509_error(&[TLS_VNC]).message.contains("TLSVnc"));
    }

    #[test]
    fn message_layouts() {
        assert_eq!(
            update_request(true, 640, 480),
            [3, 1, 0, 0, 0, 0, 2, 128, 1, 224]
        );
        assert_eq!(key_event(true, 0xFF0D), [4, 1, 0, 0, 0, 0, 0xFF, 0x0D]);
        assert_eq!(
            set_encodings(&[16, -239]),
            vec![2, 0, 0, 2, 0, 0, 0, 16, 255, 255, 255, 17]
        );
        let m = set_desktop_size(1024, 768, Screen { id: 7, flags: 0 });
        assert_eq!(m.len(), 8 + 16);
        assert_eq!(&m[..8], &[251, 0, 4, 0, 3, 0, 1, 0]);
        assert_eq!(&m[8..12], &[0, 0, 0, 7]);
        assert_eq!(set_pixel_format().len(), 20);
    }

    #[test]
    fn reasons_are_cleaned() {
        assert_eq!(clean_text(b" bad\x1b[31m password\n"), "bad[31m password");
    }

    #[tokio::test]
    async fn handshake_against_a_scripted_server() {
        let (mut client, mut server) = tokio::io::duplex(1024);
        let srv = tokio::spawn(async move {
            use tokio::io::AsyncReadExt;
            server.write_all(b"RFB 003.008\n").await.unwrap();
            let mut v = [0u8; 12];
            server.read_exact(&mut v).await.unwrap();
            assert_eq!(&v, b"RFB 003.008\n");
            server
                .write_all(&[2, security::VNC_AUTH, security::NONE])
                .await
                .unwrap();
            let mut choice = [0u8; 1];
            server.read_exact(&mut choice).await.unwrap();
            assert_eq!(choice[0], security::VNC_AUTH);
            server.write_all(&[9u8; 16]).await.unwrap();
            let mut resp = [0u8; 16];
            server.read_exact(&mut resp).await.unwrap();
            assert_eq!(resp, auth::response("secret", &[9u8; 16]));
            // SecurityResult: failed, with a reason.
            server.write_all(&[0, 0, 0, 1, 0, 0, 0, 4]).await.unwrap();
            server.write_all(b"nope").await.unwrap();
        });
        let v = handshake_version(&mut client).await.unwrap();
        let types = read_security_types(&mut client, v).await.unwrap();
        let t = choose_security(&types, true, false).unwrap();
        send(&mut client, &[t]).await.unwrap();
        // Without a password, nothing is read or sent and the caller asks the user.
        assert_eq!(
            vnc_auth(&mut client, None).await.unwrap_err().kind,
            "secret_required"
        );
        vnc_auth(&mut client, Some(&Zeroizing::new("secret".into())))
            .await
            .unwrap();
        let e = security_result(&mut client, v, true).await.unwrap_err();
        assert_eq!(e.kind, "auth_failed");
        assert!(e.message.contains("nope"));
        srv.await.unwrap();
    }
}
