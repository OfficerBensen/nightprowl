//! RDP client on IronRDP. One tokio task per session, started by `SessionManager::open_rdp`.
//!
//! Connection: TCP → X.224 negotiation → TLS (see crate::tls) → certificate check and, if
//! needed, the user's confirmation → CredSSP/NLA → RDP connection sequence. Nothing
//! secret is sent before the certificate is trusted.
//!
//! Active session: server PDUs are decoded into an RGBA framebuffer; damaged regions are
//! batched and sent to the frontend at most every `FLUSH_INTERVAL` over the session's frame
//! channel (frames.rs). Input and resizes arrive as `RdpCmd`s from Tauri commands.
//!
//! Shared clipboard: only with the connection's "Share clipboard", over the CLIPRDR
//! channel (clipboard.rs); without it the channel is not offered to the server.

mod clipboard;
pub mod frames;
pub mod input;
#[cfg(test)]
mod integration;
mod scard;

use std::sync::Arc;
use std::time::Duration;

use ironrdp::cliprdr::CliprdrClient;
use ironrdp::connector::connection_activation::ConnectionActivationState;
use ironrdp::connector::sspi::generator::NetworkRequest;
use ironrdp::connector::{
    self, ClientConnector, ConnectionResult, ConnectorError, ConnectorErrorKind, ConnectorResult,
    Credentials, DesktopSize, ServerName,
};
use ironrdp::core::WriteBuf;
use ironrdp::displaycontrol::client::DisplayControlClient;
use ironrdp::dvc::DrdynvcClient;
use ironrdp::graphics::image_processing::PixelFormat;
use ironrdp::pdu::gcc::{ConnectionType, KeyboardType, RdpVersion};
use ironrdp::pdu::nego::SecurityProtocol;
use ironrdp::pdu::rdp::capability_sets::{MajorPlatformType, RailSupportLevel};
use ironrdp::pdu::rdp::client_info::{PerformanceFlags, TimezoneInfo};
use ironrdp::rdpdr::Rdpdr;
use ironrdp::rdpsnd::client::{NoopRdpsndBackend, Rdpsnd};
use ironrdp::session::image::DecodedImage;
use ironrdp::session::{
    ActiveStage, ActiveStageBuilder, ActiveStageOutput, GracefulDisconnectReason,
};
use ironrdp::svc::SvcProcessorMessages;
use ironrdp_tokio::{FramedWrite, TokioFramed};
use serde::Serialize;
use tokio::net::TcpStream;
use tokio::sync::{Notify, mpsc, oneshot};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::db::Db;
use crate::db::models::{AuthMethod, Connection};
use crate::db::tls_certs::Service;
use crate::session::{Emitter, HostKeyReply, SessionStatus};
use crate::ssh::client::SessionError;
use crate::tls;
use frames::{DirtyRegion, SharedFrames};
use input::InputEvent;

const TCP_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Covers negotiation, TLS and CredSSP, but not the time spent on a certificate prompt.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(60);
/// Longest gap between frame updates sent to the frontend (~60 per second).
const FLUSH_INTERVAL: Duration = Duration::from_millis(16);

/// Desktop size limits from MS-RDPEDISP 2.2.2.2.1: 200–8192, width even.
pub fn clamp_desktop_size(width: u32, height: u32) -> (u16, u16) {
    let w = width.clamp(200, 8192) & !1;
    let h = height.clamp(200, 8192);
    (
        u16::try_from(w).unwrap_or(8192),
        u16::try_from(h).unwrap_or(8192),
    )
}

pub enum RdpCmd {
    Input(Vec<InputEvent>),
    Resize {
        width: u16,
        height: u16,
    },
    /// Send frames to another window from now on (the desktop was popped out), starting
    /// with the whole desktop. The reply carries the session's info for that window; it
    /// is dropped (an error for the caller) if the session is not connected yet.
    Attach {
        frames: FrameSink,
        reply: oneshot::Sender<RdpInfo>,
    },
    /// The desktop got focus: offer the local clipboard to the server if it changed.
    ClipboardSync,
    Close,
}

/// Sends one binary frame message; returns false once the frontend's channel is gone.
pub type FrameSink = Box<dyn Fn(Vec<u8>) -> bool + Send + Sync>;

pub struct RdpParams {
    pub id: Uuid,
    pub connection: Connection,
    pub secret: Option<Zeroizing<String>>,
    pub width: u16,
    pub height: u16,
    pub frames: FrameSink,
}

/// Security of the established session, for the tab's info panel and the log.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RdpInfo {
    /// Who signed in: the saved username, or the one typed at the prompt.
    pub username: String,
    /// "NLA (CredSSP)" or "TLS".
    pub security: String,
    pub tls_version: String,
    pub tls_cipher_suite: String,
    pub certificate_fingerprint: String,
    pub certificate_subject: String,
    /// "system" (chains to the OS trust store) or "pinned" (trusted by the user).
    pub certificate_trust: &'static str,
    /// The local smart-card reader is redirected to the server.
    pub smart_card: bool,
    /// The clipboard is shared with the server.
    pub clipboard: bool,
    pub width: u16,
    pub height: u16,
}

type Framed = TokioFramed<tokio_rustls::client::TlsStream<TcpStream>>;

struct Connected {
    result: ConnectionResult,
    framed: Framed,
    info: RdpInfo,
    /// Set when the smart-card reader is redirected: signalled when a card call completes.
    scard_wake: Option<Arc<Notify>>,
    /// Set when the clipboard is shared: events from the CLIPRDR channel.
    clip_events: Option<mpsc::UnboundedReceiver<clipboard::ClipEvent>>,
}

/// CredSSP only needs the network for Kerberos KDC requests. They are not supported,
/// so authentication uses NTLM.
struct NoNetwork;

impl ironrdp_tokio::NetworkClient for NoNetwork {
    async fn send(&mut self, _request: &NetworkRequest) -> ConnectorResult<Vec<u8>> {
        Err(ConnectorError::new(
            "Kerberos KDC requests are not supported",
            ConnectorErrorKind::General,
        ))
    }
}

/// "DOMAIN\user" → (Some(DOMAIN), user). "user@domain" is passed to the server as is.
fn split_domain(username: &str) -> (Option<String>, String) {
    match username.split_once('\\') {
        Some((domain, user)) if !domain.is_empty() => (Some(domain.to_owned()), user.to_owned()),
        _ => (None, username.to_owned()),
    }
}

fn platform() -> MajorPlatformType {
    if cfg!(windows) {
        MajorPlatformType::WINDOWS
    } else if cfg!(target_os = "macos") {
        MajorPlatformType::MACINTOSH
    } else {
        MajorPlatformType::UNIX
    }
}

fn build_config(
    conn: &Connection,
    secret: Option<&Zeroizing<String>>,
    width: u16,
    height: u16,
) -> Result<connector::Config, SessionError> {
    let (domain, username) = split_domain(&conn.username);
    // With a password, NLA (CredSSP) and TLS are both offered and the server picks, as
    // mstsc does: servers without NLA (xrdp) then receive the credentials in the Client
    // Info PDU. Either way nothing is sent before the certificate is trusted, and the tab
    // flags a session without NLA. With auth method "none", only TLS is offered and the
    // server shows its own sign-in screen.
    let (credentials, has_password) = match conn.auth_method {
        AuthMethod::Password => {
            let Some(secret) = secret else {
                return Err(SessionError::new(
                    "secret_required",
                    "a password is required",
                ));
            };
            // IronRDP keeps the password in a plain String for the connection sequence;
            // our copy is zeroized when `secret` is dropped.
            let password = secret.as_str().to_owned();
            (Credentials::UsernamePassword { username, password }, true)
        }
        AuthMethod::None => (
            Credentials::UsernamePassword {
                username,
                password: String::new(),
            },
            false,
        ),
        // The reader is redirected and the user signs in with the card (and its PIN) on
        // the server's own sign-in screen. CredSSP would need the PIN here and Kerberos
        // PKINIT, so only TLS is offered; the tab flags the session as "No NLA".
        AuthMethod::SmartCard => (
            Credentials::UsernamePassword {
                username,
                password: String::new(),
            },
            false,
        ),
        AuthMethod::Key | AuthMethod::Agent => {
            return Err(SessionError::new(
                "unsupported",
                "RDP connections use a password",
            ));
        }
    };
    #[expect(
        deprecated,
        reason = "a Config literal must name every field, including the deprecated one"
    )]
    Ok(connector::Config {
        credentials,
        domain,
        enable_tls: true,
        enable_credssp: has_password,
        enable_standard_rdp_security: false,
        keyboard_type: KeyboardType::IBM_ENHANCED,
        keyboard_subtype: 0,
        // 0: the server uses its own default layout; scancodes are layout-independent.
        keyboard_layout: 0,
        keyboard_functional_keys_count: 12,
        connection_type: ConnectionType::Lan,
        ime_file_name: String::new(),
        dig_product_id: String::new(),
        desktop_size: DesktopSize { width, height },
        monitor_layout: None,
        bitmap: None,
        client_build: 0,
        client_name: "Nightprowl".to_owned(),
        client_dir: "C:\\Windows\\System32\\mstscax.dll".to_owned(),
        platform: platform(),
        // The server sends pointer shapes; the frontend shows them as CSS cursors.
        enable_server_pointer: true,
        pointer_software_rendering: false,
        request_data: None,
        autologon: has_password,
        enable_audio_playback: false,
        enable_audio_capture: false,
        audio_playback_mode: None,
        compression_type: None,
        multitransport_flags: None,
        support_dyn_vc_gfx_protocol: false,
        rdp_version: RdpVersion::V5_PLUS,
        performance_flags: PerformanceFlags::default(),
        desktop_scale_factor: 0,
        desktop_physical_size: None,
        desktop_orientation: None,
        device_scale_factor: None,
        monitor_extended_layout: None,
        relative_mouse_input: false,
        hardware_id: None,
        license_cache: None,
        timezone_info: TimezoneInfo::default(),
        alternate_shell: String::new(),
        work_dir: String::new(),
        remote_application_mode: false,
        rail_support_level: RailSupportLevel::empty(),
    })
}

fn connector_error(e: &ConnectorError) -> SessionError {
    let detail = e.report().to_string();
    match e.kind() {
        ConnectorErrorKind::Negotiation(_) if detail.contains("HYBRID_REQUIRED") => {
            SessionError::new(
                "protocol",
                "the server requires Network Level Authentication (NLA), which smart-card sign-in cannot use; \
             the server must allow connections without NLA for smart-card sign-in",
            )
        }
        ConnectorErrorKind::Credssp(_) | ConnectorErrorKind::AccessDenied => SessionError::new(
            "auth_failed",
            format!("the server rejected the sign-in ({detail})"),
        ),
        ConnectorErrorKind::Negotiation(_) => {
            SessionError::new("protocol", format!("security negotiation failed: {detail}"))
        }
        _ => SessionError::new("protocol", detail),
    }
}

fn io_error(what: &str, e: &std::io::Error) -> SessionError {
    SessionError::new("network", format!("{what}: {e}"))
}

async fn connect(
    emit: &Emitter,
    reply: &HostKeyReply,
    db: &Db,
    conn: &Connection,
    secret: Option<Zeroizing<String>>,
    width: u16,
    height: u16,
) -> Result<Connected, SessionError> {
    let config = build_config(conn, secret.as_ref(), width, height)?;
    drop(secret);
    let smart_card = conn.auth_method == AuthMethod::SmartCard;
    if smart_card {
        let available = tauri::async_runtime::spawn_blocking(scard::reader_available)
            .await
            .map_err(|e| {
                SessionError::new("card_error", format!("the smart-card check failed: {e}"))
            })?
            .map_err(|e| SessionError::new("card_unavailable", e))?;
        if !available {
            return Err(SessionError::new(
                "card_unavailable",
                "no smart-card reader is connected",
            ));
        }
    }

    let tcp = tokio::time::timeout(
        TCP_CONNECT_TIMEOUT,
        TcpStream::connect((conn.host.as_str(), conn.port)),
    )
    .await
    .map_err(|_| SessionError::new("network", "the connection timed out"))?
    .map_err(|e| io_error("could not connect", &e))?;
    let _ = tcp.set_nodelay(true);
    let client_addr = tcp
        .local_addr()
        .map_err(|e| io_error("could not read the local address", &e))?;

    let mut connector = ClientConnector::new(config, client_addr).with_static_channel(
        // Display Control lets the remote desktop follow the tab's size.
        DrdynvcClient::new().with_dynamic_channel(DisplayControlClient::new(|_| Ok(Vec::new()))),
    );
    let mut scard_wake = None;
    if smart_card {
        let backend = scard::PcscBackend::new();
        scard_wake = Some(backend.waker());
        connector = connector
            // Servers only use RDPDR when RDPSND is also present; audio is discarded.
            .with_static_channel(Rdpsnd::new(Box::new(NoopRdpsndBackend)))
            .with_static_channel(
                Rdpdr::new(Box::new(backend), "Nightprowl".to_owned())
                    .with_smartcard(scard::DEVICE_ID),
            );
    }
    let mut clip_events = None;
    if conn.shared_clipboard {
        let (backend, events) = clipboard::Backend::new();
        clip_events = Some(events);
        connector = connector.with_static_channel(CliprdrClient::new(Box::new(backend)));
    }
    let mut framed = TokioFramed::new(tcp);

    let (tls, cert, should_upgrade) = tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
        let should_upgrade = ironrdp_tokio::connect_begin(&mut framed, &mut connector)
            .await
            .map_err(|e| connector_error(&e))?;
        let (tls, cert) = tls::upgrade(framed.into_inner_no_leftover(), &conn.host)
            .await
            .map_err(|e| io_error("TLS handshake failed", &e))?;
        Ok::<_, SessionError>((tls, cert, should_upgrade))
    })
    .await
    .map_err(|_| SessionError::new("network", "the server did not respond in time"))??;

    let trust =
        tls::check_certificate(emit, reply, db, Service::Rdp, &conn.host, conn.port, &cert).await?;
    emit.status(&SessionStatus::Authenticating);

    let upgraded = ironrdp_tokio::mark_as_upgraded(should_upgrade, &mut connector);
    let mut framed = TokioFramed::new(tls);
    let result = tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        ironrdp_tokio::connect_finalize(
            upgraded,
            connector,
            &mut framed,
            &mut NoNetwork,
            ServerName::new(conn.host.clone()),
            cert.public_key.clone(),
            None,
        ),
    )
    .await
    .map_err(|_| SessionError::new("network", "the server did not respond in time"))?
    .and_then(connector::ConnectionOutcome::into_connected)
    .map_err(|e| connector_error(&e))?;

    let security = if result
        .selected_protocol
        .intersects(SecurityProtocol::HYBRID | SecurityProtocol::HYBRID_EX)
    {
        "NLA (CredSSP)"
    } else {
        "TLS"
    };
    let info = RdpInfo {
        username: conn.username.clone(),
        security: security.to_owned(),
        tls_version: cert.version.clone(),
        tls_cipher_suite: cert.cipher_suite.clone(),
        certificate_fingerprint: cert.fingerprint.clone(),
        certificate_subject: cert.subject.clone(),
        certificate_trust: trust,
        smart_card,
        clipboard: clip_events.is_some(),
        width: result.desktop_size.width,
        height: result.desktop_size.height,
    };
    Ok(Connected {
        result,
        framed,
        info,
        scard_wake,
        clip_events,
    })
}

pub async fn run(
    emit: Arc<Emitter>,
    db: Arc<Db>,
    params: RdpParams,
    mut rx: mpsc::UnboundedReceiver<RdpCmd>,
    host_key_reply: HostKeyReply,
) {
    let RdpParams {
        id,
        connection: conn,
        secret,
        width,
        height,
        frames,
    } = params;
    emit.status(&SessionStatus::Connecting);
    tracing::info!(session = %id, connection = %conn.id, host = %conn.host, port = conn.port, "rdp connecting");

    let connecting = connect(&emit, &host_key_reply, &db, &conn, secret, width, height);
    let early_close = async {
        loop {
            match rx.recv().await {
                Some(RdpCmd::Close) | None => break,
                // Input and resizes before the session is up are dropped.
                Some(_) => {}
            }
        }
    };
    let connected = tokio::select! {
        r = connecting => match r {
            Ok(c) => c,
            Err(e) => { emit.fail(e); return; }
        },
        () = early_close => {
            tracing::info!(session = %id, "rdp connect cancelled");
            emit.status(&SessionStatus::Closed { exit_status: None });
            return;
        }
    };
    let Connected {
        result,
        framed,
        info,
        scard_wake,
        clip_events,
    } = connected;
    tracing::info!(
        session = %id,
        security = %info.security,
        tls = %info.tls_version,
        cipher = %info.tls_cipher_suite,
        trust = info.certificate_trust,
        smart_card = info.smart_card,
        clipboard = info.clipboard,
        width = info.width,
        height = info.height,
        "rdp connected"
    );
    emit.status(&SessionStatus::Connected {
        algorithms: None,
        rdp: Some(Box::new(info.clone())),
        vnc: None,
        jump_hosts: Vec::new(),
        forwards: Vec::new(),
    });

    let outcome = active_session(
        result,
        framed,
        &info,
        frames,
        &mut rx,
        scard_wake,
        clip_events,
    )
    .await;
    match outcome {
        Ok(reason) => {
            tracing::info!(session = %id, ?reason, "rdp disconnected");
            emit.status(&SessionStatus::Closed { exit_status: None });
        }
        Err(e) => emit.fail(e.after_connect()),
    }
}

#[derive(Debug)]
enum EndReason {
    User,
    Server,
    FrontendGone,
}

fn session_error(e: &ironrdp::session::SessionError) -> SessionError {
    SessionError::new("protocol", e.report().to_string())
}

async fn write(writer: &mut impl FramedWrite, frame: &[u8]) -> Result<(), SessionError> {
    writer
        .write_all(frame)
        .await
        .map_err(|e| io_error("could not send to the server", &e))
}

async fn active_session(
    result: ConnectionResult,
    framed: Framed,
    info: &RdpInfo,
    frames: FrameSink,
    rx: &mut mpsc::UnboundedReceiver<RdpCmd>,
    scard_wake: Option<Arc<Notify>>,
    clip_events: Option<mpsc::UnboundedReceiver<clipboard::ClipEvent>>,
) -> Result<EndReason, SessionError> {
    let frames = SharedFrames::new(frames);
    let has_scard = scard_wake.is_some();
    let scard_wake = scard_wake.unwrap_or_default();
    let has_clip = clip_events.is_some();
    let mut clip_events = clip_events.unwrap_or_else(|| mpsc::unbounded_channel().1);
    let mut clip = clipboard::Clipboard::default();
    let mut image = DecodedImage::new(
        PixelFormat::RgbA32,
        result.desktop_size.width,
        result.desktop_size.height,
    );
    let activation_factory = result.activation_factory;
    let mut stage: ActiveStage = ActiveStageBuilder {
        static_channels: result.static_channels,
        user_channel_id: result.user_channel_id,
        io_channel_id: result.io_channel_id,
        message_channel_id: result.message_channel_id,
        share_id: result.share_id,
        compression_type: result.compression_type,
        enable_server_pointer: result.enable_server_pointer,
        pointer_software_rendering: result.pointer_software_rendering,
    }
    .build();
    let (mut reader, mut writer) = ironrdp_tokio::split_tokio_framed(framed);
    let mut input_db = ironrdp::input::Database::new();
    let mut dirty = DirtyRegion::default();
    let mut flush = tokio::time::interval(FLUSH_INTERVAL);
    flush.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    if !frames.send(frames::size_message(image.width(), image.height())) {
        return Ok(EndReason::FrontendGone);
    }

    loop {
        tokio::select! {
            pdu = reader.read_pdu() => {
                let (action, payload) = pdu.map_err(|e| io_error("connection lost", &e))?;
                let outputs = stage
                    .process(&mut image, action, &payload, reader.last_read_at())
                    .map_err(|e| session_error(&e))?;
                let damage = stage.take_damage_regions();
                let had_damage = !damage.is_empty();
                for r in &damage {
                    dirty.add(r);
                }
                for out in outputs {
                    match out {
                        ActiveStageOutput::ResponseFrame(frame) => write(&mut writer, &frame).await?,
                        ActiveStageOutput::GraphicsUpdate(r) if !had_damage => dirty.add(&r),
                        ActiveStageOutput::PointerDefault => {
                            frames.send(frames::simple_message(frames::POINTER_DEFAULT));
                        }
                        ActiveStageOutput::PointerHidden => {
                            frames.send(frames::simple_message(frames::POINTER_HIDDEN));
                        }
                        ActiveStageOutput::PointerBitmap(p) => {
                            frames.send(frames::pointer_message(&p));
                        }
                        ActiveStageOutput::Terminate(reason) => {
                            return Ok(match reason {
                                GracefulDisconnectReason::UserInitiated => EndReason::User,
                                _ => EndReason::Server,
                            });
                        }
                        ActiveStageOutput::DeactivateAll => {
                            // Deactivation-Reactivation Sequence (MS-RDPBCGR 1.3.1.3), e.g.
                            // after a resize through Display Control.
                            let mut seq = activation_factory.create();
                            let mut buf = WriteBuf::new();
                            loop {
                                let written = ironrdp_tokio::single_sequence_step_read(&mut reader, &mut seq, &mut buf)
                                    .await
                                    .map_err(|e| connector_error(&e))?;
                                if written.size().is_some() {
                                    write(&mut writer, buf.filled()).await?;
                                }
                                match seq.connection_activation_state() {
                                    ConnectionActivationState::Finalized {
                                        desktop_size,
                                        share_id,
                                        enable_server_pointer,
                                        pointer_software_rendering,
                                        static_channel_chunk_size,
                                        ..
                                    } => {
                                        if !stage.reactivate(
                                            activation_factory.io_channel_id(),
                                            activation_factory.user_channel_id(),
                                            share_id,
                                            enable_server_pointer,
                                            pointer_software_rendering,
                                            static_channel_chunk_size,
                                        ) {
                                            return Err(SessionError::new("protocol", "the server sent an invalid channel chunk size"));
                                        }
                                        image = DecodedImage::new(PixelFormat::RgbA32, desktop_size.width, desktop_size.height);
                                        dirty.clear();
                                        tracing::info!(width = desktop_size.width, height = desktop_size.height, "rdp desktop resized");
                                        if !frames.send(frames::size_message(desktop_size.width, desktop_size.height)) {
                                            return Ok(EndReason::FrontendGone);
                                        }
                                        break;
                                    }
                                    ConnectionActivationState::Redirected { .. } => {
                                        return Err(SessionError::new("protocol", "the server redirected the session, which is not supported"));
                                    }
                                    _ => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            () = scard_wake.notified(), if has_scard => {
                // Smart-card calls that completed on their own threads.
                let messages = stage
                    .get_svc_processor_mut::<Rdpdr>()
                    .map(Rdpdr::poll_deferred_messages)
                    .transpose()
                    .map_err(|e| SessionError::new("protocol", format!("smart-card redirection failed: {e}")))?
                    .unwrap_or_default();
                if !messages.is_empty() {
                    let frame = stage
                        .process_svc_processor_messages(SvcProcessorMessages::<Rdpdr>::new(messages))
                        .map_err(|e| session_error(&e))?;
                    write(&mut writer, &frame).await?;
                }
            }
            Some(event) = clip_events.recv(), if has_clip => {
                if let Some(frame) = clip.handle(&mut stage, event).await? {
                    write(&mut writer, &frame).await?;
                }
            }
            _ = flush.tick(), if !dirty.is_empty() => {
                if let Some(msg) = dirty.take_message(&image)
                    && !frames.send(msg)
                {
                    return Ok(EndReason::FrontendGone);
                }
            }
            cmd = rx.recv() => match cmd {
                Some(RdpCmd::Input(events)) => {
                    let mut fastpath = Vec::new();
                    for ev in &events {
                        if matches!(ev, InputEvent::ReleaseAll) {
                            fastpath.extend(input_db.release_all());
                        } else if let Some(op) = input::to_operation(ev) {
                            fastpath.extend(input_db.apply([op]));
                        }
                    }
                    if !fastpath.is_empty() {
                        let outputs = stage
                            .process_fastpath_input(&mut image, &fastpath)
                            .map_err(|e| session_error(&e))?;
                        for out in outputs {
                            if let ActiveStageOutput::ResponseFrame(frame) = out {
                                write(&mut writer, &frame).await?;
                            }
                        }
                    }
                }
                Some(RdpCmd::Resize { width, height }) => {
                    if width == image.width() && height == image.height() {
                        continue;
                    }
                    match stage.encode_resize(u32::from(width), u32::from(height), None, None) {
                        Some(Ok(frame)) => write(&mut writer, &frame).await?,
                        Some(Err(e)) => tracing::warn!(error = %e.report(), "could not encode a resize"),
                        // Display Control is not available (yet); the desktop keeps its size.
                        None => {}
                    }
                }
                Some(RdpCmd::Attach { frames: sink, reply }) => {
                    // If the new window is already gone, the reply is dropped and the
                    // session ends at the next frame.
                    if frames.replace(sink) {
                        // Pending damage is covered by the full image.
                        dirty.clear();
                        if let Some(msg) = frames::full_image_message(&image) {
                            frames.send(msg);
                        }
                        let _ = reply.send(info.clone());
                    }
                }
                Some(RdpCmd::ClipboardSync) => {
                    if has_clip && let Some(frame) = clip.sync(&mut stage).await? {
                        write(&mut writer, &frame).await?;
                    }
                }
                Some(RdpCmd::Close) | None => {
                    if let Ok(outputs) = stage.graceful_shutdown() {
                        for out in outputs {
                            if let ActiveStageOutput::ResponseFrame(frame) = out {
                                let _ = writer.write_all(&frame).await;
                            }
                        }
                    }
                    return Ok(EndReason::User);
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_size_is_clamped_and_even() {
        assert_eq!(clamp_desktop_size(1001, 50), (1000, 200));
        assert_eq!(clamp_desktop_size(100_000, 100_000), (8192, 8192));
    }

    #[test]
    fn domain_is_split_from_backslash_usernames() {
        assert_eq!(
            split_domain("CORP\\alice"),
            (Some("CORP".into()), "alice".into())
        );
        assert_eq!(split_domain("alice@corp"), (None, "alice@corp".into()));
        assert_eq!(split_domain("\\alice"), (None, "\\alice".into()));
    }
}
