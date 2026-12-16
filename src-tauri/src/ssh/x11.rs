//! SSH X11 forwarding (RFC 4254 §6.3), done the way OpenSSH does it.
//!
//! The server is given a random *fake* MIT-MAGIC-COOKIE-1. Each X11 channel the server
//! opens is checked: its X connection setup must carry that fake cookie, which is then
//! replaced by the real cookie for the local display (from the Xauthority file), or by
//! no authentication when there is none (e.g. VcXsrv on Windows). Channels with a wrong
//! cookie are closed. The real cookie never goes to the server.
//!
//! Programs on the server can see and control the local X display, so forwarding is
//! off unless the connection turns it on. X11 traffic is relayed only, never logged.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use russh::ChannelOpenFailure;
use russh::client::{ChannelOpenHandle, Msg};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zeroize::Zeroizing;

pub const AUTH_PROTOCOL: &str = "MIT-MAGIC-COOKIE-1";
const SETUP_TIMEOUT: Duration = Duration::from_secs(30);
const LOCAL_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// X11 display N listens on TCP port 6000 + N.
pub(crate) const X_TCP_BASE: u16 = 6000;

/// Where the local X server listens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Tcp(String, u16),
    /// Unix-domain socket (Linux, macOS).
    Unix(PathBuf),
}

/// A parsed `DISPLAY` value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Display {
    pub target: Target,
    /// Display number, as in the Xauthority file.
    pub number: u32,
    pub screen: u32,
}

/// Parses `DISPLAY`: `:0`, `:0.1`, `unix:0`, `host:0.0`, or a socket path such as
/// XQuartz's `/private/tmp/com.apple.launchd.x/org.xquartz:0`.
pub fn parse_display(s: &str) -> Option<Display> {
    let (host, rest) = s.rsplit_once(':')?;
    let (number, screen) = match rest.split_once('.') {
        Some((n, sc)) => (n.parse().ok()?, sc.parse().ok()?),
        None => (rest.parse().ok()?, 0),
    };
    let port = u16::try_from(number)
        .ok()
        .and_then(|n| X_TCP_BASE.checked_add(n))?;
    let target = if s.starts_with('/') {
        // The socket path is the whole value, ":0" included.
        if cfg!(unix) {
            Target::Unix(PathBuf::from(s))
        } else {
            return None;
        }
    } else if host.is_empty() || host == "unix" {
        if cfg!(unix) {
            Target::Unix(PathBuf::from(format!("/tmp/.X11-unix/X{number}")))
        } else {
            Target::Tcp("127.0.0.1".into(), port)
        }
    } else {
        let host = host.trim_start_matches('[').trim_end_matches(']');
        Target::Tcp(host.to_owned(), port)
    };
    Some(Display {
        target,
        number,
        screen,
    })
}

/// The display to forward to: `DISPLAY`, or on Windows (where X servers such as VcXsrv
/// and Xming do not set it) `localhost:0.0`.
pub fn local_display() -> Option<String> {
    match std::env::var("DISPLAY") {
        Ok(d) if !d.trim().is_empty() => Some(d.trim().to_owned()),
        _ if cfg!(windows) => Some("localhost:0.0".into()),
        _ => None,
    }
}

/// Authentication for the local X server.
struct Cookie {
    name: Vec<u8>,
    data: Zeroizing<Vec<u8>>,
}

fn xauthority_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("XAUTHORITY").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(PathBuf::from(home).join(".Xauthority"))
}

const FAMILY_LOCAL: u16 = 256;
pub(crate) const FAMILY_WILD: u16 = 65535;

/// Finds the MIT-MAGIC-COOKIE-1 for display `number` in an Xauthority file: entries
/// are a big-endian u16 family, then address, number, name and data, each a u16 length
/// and bytes. Local and wildcard entries are preferred over network ones.
fn find_cookie(file: &[u8], number: u32) -> Option<Cookie> {
    fn field<'a>(buf: &mut &'a [u8]) -> Option<&'a [u8]> {
        let len = usize::from(u16::from_be_bytes([*buf.first()?, *buf.get(1)?]));
        let value = buf.get(2..2 + len)?;
        *buf = &buf[2 + len..];
        Some(value)
    }
    let want = number.to_string();
    let mut buf = file;
    let mut fallback = None;
    while buf.len() >= 2 {
        let family = u16::from_be_bytes([buf[0], buf[1]]);
        buf = &buf[2..];
        let (_address, num, name, data) = (
            field(&mut buf)?,
            field(&mut buf)?,
            field(&mut buf)?,
            field(&mut buf)?,
        );
        if num != want.as_bytes() || name != AUTH_PROTOCOL.as_bytes() {
            continue;
        }
        let cookie = Cookie {
            name: name.to_vec(),
            data: Zeroizing::new(data.to_vec()),
        };
        if family == FAMILY_LOCAL || family == FAMILY_WILD {
            return Some(cookie);
        }
        fallback.get_or_insert(cookie);
    }
    fallback
}

/// The cookie data `find_cookie` picks, for tests elsewhere in the crate.
#[cfg(test)]
pub(crate) fn find_cookie_data(file: &[u8], number: u32) -> Option<Zeroizing<Vec<u8>>> {
    find_cookie(file, number).map(|c| c.data)
}

fn real_cookie(number: u32) -> Option<Cookie> {
    let file = Zeroizing::new(std::fs::read(xauthority_path()?).ok()?);
    find_cookie(&file, number)
}

/// X11 forwarding state for one SSH connection.
pub struct X11Forward {
    pub display_name: String,
    display: Display,
    fake: [u8; 16],
    real: Option<Cookie>,
}

impl X11Forward {
    /// Prepares forwarding to `display_name` (see `local_display`).
    pub fn new(display_name: &str) -> Result<Self, String> {
        Self::build(display_name, real_cookie)
    }

    /// Like `new`, with the local server's cookie given (the bundled X server).
    pub fn with_cookie(display_name: &str, cookie: Zeroizing<Vec<u8>>) -> Result<Self, String> {
        Self::build(display_name, move |_| {
            Some(Cookie {
                name: AUTH_PROTOCOL.as_bytes().to_vec(),
                data: cookie,
            })
        })
    }

    fn build(display_name: &str, real: impl FnOnce(u32) -> Option<Cookie>) -> Result<Self, String> {
        let display = parse_display(display_name).ok_or_else(|| {
            format!("DISPLAY \"{display_name}\" is not a display this app can use")
        })?;
        let mut fake = [0u8; 16];
        // From the OS random generator (through uuid, already a dependency): two v4
        // UUIDs (122 random bits each) folded together.
        let (a, b) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
        for (i, byte) in fake.iter_mut().enumerate() {
            *byte = a.as_bytes()[i] ^ b.as_bytes()[(i + 7) % 16];
        }
        Ok(X11Forward {
            display_name: display_name.to_owned(),
            real: real(display.number),
            display,
            fake,
        })
    }

    pub fn screen(&self) -> u32 {
        self.display.screen
    }

    /// The fake cookie in hex, for the `x11-req` channel request.
    pub fn fake_cookie_hex(&self) -> String {
        self.fake.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Handles one X11 channel opened by the server. Runs in its own task.
    pub fn accept(self: &Arc<Self>, channel: russh::Channel<Msg>, reply: ChannelOpenHandle) {
        let this = self.clone();
        tauri::async_runtime::spawn(async move {
            match this.connect_local().await {
                Ok(local) => {
                    reply.accept().await;
                    match local {
                        LocalStream::Tcp(s) => this.relay(channel, s).await,
                        #[cfg(unix)]
                        LocalStream::Unix(s) => this.relay(channel, s).await,
                    }
                }
                Err(e) => {
                    tracing::warn!(display = %this.display_name, error = %e, "could not reach the local X server");
                    reply.reject(ChannelOpenFailure::ConnectFailed).await;
                }
            }
        });
    }

    async fn connect_local(&self) -> std::io::Result<LocalStream> {
        let timed_out = || std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out");
        match &self.display.target {
            Target::Tcp(host, port) => {
                let s = tokio::time::timeout(
                    LOCAL_CONNECT_TIMEOUT,
                    tokio::net::TcpStream::connect((host.as_str(), *port)),
                )
                .await
                .map_err(|_| timed_out())??;
                let _ = s.set_nodelay(true);
                Ok(LocalStream::Tcp(s))
            }
            #[cfg(unix)]
            Target::Unix(path) => Ok(LocalStream::Unix(
                tokio::time::timeout(LOCAL_CONNECT_TIMEOUT, tokio::net::UnixStream::connect(path))
                    .await
                    .map_err(|_| timed_out())??,
            )),
            #[cfg(not(unix))]
            Target::Unix(_) => Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "unix sockets are not available on this platform",
            )),
        }
    }

    async fn relay<L: AsyncRead + AsyncWrite + Unpin>(
        &self,
        channel: russh::Channel<Msg>,
        mut local: L,
    ) {
        let mut remote = channel.into_stream();
        let setup = tokio::time::timeout(SETUP_TIMEOUT, read_setup(&mut remote)).await;
        let setup = match setup {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "X11 connection setup was invalid");
                return;
            }
            Err(_) => {
                tracing::warn!("X11 connection setup timed out");
                return;
            }
        };
        if setup.name != AUTH_PROTOCOL.as_bytes() || !constant_time_eq(&setup.data, &self.fake) {
            tracing::warn!("X11 connection rejected: wrong authentication cookie");
            return;
        }
        let (name, data): (&[u8], &[u8]) = match &self.real {
            Some(c) => (&c.name, &c.data),
            None => (&[], &[]),
        };
        let header = Zeroizing::new(setup.rewrite(name, data));
        if local.write_all(&header).await.is_err() {
            return;
        }
        tracing::info!(display = %self.display_name, "x11 connection opened");
        let _ = tokio::io::copy_bidirectional(&mut remote, &mut local).await;
        tracing::info!(display = %self.display_name, "x11 connection closed");
    }
}

enum LocalStream {
    Tcp(tokio::net::TcpStream),
    #[cfg(unix)]
    Unix(tokio::net::UnixStream),
}

/// The client's X connection setup request, up to the end of its authentication data.
struct Setup {
    /// Byte order, protocol major and minor version (bytes 0..6).
    prefix: [u8; 6],
    big_endian: bool,
    name: Vec<u8>,
    data: Zeroizing<Vec<u8>>,
}

const fn pad4(n: usize) -> usize {
    (n + 3) & !3
}

async fn read_setup<R: AsyncRead + Unpin>(r: &mut R) -> std::io::Result<Setup> {
    let invalid = || std::io::Error::new(std::io::ErrorKind::InvalidData, "not an X11 setup");
    let mut head = [0u8; 12];
    r.read_exact(&mut head).await?;
    let big_endian = match head[0] {
        b'B' => true,
        b'l' => false,
        _ => return Err(invalid()),
    };
    let u16_at = |i: usize| {
        let b = [head[i], head[i + 1]];
        usize::from(if big_endian {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    };
    let (n, d) = (u16_at(6), u16_at(8));
    let mut body = Zeroizing::new(vec![0u8; pad4(n) + pad4(d)]);
    r.read_exact(&mut body).await?;
    let mut prefix = [0u8; 6];
    prefix.copy_from_slice(&head[..6]);
    Ok(Setup {
        prefix,
        big_endian,
        name: body[..n].to_vec(),
        data: Zeroizing::new(body[pad4(n)..pad4(n) + d].to_vec()),
    })
}

impl Setup {
    /// The setup request with other authentication.
    fn rewrite(&self, name: &[u8], data: &[u8]) -> Vec<u8> {
        let len = |n: usize| {
            let n = u16::try_from(n).unwrap_or(0);
            if self.big_endian {
                n.to_be_bytes()
            } else {
                n.to_le_bytes()
            }
        };
        let mut out = Vec::with_capacity(12 + pad4(name.len()) + pad4(data.len()));
        out.extend_from_slice(&self.prefix);
        out.extend_from_slice(&len(name.len()));
        out.extend_from_slice(&len(data.len()));
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(name);
        out.resize(12 + pad4(name.len()), 0);
        out.extend_from_slice(data);
        out.resize(12 + pad4(name.len()) + pad4(data.len()), 0);
        out
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_displays() {
        let d = parse_display("myhost:10.2").unwrap();
        assert_eq!(d.target, Target::Tcp("myhost".into(), 6010));
        assert_eq!((d.number, d.screen), (10, 2));
        let d = parse_display("localhost:0").unwrap();
        assert_eq!(d.target, Target::Tcp("localhost".into(), 6000));
        let local = parse_display(":1").unwrap();
        if cfg!(unix) {
            assert_eq!(local.target, Target::Unix("/tmp/.X11-unix/X1".into()));
            let q = parse_display("/private/tmp/com.apple.launchd.x/org.xquartz:0").unwrap();
            assert_eq!(
                q.target,
                Target::Unix("/private/tmp/com.apple.launchd.x/org.xquartz:0".into())
            );
        } else {
            assert_eq!(local.target, Target::Tcp("127.0.0.1".into(), 6001));
        }
        for bad in ["", "host", "host:x", ":0.x", ":70000"] {
            assert!(parse_display(bad).is_none(), "{bad}");
        }
    }

    fn entry(family: u16, number: &str, name: &str, data: &[u8]) -> Vec<u8> {
        let mut v = family.to_be_bytes().to_vec();
        for f in [b"host".as_slice(), number.as_bytes(), name.as_bytes(), data] {
            v.extend_from_slice(&u16::try_from(f.len()).unwrap().to_be_bytes());
            v.extend_from_slice(f);
        }
        v
    }

    #[test]
    fn finds_the_cookie_for_the_display() {
        let mut file = entry(0, "0", AUTH_PROTOCOL, b"network");
        file.extend(entry(FAMILY_LOCAL, "1", AUTH_PROTOCOL, b"other"));
        file.extend(entry(FAMILY_LOCAL, "0", "XDM-AUTHORIZATION-1", b"xdm"));
        file.extend(entry(FAMILY_LOCAL, "0", AUTH_PROTOCOL, b"local"));
        assert_eq!(find_cookie(&file, 0).unwrap().data.as_slice(), b"local");
        assert_eq!(find_cookie(&file, 1).unwrap().data.as_slice(), b"other");
        assert!(find_cookie(&file, 2).is_none());
        // Network entries are used when there is nothing local; truncated files are safe.
        let file = entry(0, "3", AUTH_PROTOCOL, b"net");
        assert_eq!(find_cookie(&file, 3).unwrap().data.as_slice(), b"net");
        assert!(find_cookie(&file[..file.len() - 1], 3).is_none());
    }

    #[tokio::test]
    async fn setup_is_parsed_and_rewritten() {
        for big in [true, false] {
            let fake = Setup {
                prefix: [if big { b'B' } else { b'l' }, 0, 0, 11, 0, 0],
                big_endian: big,
                name: vec![],
                data: Zeroizing::new(vec![]),
            }
            .rewrite(AUTH_PROTOCOL.as_bytes(), &[7; 16]);
            assert_eq!(fake.len(), 12 + 20 + 16);
            let parsed = read_setup(&mut fake.as_slice()).await.unwrap();
            assert_eq!(parsed.name, AUTH_PROTOCOL.as_bytes());
            assert_eq!(parsed.data.as_slice(), &[7; 16]);

            let none = parsed.rewrite(&[], &[]);
            assert_eq!(none.len(), 12);
            assert_eq!(&none[..6], &fake[..6]);
            assert_eq!(&none[6..], &[0; 6]);
        }
        assert!(read_setup(&mut [b'x'; 12].as_slice()).await.is_err());
    }

    #[test]
    fn fake_cookie_is_random_hex() {
        let a = X11Forward::new("localhost:0").unwrap();
        let b = X11Forward::new("localhost:0").unwrap();
        assert_eq!(a.fake_cookie_hex().len(), 32);
        assert_ne!(a.fake_cookie_hex(), b.fake_cookie_hex());
        assert!(constant_time_eq(&a.fake, &a.fake));
        assert!(!constant_time_eq(&a.fake, &b.fake));
        assert!(X11Forward::new("nonsense").is_err());
    }
}
