//! SessionManager: live sessions keyed by UUID, each running in its own tokio task.
//!
//! Events sent to the frontend (the id is chosen by the frontend so it can subscribe
//! before the session starts):
//! - `session:{id}:status`  — `SessionStatus`
//! - `session:{id}:hostkey` — `HostKeyRequest`, answered with `answer_host_key`
//! - `session:{id}:secret`  — `SecretRequest`: a jump host needs a password, passphrase or
//!   PIN; answered with `answer_secret` (the secret goes straight back, nothing keeps it)
//! - `session:{id}:data`    — terminal output as a UTF-8 string
//!
//! Telnet, serial, WSL and local shell terminals (see telnet/, serial.rs, wsl.rs,
//! local_shell.rs) use the same events and commands as SSH ones.
//!
//! RDP and VNC sessions (see rdp/, vnc/) use the same status and host-key events (the
//! "host key" is the server's TLS certificate); their frames go over a Tauri channel
//! instead.
//!
//! Terminal output and frames are forwarded only; they are never logged.
//!
//! Once connected, the session's SSH handle is shared so SFTP (see sftp/) can open its
//! own channel on the same connection without going through the terminal task.

#[cfg(test)]
pub(crate) mod integration;
pub(crate) mod utf8;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use russh::client::Handle;
use russh::{ChannelMsg, Disconnect};
use russh_sftp::client::SftpSession;
use serde::Serialize;
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::db::Db;
use crate::db::models::{AuthMethod, Connection, Protocol};
use crate::error::{AppError, AppResult};
use crate::local_shell;
use crate::rdp::{self, RdpCmd, RdpInfo, RdpParams, input::InputEvent};
use crate::serial;
use crate::smartcard::{self, CardManager};
use crate::ssh::client::{
    self, CardAuth, ClientHandler, HostKeyGate, NegotiatedAlgorithms, SessionError,
};
use crate::ssh::forward::{self, ForwardStatus, RemoteRoutes};
use crate::ssh::x11::{self, X11Forward};
use crate::ssh::xserver::BundledXServer;
use crate::telnet;
use crate::vnc::{self, VncCmd, VncInfo, VncParams};
use crate::wsl;
use utf8::Utf8Decoder;

/// Where session events go. Implemented by the Tauri app handle; tests can capture.
pub trait EventSink: Send + Sync + 'static {
    fn emit(&self, event: &str, payload: serde_json::Value);
}

impl EventSink for tauri::AppHandle {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        if let Err(e) = tauri::Emitter::emit(self, event, payload) {
            tracing::warn!(event, error = %e, "could not emit event");
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
// A status is built, serialized once and dropped; boxing `Connected` would buy nothing.
#[allow(clippy::large_enum_variant)]
pub enum SessionStatus {
    Connecting,
    /// Waiting for the user to accept or reject the host key.
    HostKey,
    Authenticating,
    #[serde(rename_all = "camelCase")]
    Connected {
        /// SSH only.
        algorithms: Option<NegotiatedAlgorithms>,
        /// RDP only.
        rdp: Option<Box<RdpInfo>>,
        /// VNC only.
        vnc: Option<Box<VncInfo>>,
        /// SSH and Telnet: the jump hosts on the way, outermost first.
        #[serde(skip_serializing_if = "Vec::is_empty", default)]
        jump_hosts: Vec<JumpHostInfo>,
        /// SSH only: the connection's port forwards and whether each one started.
        #[serde(skip_serializing_if = "Vec::is_empty", default)]
        forwards: Vec<ForwardStatus>,
    },
    #[serde(rename_all = "camelCase")]
    Closed {
        exit_status: Option<u32>,
    },
    Error {
        error: SessionError,
    },
}

impl SessionStatus {
    /// Connected, for a terminal with nothing negotiated to show (Telnet, serial, WSL,
    /// local shell).
    pub(crate) fn terminal_connected(jump_hosts: Vec<JumpHostInfo>) -> Self {
        SessionStatus::Connected {
            algorithms: None,
            rdp: None,
            vnc: None,
            jump_hosts,
            forwards: Vec::new(),
        }
    }
}

/// A jump host the session went through, for the info panel.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JumpHostInfo {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub algorithms: Option<NegotiatedAlgorithms>,
}

/// What the user is asked when a jump host needs a secret that is not stored (or was wrong).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretRequest {
    /// "password", "passphrase" or "pin".
    pub kind: &'static str,
    /// The jump host's connection name.
    pub connection_name: String,
    pub host: String,
    /// Why it is asked again (the last one was rejected).
    pub message: Option<String>,
}

pub(crate) enum SessionCmd {
    Input(Vec<u8>),
    Resize {
        cols: u32,
        rows: u32,
    },
    /// Telnet and serial: send a break (network gear's way into its boot loader).
    Break,
    Close,
}

/// Waits for the user to close a session that is still connecting; anything typed until
/// then is dropped.
pub(crate) async fn closed_early(rx: &mut mpsc::UnboundedReceiver<SessionCmd>) {
    while !matches!(rx.recv().await, Some(SessionCmd::Close) | None) {}
}

/// The answer to `attach_desktop`, per protocol.
pub enum AttachReply {
    Rdp(oneshot::Receiver<RdpInfo>),
    Vnc(oneshot::Receiver<VncInfo>),
}

pub(crate) type HostKeyReply = Arc<Mutex<Option<oneshot::Sender<bool>>>>;
/// The pending jump-host secret question; `None` sent (or the sender dropped) means cancel.
type SecretReply = Arc<Mutex<Option<oneshot::Sender<Option<Zeroizing<String>>>>>>;
/// The authenticated SSH connection, set while the session is connected.
type HandleSlot = Arc<Mutex<Option<Arc<Handle<ClientHandler>>>>>;
/// The session's SFTP channel, opened on first use.
type SftpSlot = Arc<tokio::sync::Mutex<Option<Arc<SftpSession>>>>;

/// Seconds to wait for each SFTP reply (russh-sftp's default of 10 is short for slow
/// links and large directories).
const SFTP_TIMEOUT_SECS: u64 = 60;

enum Control {
    Ssh {
        tx: mpsc::UnboundedSender<SessionCmd>,
        handle: HandleSlot,
        sftp: SftpSlot,
    },
    /// Telnet, serial, WSL or a local shell.
    Terminal {
        tx: mpsc::UnboundedSender<SessionCmd>,
        protocol: Protocol,
    },
    Rdp {
        tx: mpsc::UnboundedSender<RdpCmd>,
    },
    Vnc {
        tx: mpsc::UnboundedSender<VncCmd>,
    },
}

struct SessionEntry {
    control: Control,
    host_key_reply: HostKeyReply,
    secret_reply: SecretReply,
}

#[derive(Default)]
pub struct SessionManager {
    sessions: Mutex<HashMap<Uuid, SessionEntry>>,
    /// Smart-card state shared by every SSH session (and the smart-card commands).
    cards: Arc<CardManager>,
    /// The X server bundled with the Windows build, for X11 forwarding.
    xserver: Arc<BundledXServer>,
}

pub struct OpenParams {
    pub id: Uuid,
    pub connection: Connection,
    pub secret: Option<Zeroizing<String>>,
    pub cols: u32,
    pub rows: u32,
    /// The jump hosts to go through, outermost first (see `repo::jump_chain`).
    pub jump_hosts: Vec<JumpHop>,
}

/// One jump host and its stored secret, if any.
pub struct JumpHop {
    pub connection: Connection,
    pub secret: Option<Zeroizing<String>>,
}

fn lock_err() -> AppError {
    AppError::Internal("session table lock poisoned".into())
}

/// Terminal size limits; also guards against nonsense from the frontend.
fn clamp_size(cols: u32, rows: u32) -> (u32, u32) {
    (cols.clamp(1, 1000), rows.clamp(1, 1000))
}

impl SessionManager {
    pub fn new(xserver: BundledXServer) -> Self {
        SessionManager {
            xserver: Arc::new(xserver),
            ..Self::default()
        }
    }

    pub fn cards(&self) -> &Arc<CardManager> {
        &self.cards
    }

    pub fn xserver(&self) -> &Arc<BundledXServer> {
        &self.xserver
    }

    fn register(&self, id: Uuid, control: Control) -> AppResult<(HostKeyReply, SecretReply)> {
        let host_key_reply: HostKeyReply = Arc::new(Mutex::new(None));
        let secret_reply: SecretReply = Arc::new(Mutex::new(None));
        let mut map = self.sessions.lock().map_err(|_| lock_err())?;
        if map.contains_key(&id) {
            return Err(AppError::InvalidInput(
                "session id is already in use".into(),
            ));
        }
        map.insert(
            id,
            SessionEntry {
                control,
                host_key_reply: host_key_reply.clone(),
                secret_reply: secret_reply.clone(),
            },
        );
        Ok((host_key_reply, secret_reply))
    }

    /// Registers the session and starts its task. Returns immediately; progress is
    /// reported through `session:{id}:status` events.
    pub fn open_ssh(
        self: &Arc<Self>,
        events: Arc<dyn EventSink>,
        db: Arc<Db>,
        params: OpenParams,
    ) -> AppResult<()> {
        let cards = CardAuth {
            manager: self.cards.clone(),
            module: smartcard::module_path(&db)?.0,
        };
        let (tx, rx) = mpsc::unbounded_channel();
        let handle: HandleSlot = Arc::new(Mutex::new(None));
        let (host_key_reply, secret_reply) = self.register(
            params.id,
            Control::Ssh {
                tx,
                handle: handle.clone(),
                sftp: Arc::default(),
            },
        )?;
        let manager = Arc::clone(self);
        let xserver = self.xserver.clone();
        tauri::async_runtime::spawn(async move {
            let id = params.id;
            run_ssh(
                events,
                db,
                params,
                cards,
                xserver,
                rx,
                Replies {
                    host_key: host_key_reply,
                    secret: secret_reply,
                },
                handle,
            )
            .await;
            manager.remove(id);
        });
        Ok(())
    }

    /// Registers a Telnet, serial, WSL or local shell session and starts its task; like `open_ssh`.
    pub fn open_terminal(
        self: &Arc<Self>,
        events: Arc<dyn EventSink>,
        db: Arc<Db>,
        mut params: OpenParams,
    ) -> AppResult<()> {
        let protocol = params.connection.protocol;
        if !matches!(
            protocol,
            Protocol::Telnet | Protocol::Serial | Protocol::Wsl | Protocol::Shell
        ) {
            return Err(AppError::InvalidInput(format!(
                "{} connections cannot open a plain terminal",
                protocol.as_str()
            )));
        }
        (params.cols, params.rows) = clamp_size(params.cols, params.rows);
        // A Telnet connection's SSH tunnel may sign in with a smart card.
        let cards = CardAuth {
            manager: self.cards.clone(),
            module: smartcard::module_path(&db)?.0,
        };
        let id = params.id;
        let (tx, rx) = mpsc::unbounded_channel();
        let (host_key, secret) = self.register(id, Control::Terminal { tx, protocol })?;
        let manager = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            let emit = Arc::new(Emitter { events, id });
            match protocol {
                Protocol::Serial => serial::run(emit, params, rx).await,
                Protocol::Wsl => wsl::run(emit, params, rx).await,
                Protocol::Shell => local_shell::run(emit, params, rx).await,
                _ => telnet::run(emit, db, params, rx, Replies { host_key, secret }, cards).await,
            }
            manager.remove(id);
        });
        Ok(())
    }

    /// Registers an RDP session and starts its task; like `open_ssh`.
    pub fn open_rdp(
        self: &Arc<Self>,
        events: Arc<dyn EventSink>,
        db: Arc<Db>,
        params: RdpParams,
    ) -> AppResult<()> {
        let (tx, rx) = mpsc::unbounded_channel();
        let (host_key_reply, _) = self.register(params.id, Control::Rdp { tx })?;
        let manager = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            let id = params.id;
            let emit = Arc::new(Emitter { events, id });
            rdp::run(emit, db, params, rx, host_key_reply).await;
            manager.remove(id);
        });
        Ok(())
    }

    /// Registers a VNC session and starts its task; like `open_ssh`.
    pub fn open_vnc(
        self: &Arc<Self>,
        events: Arc<dyn EventSink>,
        db: Arc<Db>,
        params: VncParams,
    ) -> AppResult<()> {
        // An SSH tunnel's hops may sign in with a smart card.
        let cards = CardAuth {
            manager: self.cards.clone(),
            module: smartcard::module_path(&db)?.0,
        };
        let (tx, rx) = mpsc::unbounded_channel();
        let (host_key, secret) = self.register(params.id, Control::Vnc { tx })?;
        let manager = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            let id = params.id;
            let emit = Arc::new(Emitter { events, id });
            vnc::run(emit, db, params, rx, Replies { host_key, secret }, cards).await;
            manager.remove(id);
        });
        Ok(())
    }

    fn vnc_send(&self, id: Uuid, cmd: VncCmd) -> AppResult<()> {
        let map = self.sessions.lock().map_err(|_| lock_err())?;
        let entry = map
            .get(&id)
            .ok_or_else(|| AppError::NotFound(format!("session {id}")))?;
        let Control::Vnc { tx } = &entry.control else {
            return Err(AppError::InvalidInput("not a VNC session".into()));
        };
        tx.send(cmd)
            .map_err(|_| AppError::NotFound(format!("session {id} has ended")))
    }

    pub fn vnc_input(&self, id: Uuid, events: Vec<vnc::input::InputEvent>) -> AppResult<()> {
        self.vnc_send(id, VncCmd::Input(events))
    }

    /// Points an RDP or VNC session's frames at another window; the reply yields the
    /// session's info once the switch is made (an error if it is not connected).
    pub fn attach_desktop(&self, id: Uuid, frames: rdp::FrameSink) -> AppResult<AttachReply> {
        let map = self.sessions.lock().map_err(|_| lock_err())?;
        let entry = map
            .get(&id)
            .ok_or_else(|| AppError::NotFound(format!("session {id}")))?;
        let ended = || AppError::NotFound(format!("session {id} has ended"));
        match &entry.control {
            Control::Rdp { tx } => {
                let (reply, rx) = oneshot::channel();
                tx.send(RdpCmd::Attach { frames, reply })
                    .map_err(|_| ended())?;
                Ok(AttachReply::Rdp(rx))
            }
            Control::Vnc { tx } => {
                let (reply, rx) = oneshot::channel();
                tx.send(VncCmd::Attach { frames, reply })
                    .map_err(|_| ended())?;
                Ok(AttachReply::Vnc(rx))
            }
            Control::Ssh { .. } | Control::Terminal { .. } => {
                Err(AppError::InvalidInput("not a desktop session".into()))
            }
        }
    }

    /// The desktop got focus: an RDP or VNC session offers the local clipboard to the
    /// server if it changed (only when the connection shares its clipboard).
    pub fn desktop_clipboard_sync(&self, id: Uuid) -> AppResult<()> {
        let map = self.sessions.lock().map_err(|_| lock_err())?;
        let entry = map
            .get(&id)
            .ok_or_else(|| AppError::NotFound(format!("session {id}")))?;
        let sent = match &entry.control {
            Control::Rdp { tx } => tx.send(RdpCmd::ClipboardSync).is_ok(),
            Control::Vnc { tx } => tx.send(VncCmd::ClipboardSync).is_ok(),
            Control::Ssh { .. } | Control::Terminal { .. } => {
                return Err(AppError::InvalidInput("not a desktop session".into()));
            }
        };
        if sent {
            Ok(())
        } else {
            Err(AppError::NotFound(format!("session {id} has ended")))
        }
    }

    pub fn vnc_resize(&self, id: Uuid, width: u32, height: u32) -> AppResult<()> {
        let (width, height) = vnc::clamp_desktop_size(width, height);
        self.vnc_send(id, VncCmd::Resize { width, height })
    }

    fn rdp_send(&self, id: Uuid, cmd: RdpCmd) -> AppResult<()> {
        let map = self.sessions.lock().map_err(|_| lock_err())?;
        let entry = map
            .get(&id)
            .ok_or_else(|| AppError::NotFound(format!("session {id}")))?;
        let Control::Rdp { tx } = &entry.control else {
            return Err(AppError::InvalidInput("not an RDP session".into()));
        };
        tx.send(cmd)
            .map_err(|_| AppError::NotFound(format!("session {id} has ended")))
    }

    pub fn rdp_input(&self, id: Uuid, events: Vec<InputEvent>) -> AppResult<()> {
        self.rdp_send(id, RdpCmd::Input(events))
    }

    pub fn rdp_resize(&self, id: Uuid, width: u32, height: u32) -> AppResult<()> {
        let (width, height) = rdp::clamp_desktop_size(width, height);
        self.rdp_send(id, RdpCmd::Resize { width, height })
    }

    fn remove(&self, id: Uuid) {
        if let Ok(mut map) = self.sessions.lock() {
            map.remove(&id);
        }
    }

    fn send(&self, id: Uuid, cmd: SessionCmd) -> AppResult<()> {
        let map = self.sessions.lock().map_err(|_| lock_err())?;
        let entry = map
            .get(&id)
            .ok_or_else(|| AppError::NotFound(format!("session {id}")))?;
        let (Control::Ssh { tx, .. } | Control::Terminal { tx, .. }) = &entry.control else {
            return Err(AppError::InvalidInput("not a terminal session".into()));
        };
        tx.send(cmd)
            .map_err(|_| AppError::NotFound(format!("session {id} has ended")))
    }

    pub fn input(&self, id: Uuid, data: Vec<u8>) -> AppResult<()> {
        self.send(id, SessionCmd::Input(data))
    }

    pub fn resize(&self, id: Uuid, cols: u32, rows: u32) -> AppResult<()> {
        let (cols, rows) = clamp_size(cols, rows);
        self.send(id, SessionCmd::Resize { cols, rows })
    }

    /// Sends a break on a Telnet or serial session.
    pub fn send_break(&self, id: Uuid) -> AppResult<()> {
        let supported = {
            let map = self.sessions.lock().map_err(|_| lock_err())?;
            matches!(
                map.get(&id).map(|e| &e.control),
                None | Some(Control::Terminal {
                    protocol: Protocol::Telnet | Protocol::Serial,
                    ..
                })
            )
        };
        if !supported {
            return Err(AppError::InvalidInput(
                "only Telnet and serial sessions can send a break".into(),
            ));
        }
        self.send(id, SessionCmd::Break)
    }

    /// Closes the session. Succeeds if it has already ended.
    pub fn close(&self, id: Uuid) -> AppResult<()> {
        let map = self.sessions.lock().map_err(|_| lock_err())?;
        if let Some(entry) = map.get(&id) {
            // Rejects a pending host-key or secret prompt, then stops the task.
            if let Ok(mut reply) = entry.host_key_reply.lock() {
                reply.take();
            }
            if let Ok(mut reply) = entry.secret_reply.lock() {
                reply.take();
            }
            match &entry.control {
                Control::Ssh { tx, .. } | Control::Terminal { tx, .. } => {
                    let _ = tx.send(SessionCmd::Close);
                }
                Control::Rdp { tx } => {
                    let _ = tx.send(RdpCmd::Close);
                }
                Control::Vnc { tx } => {
                    let _ = tx.send(VncCmd::Close);
                }
            }
        }
        Ok(())
    }

    pub fn answer_host_key(&self, id: Uuid, accept: bool) -> AppResult<()> {
        let map = self.sessions.lock().map_err(|_| lock_err())?;
        let entry = map
            .get(&id)
            .ok_or_else(|| AppError::NotFound(format!("session {id}")))?;
        let sender = entry
            .host_key_reply
            .lock()
            .map_err(|_| lock_err())?
            .take()
            .ok_or_else(|| AppError::InvalidInput("no host key question is pending".into()))?;
        let _ = sender.send(accept);
        Ok(())
    }

    /// Answers a jump host's secret question; `None` cancels the connection.
    pub fn answer_secret(&self, id: Uuid, secret: Option<Zeroizing<String>>) -> AppResult<()> {
        let map = self.sessions.lock().map_err(|_| lock_err())?;
        let entry = map
            .get(&id)
            .ok_or_else(|| AppError::NotFound(format!("session {id}")))?;
        let sender = entry
            .secret_reply
            .lock()
            .map_err(|_| lock_err())?
            .take()
            .ok_or_else(|| AppError::InvalidInput("no secret question is pending".into()))?;
        let _ = sender.send(secret.filter(|s| !s.is_empty()));
        Ok(())
    }

    /// The session's SFTP client, opening an `sftp` subsystem channel on the session's
    /// SSH connection the first time. Fails if the session is not connected.
    pub async fn sftp(&self, id: Uuid) -> AppResult<Arc<SftpSession>> {
        let (handle, slot) = {
            let map = self.sessions.lock().map_err(|_| lock_err())?;
            let entry = map
                .get(&id)
                .ok_or_else(|| AppError::NotFound(format!("session {id}")))?;
            let Control::Ssh { handle, sftp, .. } = &entry.control else {
                return Err(AppError::InvalidInput(
                    "file transfer needs an SSH session".into(),
                ));
            };
            let handle = handle.lock().map_err(|_| lock_err())?.clone();
            (handle, sftp.clone())
        };
        let handle = handle
            .filter(|h| !h.is_closed())
            .ok_or_else(|| AppError::InvalidInput("the session is not connected".into()))?;
        let mut sftp = slot.lock().await;
        if let Some(s) = sftp.as_ref() {
            return Ok(s.clone());
        }
        let channel = handle
            .channel_open_session()
            .await
            .map_err(|e| AppError::Sftp(format!("could not open a channel: {e}")))?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|e| AppError::Sftp(format!("the server refused SFTP: {e}")))?;
        let session = SftpSession::new(channel.into_stream())
            .await
            .map_err(|e| AppError::Sftp(format!("SFTP did not start: {e}")))?;
        session.set_timeout(SFTP_TIMEOUT_SECS);
        tracing::info!(session = %id, "sftp channel opened");
        let session = Arc::new(session);
        *sftp = Some(session.clone());
        Ok(session)
    }
}

pub(crate) struct Emitter {
    events: Arc<dyn EventSink>,
    pub(crate) id: Uuid,
}

impl Emitter {
    #[cfg(all(test, unix))]
    pub(crate) fn new(events: Arc<dyn EventSink>, id: Uuid) -> Self {
        Emitter { events, id }
    }

    pub(crate) fn status(&self, status: &SessionStatus) {
        match serde_json::to_value(status) {
            Ok(v) => self.events.emit(&format!("session:{}:status", self.id), v),
            Err(e) => tracing::error!(error = %e, "could not serialize session status"),
        }
    }

    pub(crate) fn data(&self, text: String) {
        if !text.is_empty() {
            self.events.emit(
                &format!("session:{}:data", self.id),
                serde_json::Value::String(text),
            );
        }
    }

    pub(crate) fn fail(&self, error: SessionError) {
        tracing::warn!(session = %self.id, kind = error.kind, error = %error.message, "session failed");
        self.status(&SessionStatus::Error { error });
    }

    /// Shows the host-key (or certificate) prompt; the receiver yields the answer, and a
    /// dropped sender (tab closed) means "reject".
    pub(crate) fn ask_host_key(
        &self,
        reply: &HostKeyReply,
        req: &client::HostKeyRequest,
    ) -> oneshot::Receiver<bool> {
        let (tx, rx) = oneshot::channel();
        if let Ok(mut slot) = reply.lock() {
            *slot = Some(tx);
        }
        self.status(&SessionStatus::HostKey);
        match serde_json::to_value(req) {
            Ok(v) => self.events.emit(&format!("session:{}:hostkey", self.id), v),
            Err(e) => tracing::error!(error = %e, "could not serialize host key request"),
        }
        rx
    }

    /// Asks for a jump host's secret and waits for the answer (None: cancelled).
    async fn ask_secret(
        &self,
        reply: &SecretReply,
        req: &SecretRequest,
    ) -> Option<Zeroizing<String>> {
        let (tx, rx) = oneshot::channel();
        if let Ok(mut slot) = reply.lock() {
            *slot = Some(tx);
        }
        match serde_json::to_value(req) {
            Ok(v) => self.events.emit(&format!("session:{}:secret", self.id), v),
            Err(e) => {
                tracing::error!(error = %e, "could not serialize secret request");
                return None;
            }
        }
        tokio::time::timeout(SECRET_PROMPT_TIMEOUT, rx)
            .await
            .ok()
            .and_then(Result::ok)
            .flatten()
    }
}

/// How long a jump host's secret prompt waits for the user.
const SECRET_PROMPT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// Prompts for one jump host's secret before giving up.
const MAX_SECRET_PROMPTS: usize = 3;

/// The answer slots of an SSH session's prompts.
pub(crate) struct Replies {
    pub(crate) host_key: HostKeyReply,
    secret: SecretReply,
}

/// The kind of secret to ask for after a jump host's authentication failed this way, if
/// asking can help.
fn secret_kind(error: &SessionError, auth: AuthMethod) -> Option<&'static str> {
    match (error.kind, auth) {
        ("secret_required" | "auth_failed", AuthMethod::Password) => Some("password"),
        ("passphrase_required", AuthMethod::Key) => Some("passphrase"),
        ("pin_required" | "pin_incorrect", AuthMethod::SmartCard) => Some("pin"),
        _ => None,
    }
}

/// A jump host's failure as the session reports it: named, and never a kind that would
/// make the tab ask for the target's own password.
fn jump_error(name: &str, e: SessionError) -> SessionError {
    let kind = match e.kind {
        "network" | "host_key_rejected" | "negotiation" => e.kind,
        _ => "jump_host",
    };
    SessionError::new(kind, format!("jump host '{name}': {}", e.message))
}

/// Connects to and authenticates one jump host, through `via` when it is not the first.
async fn open_hop(
    emit: &Arc<Emitter>,
    db: &Arc<Db>,
    replies: &Replies,
    cards: &CardAuth,
    hop: JumpHop,
    via: Option<client::Via<'_>>,
) -> Result<(Handle<ClientHandler>, JumpHostInfo), SessionError> {
    let JumpHop {
        connection: conn,
        secret,
    } = hop;
    let ask_emit = emit.clone();
    let reply = replies.host_key.clone();
    let gate = HostKeyGate::new(
        db.clone(),
        conn.host.clone(),
        conn.port,
        conn.crypto_profile,
        Box::new(move |req: client::HostKeyRequest| ask_emit.ask_host_key(&reply, &req)),
    )
    .for_jump_host(&conn.name);
    let mut connected = client::connect(&conn, Arc::new(gate), None, Arc::default(), via)
        .await
        .map_err(|e| jump_error(&conn.name, e))?;
    emit.status(&SessionStatus::Authenticating);

    let mut secret = secret;
    let mut prompts = 0;
    loop {
        let err =
            match client::authenticate(&mut connected.handle, &conn, secret.take(), cards).await {
                Ok(()) => break,
                Err(e) => e,
            };
        let Some(kind) =
            secret_kind(&err, conn.auth_method).filter(|_| prompts < MAX_SECRET_PROMPTS)
        else {
            return Err(jump_error(&conn.name, err));
        };
        // A first "required" needs no explanation; a rejected one does.
        let message =
            (!matches!(err.kind, "secret_required" | "pin_required")).then(|| err.message.clone());
        prompts += 1;
        let req = SecretRequest {
            kind,
            connection_name: conn.name.clone(),
            host: conn.host.clone(),
            message,
        };
        match emit.ask_secret(&replies.secret, &req).await {
            Some(s) => secret = Some(s),
            None => {
                return Err(SessionError::new(
                    "jump_host",
                    format!("signing in to jump host '{}' was cancelled", conn.name),
                ));
            }
        }
    }
    if let Some(a) = &connected.algorithms {
        tracing::info!(
            jump_host = %conn.id,
            kex = %a.kex,
            host_key = %a.host_key,
            cipher = %a.cipher_client_to_server,
            strict_kex = a.strict_kex,
            profile = a.profile.as_str(),
            "jump host connected"
        );
    }
    let info = JumpHostInfo {
        name: conn.name.clone(),
        host: conn.host.clone(),
        port: conn.port,
        algorithms: connected.algorithms.clone(),
    };
    Ok((connected.handle, info))
}

/// The chain of jump hosts a session goes through (SSH's ProxyJump, or the SSH tunnel of a
/// VNC connection), each connected inside a `direct-tcpip` channel of the one before. It
/// stays up for as long as the session: each hop carries the next.
#[derive(Default)]
pub(crate) struct Tunnel {
    hops: Vec<Handle<ClientHandler>>,
    /// The hops, outermost first, for the info panel.
    pub(crate) info: Vec<JumpHostInfo>,
}

impl Tunnel {
    /// Connects and signs in to each hop in turn; a missing or rejected secret is asked for.
    pub(crate) async fn open(
        &mut self,
        emit: &Arc<Emitter>,
        db: &Arc<Db>,
        replies: &Replies,
        cards: &CardAuth,
        hops: Vec<JumpHop>,
    ) -> Result<(), SessionError> {
        for hop in hops {
            let name = hop.connection.name.clone();
            emit.status(&SessionStatus::Connecting);
            let (handle, info) = open_hop(emit, db, replies, cards, hop, self.via()).await?;
            tracing::debug!(jump_host = %name, "jump host ready");
            self.hops.push(handle);
            self.info.push(info);
        }
        Ok(())
    }

    /// The innermost hop, which makes the next connection; `None` with no hops.
    pub(crate) fn via(&self) -> Option<client::Via<'_>> {
        self.hops
            .last()
            .zip(self.info.last())
            .map(|(h, i)| client::Via {
                handle: h,
                name: &i.name,
            })
    }

    /// Disconnects the hops, innermost first.
    /// Whether a hop's connection has gone away (a VNC session over the tunnel then sees
    /// only an end of stream, which alone would look like the server closing it).
    pub(crate) fn is_lost(&self) -> bool {
        self.hops.iter().any(Handle::is_closed)
    }

    pub(crate) async fn close(self) {
        for hop in self.hops.into_iter().rev() {
            let _ = hop.disconnect(Disconnect::ByApplication, "", "en").await;
        }
    }
}

/// The X11 forwarding target: `DISPLAY` when set, else the bundled X server (Windows
/// installers), else `localhost:0` on Windows.
async fn local_x11(xserver: &Arc<BundledXServer>) -> Option<Result<X11Forward, String>> {
    if std::env::var("DISPLAY").is_ok_and(|d| !d.trim().is_empty()) || !xserver.available() {
        return x11::local_display().map(|d| X11Forward::new(&d));
    }
    let xs = xserver.clone();
    let started = tauri::async_runtime::spawn_blocking(move || xs.ensure_running())
        .await
        .unwrap_or_else(|e| Err(format!("X server start failed: {e}")));
    Some(started.and_then(|r| X11Forward::with_cookie(&r.display_name, r.cookie)))
}

#[allow(clippy::too_many_arguments)]
async fn run_ssh(
    events: Arc<dyn EventSink>,
    db: Arc<Db>,
    params: OpenParams,
    cards: CardAuth,
    xserver: Arc<BundledXServer>,
    mut rx: mpsc::UnboundedReceiver<SessionCmd>,
    replies: Replies,
    handle_slot: HandleSlot,
) {
    let OpenParams {
        id,
        connection: conn,
        secret,
        cols,
        rows,
        jump_hosts,
    } = params;
    let emit = Arc::new(Emitter { events, id });
    emit.status(&SessionStatus::Connecting);
    tracing::info!(
        session = %id,
        connection = %conn.id,
        host = %conn.host,
        port = conn.port,
        jump_hosts = jump_hosts.len(),
        "ssh connecting"
    );

    let ask_emit = emit.clone();
    let host_key_reply = replies.host_key.clone();
    let ask =
        Box::new(move |req: client::HostKeyRequest| ask_emit.ask_host_key(&host_key_reply, &req));
    let gate = Arc::new(HostKeyGate::new(
        db.clone(),
        conn.host.clone(),
        conn.port,
        conn.crypto_profile,
        ask,
    ));

    // X11 forwarding, when the connection asks for it and there is a local display.
    let (x11, mut x11_note) = if conn.x11_forwarding {
        match local_x11(&xserver).await {
            Some(Ok(f)) => (Some(Arc::new(f)), None),
            Some(Err(e)) => (None, Some(format!("X11 forwarding is off: {e}."))),
            None => (
                None,
                Some(
                    "X11 forwarding is off: DISPLAY is not set. Start an X server (XQuartz on macOS) and reconnect."
                        .to_owned(),
                ),
            ),
        }
    } else {
        (None, None)
    };

    // Remote forwards' connections come back through the handler; routes are added as
    // the server grants each forward.
    let routes = Arc::new(RemoteRoutes::default());

    // The user may close the tab while we connect; watch for that.
    // Jump hosts stay connected for as long as the session: each carries the next.
    let mut tunnel = Tunnel::default();
    let connect = async {
        tunnel
            .open(&emit, &db, &replies, &cards, jump_hosts)
            .await?;
        emit.status(&SessionStatus::Connecting);
        let via = tunnel.via();
        let mut connected = client::connect(&conn, gate, x11.clone(), routes.clone(), via).await?;
        emit.status(&SessionStatus::Authenticating);
        client::authenticate(&mut connected.handle, &conn, secret, &cards).await?;
        let mut channel =
            connected.handle.channel_open_session().await.map_err(|e| {
                SessionError::new("protocol", format!("could not open a channel: {e}"))
            })?;
        channel
            .request_pty(false, "xterm-256color", cols, rows, 0, 0, &[])
            .await
            .map_err(|e| {
                SessionError::new("protocol", format!("could not request a terminal: {e}"))
            })?;
        let x11_note = match &x11 {
            Some(f) => Some(request_x11(&mut channel, f).await?),
            None => None,
        };
        channel
            .request_shell(false)
            .await
            .map_err(|e| SessionError::new("protocol", format!("could not start a shell: {e}")))?;
        Ok::<_, SessionError>((connected, channel, x11_note))
    };
    let (connected, mut channel) = tokio::select! {
        r = connect => match r {
            Ok((connected, channel, note)) => {
                x11_note = note.or(x11_note);
                (connected, channel)
            }
            Err(e) => { emit.fail(e); return; }
        },
        () = closed_early(&mut rx) => {
            tracing::info!(session = %id, "ssh connect cancelled");
            emit.status(&SessionStatus::Closed { exit_status: None });
            return;
        }
    };

    if let Some(a) = &connected.algorithms {
        tracing::info!(
            session = %id,
            kex = %a.kex,
            host_key = %a.host_key,
            cipher = %a.cipher_client_to_server,
            mac = %a.mac_client_to_server,
            strict_kex = a.strict_kex,
            profile = a.profile.as_str(),
            "ssh connected"
        );
        if !a.legacy.is_empty() {
            tracing::warn!(session = %id, legacy = ?a.legacy, "legacy algorithms negotiated");
        }
    }
    let client::Connected { handle, algorithms } = connected;
    let handle = Arc::new(handle);
    if let Ok(mut slot) = handle_slot.lock() {
        *slot = Some(handle.clone());
    }
    let (running_forwards, forwards) = forward::start(&handle, &routes, &conn.port_forwards).await;
    emit.status(&SessionStatus::Connected {
        algorithms,
        rdp: None,
        vnc: None,
        jump_hosts: tunnel.info.clone(),
        forwards: forwards.clone(),
    });

    if let Some(note) = x11_note {
        emit.data(format!("\x1b[90m[{note}]\x1b[0m\r\n"));
    }
    for f in &forwards {
        emit.data(format!("\x1b[90m[{}]\x1b[0m\r\n", f.describe()));
    }

    let mut decoder = Utf8Decoder::default();
    let mut exit_status = None;
    // Set when the connection went away under the shell: the channel vanished without the
    // server closing it or reporting an exit, or a write failed. Not set when the user
    // closed the session, the shell exited, or the server closed the channel.
    let mut lost = false;
    let mut shell_ended = false;
    loop {
        tokio::select! {
            msg = channel.wait() => match msg {
                Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                    emit.data(decoder.decode(&data));
                }
                Some(ChannelMsg::ExitStatus { exit_status: s }) => exit_status = Some(s),
                Some(ChannelMsg::ExitSignal { .. }) => shell_ended = true,
                Some(ChannelMsg::Close) => break,
                None => {
                    lost = exit_status.is_none() && !shell_ended;
                    break;
                }
                Some(_) => {}
            },
            cmd = rx.recv() => match cmd {
                Some(SessionCmd::Input(bytes)) => {
                    if let Err(e) = channel.data_bytes(bytes).await {
                        tracing::warn!(session = %id, error = %e, "ssh write failed");
                        lost = true;
                        break;
                    }
                }
                Some(SessionCmd::Resize { cols, rows }) => {
                    let _ = channel.window_change(cols, rows, 0, 0).await;
                }
                // Refused by send_break.
                Some(SessionCmd::Break) => {}
                Some(SessionCmd::Close) | None => {
                    let _ = channel.close().await;
                    break;
                }
            },
        }
    }
    if let Ok(mut slot) = handle_slot.lock() {
        slot.take();
    }
    // Stops the listeners and the connections going through them.
    drop(running_forwards);
    let _ = handle.disconnect(Disconnect::ByApplication, "", "en").await;
    tunnel.close().await;
    if lost {
        tracing::warn!(session = %id, "ssh connection lost");
        emit.fail(SessionError::connection_lost("the connection was lost"));
        return;
    }
    tracing::info!(session = %id, ?exit_status, "ssh disconnected");
    emit.status(&SessionStatus::Closed { exit_status });
}

/// Asks the server to forward X11 on the shell channel and waits for its answer.
/// Returns the line shown in the terminal; a refusal is not fatal.
async fn request_x11(
    channel: &mut russh::Channel<russh::client::Msg>,
    x11: &X11Forward,
) -> Result<String, SessionError> {
    channel
        .request_x11(
            true,
            false,
            x11::AUTH_PROTOCOL,
            x11.fake_cookie_hex(),
            x11.screen(),
        )
        .await
        .map_err(|e| SessionError::new("protocol", format!("could not request X11: {e}")))?;
    let answer = tokio::time::timeout(std::time::Duration::from_secs(15), async {
        loop {
            match channel.wait().await {
                Some(ChannelMsg::Success) => return Some(true),
                Some(ChannelMsg::Failure) => return Some(false),
                Some(_) => {}
                None => return None,
            }
        }
    })
    .await;
    match answer {
        Ok(Some(true)) => {
            tracing::info!(display = %x11.display_name, "x11 forwarding on");
            Ok(format!("X11 forwarding to {}", x11.display_name))
        }
        Ok(Some(false)) | Err(_) => {
            tracing::warn!("x11 forwarding refused by the server");
            Ok("The server refused X11 forwarding (X11Forwarding is off in sshd_config, or xauth is not installed).".to_owned())
        }
        Ok(None) => Err(SessionError::new(
            "protocol",
            "the channel closed while requesting X11 forwarding",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_serializes_with_state_tag() {
        let v = serde_json::to_value(SessionStatus::Closed {
            exit_status: Some(0),
        })
        .unwrap();
        assert_eq!(v["state"], "closed");
        assert_eq!(v["exitStatus"], 0);
        let v = serde_json::to_value(SessionStatus::Error {
            error: SessionError::new("auth_failed", "no"),
        })
        .unwrap();
        assert_eq!(v["state"], "error");
        assert_eq!(v["error"]["kind"], "auth_failed");
        assert_eq!(
            serde_json::to_value(SessionStatus::HostKey).unwrap()["state"],
            "hostKey"
        );
    }

    #[test]
    fn unknown_sessions_are_reported() {
        let m = SessionManager::default();
        let id = Uuid::new_v4();
        assert!(matches!(m.input(id, vec![1]), Err(AppError::NotFound(_))));
        assert!(m.close(id).is_ok());
        assert!(m.answer_host_key(id, true).is_err());
    }

    #[test]
    fn jump_host_prompts_match_the_auth_method() {
        let e = |kind| SessionError::new(kind, "x");
        assert_eq!(
            secret_kind(&e("secret_required"), AuthMethod::Password),
            Some("password")
        );
        assert_eq!(
            secret_kind(&e("auth_failed"), AuthMethod::Password),
            Some("password")
        );
        assert_eq!(
            secret_kind(&e("passphrase_required"), AuthMethod::Key),
            Some("passphrase")
        );
        assert_eq!(
            secret_kind(&e("pin_incorrect"), AuthMethod::SmartCard),
            Some("pin")
        );
        // Asking again cannot fix a rejected agent key or a locked card.
        assert_eq!(secret_kind(&e("auth_failed"), AuthMethod::Agent), None);
        assert_eq!(secret_kind(&e("pin_locked"), AuthMethod::SmartCard), None);
    }

    #[test]
    fn jump_host_errors_never_ask_for_the_target_password() {
        let e = jump_error(
            "bastion",
            SessionError::new("secret_required", "enter the password"),
        );
        assert_eq!(e.kind, "jump_host");
        assert_eq!(e.message, "jump host 'bastion': enter the password");
        assert_eq!(
            jump_error("b", SessionError::new("network", "down")).kind,
            "network"
        );
    }

    #[test]
    fn sizes_are_clamped() {
        assert_eq!(clamp_size(0, 5000), (1, 1000));
    }
}
