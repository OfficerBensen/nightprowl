//! VNC client: our own RFB implementation (see rfb.rs for why not a crate: none offered
//! VeNCrypt with our certificate policy). One tokio task per session, started by
//! `SessionManager::open_vnc`.
//!
//! Security: VeNCrypt with an X.509 subtype (X509Vnc, X509Plain or X509None) is used
//! whenever the server offers it. The server's certificate goes through the same check
//! as RDP's (crate::tls): OS-trusted, pinned, or confirmed by the user, before any
//! password is sent. Anonymous TLS (TLSVnc etc.) cannot verify the server and is not
//! used. Plain VNC authentication (DES, unencrypted session) or no authentication is
//! allowed only when the connection's profile is Legacy ("Allow unencrypted"), and the
//! tab then shows a warning.
//!
//! Active session: a reader task decodes server messages into an RGBx framebuffer and
//! sends damaged regions over the frame channel (rdp/frames.rs format) after each
//! framebuffer update. The session task requests the next update at most every
//! `FRAME_INTERVAL` and turns input and resizes into client messages.
//!
//! SSH tunnel: a connection whose `jump_host_id` names a saved SSH connection reaches the
//! VNC server through it (and that connection's own jump hosts), as a `direct-tcpip`
//! channel opened by the SSH server; each hop's host key is checked as for SSH sessions.
//! The security rules above do not change: plain VNC still needs "Allow unencrypted", but
//! then only the stretch from the SSH server to the VNC server is unencrypted (nothing,
//! when the VNC server runs on the SSH server itself and is reached as localhost).
//!
//! Shared clipboard (only with the connection's "Share clipboard"; see crate::clipboard):
//! ServerCutText goes to the local clipboard, and the local clipboard is sent as
//! ClientCutText when the frontend asks for a sync. Without it, ServerCutText is skipped
//! unread. Text is Latin-1, as in RFB 3.8.

mod auth;
mod decode;
pub mod input;
#[cfg(test)]
mod integration;
mod rfb;

use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tokio::io::{AsyncReadExt, BufReader, ReadHalf};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::clipboard::{self, LastText};
use crate::db::Db;
use crate::db::models::{AuthMethod, Connection, CryptoProfile};
use crate::db::tls_certs::Service;
use crate::rdp::FrameSink;
use crate::rdp::frames::{self, DirtyRegion, SharedFrames};
use crate::session::{
    Emitter, HostKeyReply, JumpHop, JumpHostInfo, Replies, SessionStatus, Tunnel,
};
use crate::ssh::client::{self, CardAuth, SessionError};
use crate::tls;
use decode::{Framebuffer, Wire, Zrle, protocol};
use input::{InputEvent, InputState};
use rfb::{BoxStream, Screen, Version, encoding, security, vencrypt};

const TCP_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Each handshake phase; the certificate prompt is not counted.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
/// Shortest gap between framebuffer update requests (~60 per second).
const FRAME_INTERVAL: Duration = Duration::from_millis(16);

/// Desktop sizes accepted from the frontend for resize requests.
pub fn clamp_desktop_size(width: u32, height: u32) -> (u16, u16) {
    let max = u32::from(decode::MAX_DIM);
    let w = width.clamp(64, max);
    let h = height.clamp(64, max);
    (
        u16::try_from(w).unwrap_or(decode::MAX_DIM),
        u16::try_from(h).unwrap_or(decode::MAX_DIM),
    )
}

pub enum VncCmd {
    Input(Vec<InputEvent>),
    Resize {
        width: u16,
        height: u16,
    },
    /// Send frames to another window from now on (the desktop was popped out). The
    /// reply carries the session's info for that window; it is dropped (an error for
    /// the caller) if the session is not connected yet.
    Attach {
        frames: FrameSink,
        reply: oneshot::Sender<VncInfo>,
    },
    /// The desktop got focus: offer the local clipboard to the server if it changed.
    ClipboardSync,
    Close,
}

pub struct VncParams {
    pub id: Uuid,
    pub connection: Connection,
    pub secret: Option<Zeroizing<String>>,
    /// The tab's size; the desktop is resized to it if the server allows.
    pub width: u16,
    pub height: u16,
    pub frames: FrameSink,
    /// The SSH tunnel to go through, outermost hop first; empty to connect directly.
    pub jump_hosts: Vec<JumpHop>,
}

/// Security of the established session, for the tab's info panel and the log.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VncInfo {
    /// e.g. "VeNCrypt X509Vnc", "VNC authentication", "None".
    pub security: String,
    /// False for plain VNC: the session (and with "None", access) is unprotected.
    pub encrypted: bool,
    pub rfb_version: &'static str,
    pub tls_version: Option<String>,
    pub tls_cipher_suite: Option<String>,
    pub certificate_fingerprint: Option<String>,
    pub certificate_subject: Option<String>,
    /// "system" or "pinned", as for RDP.
    pub certificate_trust: Option<&'static str>,
    pub desktop_name: String,
    /// The clipboard is shared with the server.
    pub clipboard: bool,
    pub width: u16,
    pub height: u16,
    /// The SSH tunnel's hops, outermost first; empty when connected directly.
    pub tunnel: Vec<JumpHostInfo>,
}

struct Connected {
    stream: BoxStream,
    init: rfb::ServerInit,
    info: VncInfo,
}

fn net_error(what: &str, e: &std::io::Error) -> SessionError {
    SessionError::new("network", format!("{what}: {e}"))
}

async fn timed<T>(fut: impl Future<Output = Result<T, SessionError>>) -> Result<T, SessionError> {
    tokio::time::timeout(HANDSHAKE_TIMEOUT, fut)
        .await
        .map_err(|_| SessionError::new("network", "the server did not respond in time"))?
}

struct Ctx<'a> {
    emit: &'a Emitter,
    reply: &'a HostKeyReply,
    db: &'a Db,
    conn: &'a Connection,
    secret: Option<&'a Zeroizing<String>>,
    /// The SSH tunnel's last hop, which opens the connection to the VNC server.
    via: Option<client::Via<'a>>,
}

/// Opens the TCP connection to the VNC server: directly, or from the SSH tunnel's server.
async fn open_stream(ctx: &Ctx<'_>) -> Result<BoxStream, SessionError> {
    let conn = ctx.conn;
    let Some(via) = &ctx.via else {
        let tcp = tokio::time::timeout(
            TCP_CONNECT_TIMEOUT,
            TcpStream::connect((conn.host.as_str(), conn.port)),
        )
        .await
        .map_err(|_| SessionError::new("network", "the connection timed out"))?
        .map_err(|e| net_error("could not connect", &e))?;
        let _ = tcp.set_nodelay(true);
        return Ok(Box::new(tcp));
    };
    let channel = tokio::time::timeout(
        TCP_CONNECT_TIMEOUT,
        via.handle.channel_open_direct_tcpip(
            conn.host.as_str(),
            u32::from(conn.port),
            "0.0.0.0",
            0,
        ),
    )
    .await
    .map_err(|_| {
        SessionError::new(
            "network",
            format!(
                "timed out connecting to {}:{} through SSH tunnel '{}'",
                conn.host, conn.port, via.name
            ),
        )
    })?
    .map_err(|e| {
        SessionError::new(
            "network",
            format!(
                "SSH tunnel '{}' could not connect to {}:{}: {e}",
                via.name, conn.host, conn.port
            ),
        )
    })?;
    Ok(Box::new(channel.into_stream()))
}

async fn connect(ctx: &Ctx<'_>) -> Result<Connected, SessionError> {
    if !matches!(
        ctx.conn.auth_method,
        AuthMethod::Password | AuthMethod::None
    ) {
        return Err(SessionError::new(
            "unsupported",
            "VNC connections use a password or no authentication",
        ));
    }
    // With Legacy, an offer of VeNCrypt without X.509 is retried once using the
    // server's unencrypted method instead.
    match attempt(ctx, false).await? {
        Some(c) => Ok(c),
        None => attempt(ctx, true)
            .await?
            .ok_or_else(|| protocol("the server offered VeNCrypt again")),
    }
}

/// One connection attempt. `Ok(None)`: retry without VeNCrypt.
async fn attempt(ctx: &Ctx<'_>, skip_vencrypt: bool) -> Result<Option<Connected>, SessionError> {
    let conn = ctx.conn;
    let allow_insecure = conn.crypto_profile == CryptoProfile::Legacy;
    let mut stream = open_stream(ctx).await?;

    let (version, offered) = timed(async {
        let v = rfb::handshake_version(&mut stream).await?;
        let types = rfb::read_security_types(&mut stream, v).await?;
        Ok((v, types))
    })
    .await?;
    let chosen = rfb::choose_security(&offered, allow_insecure, skip_vencrypt)?;
    if version != Version::V3_3 {
        rfb::send(&mut stream, &[chosen]).await?;
    }

    let mut tls_info = None;
    let security_name;
    if chosen == security::VENCRYPT {
        let subtypes = timed(rfb::vencrypt_subtypes(&mut stream)).await?;
        let Some(subtype) = rfb::choose_vencrypt(&subtypes, !conn.username.is_empty()) else {
            let fallback = offered
                .iter()
                .any(|t| [security::VNC_AUTH, security::NONE].contains(t));
            if allow_insecure && fallback {
                tracing::info!(host = %conn.host, port = conn.port, "vnc: no X.509 VeNCrypt subtype, retrying unencrypted");
                return Ok(None);
            }
            return Err(rfb::no_x509_error(&subtypes));
        };
        timed(rfb::vencrypt_select(&mut stream, subtype)).await?;
        let (tls_stream, cert) =
            tokio::time::timeout(HANDSHAKE_TIMEOUT, tls::upgrade(stream, &conn.host))
                .await
                .map_err(|_| SessionError::new("network", "the server did not respond in time"))?
                .map_err(|e| net_error("TLS handshake failed", &e))?;
        stream = Box::new(tls_stream);
        let trust = tls::check_certificate(
            ctx.emit,
            ctx.reply,
            ctx.db,
            Service::Vnc,
            &conn.host,
            conn.port,
            &cert,
        )
        .await?;
        ctx.emit.status(&SessionStatus::Authenticating);
        timed(async {
            match subtype {
                vencrypt::X509_VNC => rfb::vnc_auth(&mut stream, ctx.secret).await?,
                vencrypt::X509_PLAIN => {
                    rfb::plain_auth(&mut stream, &conn.username, ctx.secret).await?;
                }
                _ => {}
            }
            rfb::security_result(&mut stream, version, true).await
        })
        .await?;
        security_name = format!("VeNCrypt {}", vencrypt::name(subtype));
        tls_info = Some((cert, trust));
    } else {
        ctx.emit.status(&SessionStatus::Authenticating);
        let authenticated = chosen == security::VNC_AUTH;
        timed(async {
            if authenticated {
                rfb::vnc_auth(&mut stream, ctx.secret).await?;
            }
            rfb::security_result(&mut stream, version, authenticated).await
        })
        .await?;
        security_name = if authenticated {
            "VNC authentication".to_owned()
        } else {
            "None".to_owned()
        };
    }

    let init = timed(async {
        let init = rfb::init(&mut stream).await?;
        rfb::send(&mut stream, &rfb::set_pixel_format()).await?;
        rfb::send(&mut stream, &rfb::set_encodings(rfb::ENCODINGS)).await?;
        rfb::send(
            &mut stream,
            &rfb::update_request(false, init.width, init.height),
        )
        .await?;
        Ok(init)
    })
    .await?;

    let encrypted = tls_info.is_some();
    let (cert, trust) = match tls_info {
        Some((c, t)) => (Some(c), Some(t)),
        None => (None, None),
    };
    let info = VncInfo {
        security: security_name,
        encrypted,
        rfb_version: version.as_str(),
        tls_version: cert.as_ref().map(|c| c.version.clone()),
        tls_cipher_suite: cert.as_ref().map(|c| c.cipher_suite.clone()),
        certificate_fingerprint: cert.as_ref().map(|c| c.fingerprint.clone()),
        certificate_subject: cert.as_ref().map(|c| c.subject.clone()),
        certificate_trust: trust,
        desktop_name: init.name.clone(),
        clipboard: conn.shared_clipboard,
        width: init.width,
        height: init.height,
        tunnel: Vec::new(),
    };
    Ok(Some(Connected { stream, init, info }))
}

pub async fn run(
    emit: Arc<Emitter>,
    db: Arc<Db>,
    params: VncParams,
    mut rx: mpsc::UnboundedReceiver<VncCmd>,
    replies: Replies,
    cards: CardAuth,
) {
    let VncParams {
        id,
        connection: conn,
        secret,
        width,
        height,
        frames,
        jump_hosts,
    } = params;
    emit.status(&SessionStatus::Connecting);
    tracing::info!(session = %id, connection = %conn.id, host = %conn.host, port = conn.port, tunnel_hops = jump_hosts.len(), "vnc connecting");

    let mut tunnel = Tunnel::default();
    let connect_all = async {
        tunnel
            .open(&emit, &db, &replies, &cards, jump_hosts)
            .await?;
        emit.status(&SessionStatus::Connecting);
        let ctx = Ctx {
            emit: &emit,
            reply: &replies.host_key,
            db: &db,
            conn: &conn,
            secret: secret.as_ref(),
            via: tunnel.via(),
        };
        connect(&ctx).await
    };
    let early_close = async {
        loop {
            match rx.recv().await {
                Some(VncCmd::Close) | None => break,
                Some(_) => {}
            }
        }
    };
    let connected = tokio::select! {
        r = connect_all => match r {
            Ok(c) => c,
            Err(e) => { emit.fail(e); return; }
        },
        () = early_close => {
            tracing::info!(session = %id, "vnc connect cancelled");
            emit.status(&SessionStatus::Closed { exit_status: None });
            return;
        }
    };
    drop(secret);
    let Connected {
        stream,
        init,
        mut info,
    } = connected;
    info.tunnel = tunnel.info.clone();
    let attach_info = info.clone();
    tracing::info!(
        session = %id,
        security = %info.security,
        encrypted = info.encrypted,
        rfb = info.rfb_version,
        tls = ?info.tls_version,
        trust = ?info.certificate_trust,
        clipboard = info.clipboard,
        width = info.width,
        height = info.height,
        "vnc connected"
    );
    if !info.encrypted {
        if attach_info.tunnel.is_empty() {
            tracing::warn!(session = %id, "vnc session is not encrypted (Legacy profile)");
        } else {
            tracing::info!(session = %id, "plain vnc inside the SSH tunnel");
        }
    }
    emit.status(&SessionStatus::Connected {
        algorithms: None,
        rdp: None,
        vnc: Some(Box::new(info)),
        jump_hosts: Vec::new(),
        forwards: Vec::new(),
    });

    let ended = active_session(
        stream,
        &init,
        &attach_info,
        frames,
        &mut rx,
        (width, height),
    )
    .await;
    // Through SSH, a lost hop shows up here only as an end of stream.
    let tunnel_lost = tunnel.is_lost();
    tunnel.close().await;
    match ended {
        Ok(EndReason::Server) if tunnel_lost => {
            tracing::warn!(session = %id, "vnc ssh tunnel lost");
            emit.fail(SessionError::connection_lost("the SSH tunnel was lost"));
        }
        Ok(reason) => {
            tracing::info!(session = %id, ?reason, "vnc disconnected");
            emit.status(&SessionStatus::Closed { exit_status: None });
        }
        Err(e) if tunnel_lost => emit.fail(SessionError::connection_lost(e.message)),
        Err(e) => emit.fail(e.after_connect()),
    }
}

#[derive(Debug)]
enum EndReason {
    User,
    Server,
    FrontendGone,
}

enum ReaderEvent {
    /// A framebuffer update was fully processed.
    UpdateDone,
    Resized {
        width: u16,
        height: u16,
    },
    /// An ExtendedDesktopSize rect: the server's first screen, how many it has, and why it
    /// was sent (0: the server changed it, 1: our request, 2: another client).
    Layout {
        first: Screen,
        screens: u8,
        reason: u16,
    },
    /// The server's clipboard changed (only with a shared clipboard).
    Clipboard(Zeroizing<String>),
}

/// Whether we may ask the server for a new desktop size (SetDesktopSize).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resizable {
    /// No ExtendedDesktopSize from the server yet.
    Unknown,
    /// One screen: we may resize it to the window.
    Yes(Screen),
    /// Several screens (a multi-monitor desktop): never resized, since asking for one screen
    /// would collapse the server's layout; the frontend scales it to fit instead.
    MultiScreen,
    /// The server answered a request we never made, so its resizing cannot be trusted (one
    /// seen in the field then sent a bogus DesktopSize and went on sending the old size).
    /// Never asked for the rest of the session; the frontend scales the desktop instead.
    Untrusted,
}

impl Resizable {
    /// After an ExtendedDesktopSize rect; `asked` says whether a request of ours is unanswered.
    fn next(self, first: Screen, screens: u8, reason: u16, asked: bool) -> Self {
        if self == Resizable::Untrusted || (reason == 1 && !asked) {
            Resizable::Untrusted
        } else if screens > 1 {
            Resizable::MultiScreen
        } else {
            Resizable::Yes(first)
        }
    }
}

async fn active_session(
    stream: BoxStream,
    init: &rfb::ServerInit,
    info: &VncInfo,
    frames: FrameSink,
    rx: &mut mpsc::UnboundedReceiver<VncCmd>,
    wanted: (u16, u16),
) -> Result<EndReason, SessionError> {
    let (read_half, mut writer) = tokio::io::split(stream);
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let frames = Arc::new(SharedFrames::new(frames));
    let mut reader = tauri::async_runtime::spawn(read_loop(
        read_half,
        Framebuffer::new(init.width, init.height),
        Arc::clone(&frames),
        ev_tx,
        info.clipboard,
    ));
    let result = async {
        let mut size = (init.width, init.height);
        let mut wanted = Some(wanted);
        let mut resizable = Resizable::Unknown;
        // A SetDesktopSize of ours is waiting for its answer.
        let mut asked = false;
        let mut input = InputState::default();
        let mut last_request = Instant::now();
        let mut next_request: Option<Instant> = None;
        let mut full_update = false;
        let mut last_clipboard = LastText::default();
        loop {
            tokio::select! {
                ended = &mut reader => {
                    return match ended {
                        Ok(r) => r,
                        Err(e) => Err(SessionError::new("internal", format!("the VNC reader stopped: {e}"))),
                    };
                }
                Some(ev) = ev_rx.recv() => match ev {
                    ReaderEvent::UpdateDone => {
                        next_request = Some((last_request + FRAME_INTERVAL).max(Instant::now()));
                    }
                    ReaderEvent::Resized { width, height } => {
                        size = (width, height);
                        full_update = true;
                    }
                    ReaderEvent::Layout { first, screens, reason } => {
                        let was = resizable;
                        resizable = was.next(first, screens, reason, asked);
                        if reason == 1 {
                            asked = false;
                        }
                        if resizable != was {
                            match resizable {
                                Resizable::MultiScreen => tracing::info!(
                                    screens,
                                    "vnc server has several screens; scaling instead of resizing"
                                ),
                                Resizable::Untrusted => tracing::info!(
                                    "vnc server answered a resize we did not ask for; scaling instead of resizing"
                                ),
                                _ => {}
                            }
                        }
                        if let Resizable::Yes(s) = resizable
                            && let Some((w, h)) = wanted.take()
                            && (w, h) != size
                        {
                            tracing::info!(width = w, height = h, "vnc asking for desktop size");
                            rfb::send(&mut writer, &rfb::set_desktop_size(w, h, s)).await?;
                            asked = true;
                        }
                    }
                    ReaderEvent::Clipboard(text) => {
                        let text = clipboard::to_local_newlines(&text);
                        last_clipboard.set(text.clone());
                        clipboard::write_text(text).await;
                    }
                },
                () = tokio::time::sleep_until(next_request.unwrap_or_else(Instant::now)), if next_request.is_some() => {
                    next_request = None;
                    last_request = Instant::now();
                    rfb::send(&mut writer, &rfb::update_request(!full_update, size.0, size.1)).await?;
                    full_update = false;
                }
                cmd = rx.recv() => match cmd {
                    Some(VncCmd::Input(events)) => {
                        let mut out = Vec::new();
                        for ev in &events {
                            input.apply(ev, size.0, size.1, &mut out);
                        }
                        if !out.is_empty() {
                            rfb::send(&mut writer, &out).await?;
                        }
                    }
                    Some(VncCmd::Resize { width, height }) => match resizable {
                        Resizable::Yes(s) if (width, height) != size => {
                            tracing::info!(width, height, "vnc asking for desktop size");
                            rfb::send(&mut writer, &rfb::set_desktop_size(width, height, s)).await?;
                            asked = true;
                        }
                        // A multi-screen or untrusted desktop keeps its size; the frontend scales it.
                        Resizable::Yes(_) | Resizable::MultiScreen | Resizable::Untrusted => {}
                        // Not known (yet) whether the server can resize; remember it.
                        Resizable::Unknown => wanted = Some((width, height)),
                    },
                    Some(VncCmd::Attach { frames: sink, reply }) => {
                        // If the new window is already gone, the reply is dropped and the
                        // reader ends the session at its next message.
                        if frames.replace(sink) {
                            // A non-incremental request: the server resends the whole
                            // desktop even if nothing changed.
                            rfb::send(&mut writer, &rfb::update_request(false, size.0, size.1)).await?;
                            let _ = reply.send(info.clone());
                        }
                    }
                    Some(VncCmd::ClipboardSync) => {
                        if info.clipboard
                            && let Some(text) = clipboard::read_text().await
                            && let Some(new) = last_clipboard.take_if_new(text)
                        {
                            rfb::send(&mut writer, &rfb::client_cut_text(new)).await?;
                        }
                    }
                    Some(VncCmd::Close) | None => return Ok(EndReason::User),
                },
            }
        }
    }
    .await;
    reader.abort();
    result
}

/// Reads server messages until the connection ends.
async fn read_loop(
    read_half: ReadHalf<BoxStream>,
    mut fb: Framebuffer,
    frames: Arc<SharedFrames>,
    events: mpsc::UnboundedSender<ReaderEvent>,
    clipboard: bool,
) -> Result<EndReason, SessionError> {
    let mut wire = Wire {
        inner: BufReader::with_capacity(256 * 1024, read_half),
    };
    let mut zrle = Zrle::default();
    let mut dirty = DirtyRegion::default();
    if !frames.send(frames::size_message(fb.width, fb.height)) {
        return Ok(EndReason::FrontendGone);
    }
    loop {
        let kind = match wire.inner.read_u8().await {
            Ok(k) => k,
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                return Ok(EndReason::Server);
            }
            Err(e) => return Err(net_error("connection lost", &e)),
        };
        match kind {
            0 => {
                let gone = read_update(&mut wire, &mut fb, &mut zrle, &mut dirty, &frames, &events)
                    .await?;
                if gone {
                    return Ok(EndReason::FrontendGone);
                }
                if let Some(msg) = dirty.take_message_from(&fb.view())
                    && !frames.send(msg)
                {
                    return Ok(EndReason::FrontendGone);
                }
                let _ = events.send(ReaderEvent::UpdateDone);
            }
            1 => {
                // SetColourMapEntries: not used with a true-colour format; skip it.
                let _pad = wire.u8().await?;
                let _first = wire.u16().await?;
                let n = wire.u16().await?;
                wire.skip(usize::from(n) * 6).await?;
            }
            2 => {} // Bell
            3 => {
                // ServerCutText. Unless the clipboard is shared (and the text is not too
                // long), it is skipped without being buffered.
                wire.skip(3).await?;
                let len = usize::try_from(wire.u32().await?).unwrap_or(usize::MAX);
                if clipboard && len > 0 && len <= clipboard::MAX_TEXT_BYTES {
                    let bytes = Zeroizing::new(wire.bytes(len).await?);
                    let _ = events.send(ReaderEvent::Clipboard(rfb::latin1_text(&bytes)));
                } else {
                    wire.skip(len).await?;
                }
            }
            other => return Err(protocol(format!("unknown server message type {other}"))),
        }
    }
}

/// One FramebufferUpdate. Returns true if the frontend's channel is gone.
async fn read_update<R: tokio::io::AsyncRead + Unpin>(
    wire: &mut Wire<R>,
    fb: &mut Framebuffer,
    zrle: &mut Zrle,
    dirty: &mut DirtyRegion,
    frames: &SharedFrames,
    events: &mpsc::UnboundedSender<ReaderEvent>,
) -> Result<bool, SessionError> {
    let _pad = wire.u8().await?;
    let count = wire.u16().await?;
    for _ in 0..count {
        let (x, y, w, h) = (
            wire.u16().await?,
            wire.u16().await?,
            wire.u16().await?,
            wire.u16().await?,
        );
        let enc = wire.i32().await?;
        match enc {
            encoding::RAW
            | encoding::COPY_RECT
            | encoding::RRE
            | encoding::HEXTILE
            | encoding::ZRLE => {
                let r = fb.rect(x, y, w, h)?;
                match enc {
                    encoding::RAW => decode::raw(wire, fb, r).await?,
                    encoding::COPY_RECT => decode::copy_rect(wire, fb, r).await?,
                    encoding::RRE => decode::rre(wire, fb, r).await?,
                    encoding::HEXTILE => decode::hextile(wire, fb, r).await?,
                    _ => decode::zrle(wire, fb, zrle, r).await?,
                }
                if w > 0 && h > 0 {
                    dirty.add_rect(r);
                }
            }
            encoding::CURSOR => {
                let msg = match decode::cursor(wire, w, h).await? {
                    Some(rgba) => frames::pointer_rgba_message(
                        w,
                        h,
                        x.min(w.saturating_sub(1)),
                        y.min(h.saturating_sub(1)),
                        &rgba,
                    ),
                    None => frames::simple_message(frames::POINTER_HIDDEN),
                };
                if !frames.send(msg) {
                    return Ok(true);
                }
            }
            encoding::DESKTOP_SIZE => {
                tracing::info!(width = w, height = h, "vnc desktop size (DesktopSize)");
                if resize(fb, dirty, frames, events, w, h)? {
                    return Ok(true);
                }
            }
            encoding::EXTENDED_DESKTOP_SIZE => {
                let screens = wire.u8().await?;
                wire.skip(3).await?;
                let mut first = None;
                let mut layout = String::new();
                for i in 0..screens {
                    let id = wire.u32().await?;
                    let (sx, sy, sw, sh) = (
                        wire.u16().await?,
                        wire.u16().await?,
                        wire.u16().await?,
                        wire.u16().await?,
                    );
                    let flags = wire.u32().await?;
                    if i == 0 {
                        first = Some(Screen { id, flags });
                    }
                    layout.push_str(&format!(" [{id}: {sw}x{sh} at {sx},{sy}]"));
                }
                tracing::info!(
                    reason = x,
                    status = y,
                    width = w,
                    height = h,
                    screens = %layout.trim_start(),
                    "vnc desktop layout"
                );
                if let Some(first) = first {
                    let _ = events.send(ReaderEvent::Layout {
                        first,
                        screens,
                        reason: x,
                    });
                }
                // x is the reason (1: our request), y the status (0: success). A refusal
                // leaves the desktop as it was: its size is not taken, since some servers
                // echo the size we asked for instead of the one they kept.
                if x == 1 && y != 0 {
                    tracing::info!(status = y, "vnc server refused the desktop size");
                } else if (w, h) != (fb.width, fb.height)
                    && resize(fb, dirty, frames, events, w, h)?
                {
                    return Ok(true);
                }
            }
            encoding::LAST_RECT => break,
            encoding::DESKTOP_NAME => {
                let _ = rfb::read_reason(wire).await?;
            }
            other => {
                return Err(protocol(format!(
                    "the server used encoding {other}, which was not offered"
                )));
            }
        }
    }
    Ok(false)
}

/// New framebuffer size. Returns true if the frontend's channel is gone.
fn resize(
    fb: &mut Framebuffer,
    dirty: &mut DirtyRegion,
    frames: &SharedFrames,
    events: &mpsc::UnboundedSender<ReaderEvent>,
    width: u16,
    height: u16,
) -> Result<bool, SessionError> {
    rfb::check_size(width, height)?;
    *fb = Framebuffer::new(width, height);
    dirty.clear();
    tracing::info!(width, height, "vnc desktop resized");
    let _ = events.send(ReaderEvent::Resized { width, height });
    Ok(!frames.send(frames::size_message(width, height)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_size_is_clamped() {
        assert_eq!(clamp_desktop_size(10, 100_000), (64, 8192));
    }

    /// A scripted server: VNC auth, one raw rect, then a close.
    #[tokio::test]
    async fn reader_decodes_an_update_and_reports_the_end() {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let stream: BoxStream = Box::new(client);
        let (read_half, _write_half) = tokio::io::split(stream);
        let sent: Arc<std::sync::Mutex<Vec<Vec<u8>>>> = Arc::default();
        let sink = sent.clone();
        let frames: FrameSink = Box::new(move |m| {
            sink.lock().unwrap().push(m);
            true
        });
        let (tx, mut rx) = mpsc::unbounded_channel();
        let frames = Arc::new(SharedFrames::new(frames));
        let reader = tokio::spawn(read_loop(
            read_half,
            Framebuffer::new(4, 2),
            frames,
            tx,
            false,
        ));

        use tokio::io::AsyncWriteExt;
        // FramebufferUpdate with 2 rects: raw 1x1 at (1,1), and a desktop resize to 2x2.
        let mut m = vec![0, 0, 0, 2];
        m.extend_from_slice(&[0, 1, 0, 1, 0, 1, 0, 1, 0, 0, 0, 0]);
        m.extend_from_slice(&[10, 20, 30, 0]);
        m.extend_from_slice(&[0, 0, 0, 0, 0, 2, 0, 2]);
        m.extend_from_slice(&encoding::DESKTOP_SIZE.to_be_bytes());
        // Bell, then a clipboard message that is skipped.
        m.extend_from_slice(&[2, 3, 0, 0, 0, 0, 0, 0, 3, b'a', b'b', b'c']);
        server.write_all(&m).await.unwrap();
        drop(server);

        assert!(matches!(reader.await.unwrap(), Ok(EndReason::Server)));
        assert!(matches!(
            rx.recv().await,
            Some(ReaderEvent::Resized {
                width: 2,
                height: 2
            })
        ));
        assert!(matches!(rx.recv().await, Some(ReaderEvent::UpdateDone)));
        let sent = sent.lock().unwrap();
        // Initial size, then the resize. The raw rect was dropped with the old framebuffer.
        assert_eq!(sent[0], frames::size_message(4, 2));
        assert_eq!(sent[1], frames::size_message(2, 2));
        assert_eq!(sent.len(), 2);
    }

    #[tokio::test]
    async fn reader_passes_on_the_server_clipboard_only_when_shared() {
        for shared in [false, true] {
            let (client, mut server) = tokio::io::duplex(1024);
            let stream: BoxStream = Box::new(client);
            let (read_half, _write_half) = tokio::io::split(stream);
            let (tx, mut rx) = mpsc::unbounded_channel();
            let reader = tokio::spawn(read_loop(
                read_half,
                Framebuffer::new(4, 2),
                Arc::new(SharedFrames::new(Box::new(|_| true))),
                tx,
                shared,
            ));
            use tokio::io::AsyncWriteExt;
            server
                .write_all(&[3, 0, 0, 0, 0, 0, 0, 3, b'a', 0xE9, b'c'])
                .await
                .unwrap();
            drop(server);
            assert!(matches!(reader.await.unwrap(), Ok(EndReason::Server)));
            let text = match rx.recv().await {
                Some(ReaderEvent::Clipboard(text)) => Some(text.to_string()),
                _ => None,
            };
            assert_eq!(text.as_deref(), shared.then_some("aéc"));
        }
    }

    #[test]
    fn multi_screen_desktops_are_not_resized() {
        let s = Screen { id: 1, flags: 0 };
        assert_eq!(Resizable::Unknown.next(s, 1, 0, false), Resizable::Yes(s));
        assert_eq!(
            Resizable::Unknown.next(s, 2, 0, false),
            Resizable::MultiScreen
        );
        // Our request answered; a later server-side change back to one screen.
        assert_eq!(Resizable::Yes(s).next(s, 1, 1, true), Resizable::Yes(s));
        assert_eq!(
            Resizable::MultiScreen.next(s, 1, 0, false),
            Resizable::Yes(s)
        );
    }

    /// The server in the field: its first ExtendedDesktopSize claims to answer our request
    /// (reason 1) before we sent one. It is never asked to resize, for the whole session.
    #[test]
    fn unsolicited_answers_make_a_server_untrusted() {
        let s = Screen { id: 1, flags: 0 };
        let r = Resizable::Unknown.next(s, 1, 1, false);
        assert_eq!(r, Resizable::Untrusted);
        assert_eq!(r.next(s, 1, 0, false), Resizable::Untrusted);
        assert_eq!(r.next(s, 1, 1, true), Resizable::Untrusted);
    }

    /// A two-screen server refuses our SetDesktopSize but echoes the size we asked for; the
    /// framebuffer keeps its size and the next full-size update still fits.
    #[tokio::test]
    async fn reader_keeps_the_size_when_a_resize_is_refused() {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let stream: BoxStream = Box::new(client);
        let (read_half, _write_half) = tokio::io::split(stream);
        let (tx, mut rx) = mpsc::unbounded_channel();
        let reader = tokio::spawn(read_loop(
            read_half,
            Framebuffer::new(4, 2),
            Arc::new(SharedFrames::new(Box::new(|_| true))),
            tx,
            false,
        ));

        use tokio::io::AsyncWriteExt;
        let mut m = vec![0, 0, 0, 2];
        // ExtendedDesktopSize: reason 1 (our request), status 3 (invalid layout), 2x2.
        m.extend_from_slice(&[0, 1, 0, 3, 0, 2, 0, 2]);
        m.extend_from_slice(&encoding::EXTENDED_DESKTOP_SIZE.to_be_bytes());
        m.extend_from_slice(&[2, 0, 0, 0]);
        for (id, x) in [(7u32, 0u16), (8, 2)] {
            m.extend_from_slice(&id.to_be_bytes());
            m.extend_from_slice(&x.to_be_bytes());
            m.extend_from_slice(&[0, 0, 0, 2, 0, 2]);
            m.extend_from_slice(&[0, 0, 0, 0]);
        }
        // Raw rect covering the whole 4x2 desktop.
        m.extend_from_slice(&[0, 0, 0, 0, 0, 4, 0, 2, 0, 0, 0, 0]);
        m.extend_from_slice(&[0; 4 * 2 * 4]);
        server.write_all(&m).await.unwrap();
        drop(server);

        assert!(matches!(reader.await.unwrap(), Ok(EndReason::Server)));
        assert!(matches!(
            rx.recv().await,
            Some(ReaderEvent::Layout {
                first: Screen { id: 7, flags: 0 },
                screens: 2,
                reason: 1
            })
        ));
        assert!(matches!(rx.recv().await, Some(ReaderEvent::UpdateDone)));
    }

    #[tokio::test]
    async fn reader_rejects_rects_outside_the_desktop() {
        let (client, mut server) = tokio::io::duplex(1024);
        let stream: BoxStream = Box::new(client);
        let (read_half, _write_half) = tokio::io::split(stream);
        let (tx, _rx) = mpsc::unbounded_channel();
        let reader = tokio::spawn(read_loop(
            read_half,
            Framebuffer::new(4, 2),
            Arc::new(SharedFrames::new(Box::new(|_| true))),
            tx,
            false,
        ));
        use tokio::io::AsyncWriteExt;
        let mut m = vec![0, 0, 0, 1];
        m.extend_from_slice(&[0, 3, 0, 0, 0, 2, 0, 1, 0, 0, 0, 0]);
        server.write_all(&m).await.unwrap();
        let err = reader.await.unwrap().unwrap_err();
        assert_eq!(err.kind, "protocol");
    }
}
