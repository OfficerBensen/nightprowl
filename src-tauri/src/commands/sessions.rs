//! Session commands (SSH, Telnet, serial, WSL and local shell terminals, RDP and VNC desktops). Output and status flow back
//! as events (see session/); desktop frames come back over the channel passed to
//! `open_rdp_session` / `open_vnc_session`.

use std::sync::Arc;

use serde::Serialize;
use std::collections::HashSet;
use std::sync::Mutex;
use tauri::ipc::{Channel, InvokeResponseBody};

use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::AppState;
use super::desktop_window::{self, Area, DesktopWindows};
use crate::db::models::{Connection, LocalShell, Protocol, normalize_username};
use crate::db::repo;
use crate::db::window_geometry::WindowGeometry;
use crate::error::{AppError, AppResult};
use crate::rdp::input::{InputEvent, MAX_EVENTS};
use crate::rdp::{RdpInfo, RdpParams, clamp_desktop_size};
use crate::secrets::connection_account;
use crate::session::{AttachReply, EventSink, JumpHop, OpenParams};
use crate::vnc::input::{InputEvent as VncInputEvent, MAX_EVENTS as VNC_MAX_EVENTS};
use crate::vnc::{self, VncParams};

/// Largest single input write accepted from the frontend (a big paste).
const MAX_INPUT_BYTES: usize = 1 << 20;

fn parse_id(id: &str) -> AppResult<Uuid> {
    Uuid::parse_str(id).map_err(|_| AppError::InvalidInput("invalid session id".into()))
}

/// Starts an SSH terminal session for a saved connection. `session_id` is a UUID chosen
/// by the frontend, which subscribes to the session's events before calling this.
/// `secret` is a password or passphrase typed at a prompt; without one the stored
/// secret (if any) is used.
#[tauri::command]
pub async fn open_ssh_session(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    connection_id: String,
    cols: u32,
    rows: u32,
    secret: Option<Zeroizing<String>>,
) -> AppResult<()> {
    let id = parse_id(&session_id)?;
    let (connection, secret_ref) = {
        let conn = state.db.lock()?;
        repo::get_connection_with_ref(&conn, &connection_id)?
    };
    if !matches!(connection.protocol, Protocol::Ssh | Protocol::Sftp) {
        return Err(AppError::InvalidInput(format!(
            "{} connections cannot open a terminal",
            connection.protocol.as_str()
        )));
    }
    let secret = resolve_secret(&state, &connection, secret_ref.is_some(), secret)?;
    let jump_hosts = jump_hops(&state, &connection)?;
    let events: Arc<dyn EventSink> = Arc::new(app);
    state.sessions.open_ssh(
        events,
        state.db.clone(),
        OpenParams {
            id,
            connection,
            secret,
            cols,
            rows,
            jump_hosts,
        },
    )
}

/// Starts a Telnet, serial, WSL or local shell terminal session for a saved connection; like
/// `open_ssh_session`, but the device or shell does its own sign-in in the terminal.
#[tauri::command]
pub async fn open_terminal_session(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    connection_id: String,
    cols: u32,
    rows: u32,
) -> AppResult<()> {
    let id = parse_id(&session_id)?;
    let connection = repo::get_connection(&*state.db.lock()?, &connection_id)?;
    let jump_hosts = jump_hops(&state, &connection)?;
    state.sessions.open_terminal(
        Arc::new(app),
        state.db.clone(),
        OpenParams {
            id,
            connection,
            secret: None,
            cols,
            rows,
            jump_hosts,
        },
    )
}

/// Sends a break on a Telnet or serial session.
#[tauri::command]
pub fn session_break(state: State<'_, AppState>, session_id: String) -> AppResult<()> {
    state.sessions.send_break(parse_id(&session_id)?)
}

/// This computer's serial ports, to suggest in the connection editor.
#[tauri::command]
pub async fn list_serial_ports() -> AppResult<Vec<String>> {
    tauri::async_runtime::spawn_blocking(crate::serial::list_ports)
        .await
        .map_err(|e| AppError::Internal(format!("could not list serial ports: {e}")))
}

/// The installed WSL distributions, to suggest in the connection editor (none elsewhere
/// than on Windows).
#[tauri::command]
pub async fn list_wsl_distributions() -> AppResult<Vec<String>> {
    Ok(crate::wsl::list_distributions().await)
}

/// The local shells this computer has, for the connection editor.
#[tauri::command]
pub async fn list_local_shells() -> AppResult<Vec<LocalShell>> {
    Ok(crate::local_shell::available())
}

/// The jump hosts (or a VNC or Telnet connection's SSH tunnel) in front of `connection`, outermost
/// first. Each signs in with its own stored secret; a missing one is asked for during the
/// connection (`answer_secret`).
fn jump_hops(state: &AppState, connection: &Connection) -> AppResult<Vec<JumpHop>> {
    let chain = repo::jump_chain(&*state.db.lock()?, connection)?;
    chain
        .into_iter()
        .map(|(hop, hop_ref)| {
            let secret = resolve_secret(state, &hop, hop_ref.is_some(), None)?;
            Ok(JumpHop {
                connection: hop,
                secret,
            })
        })
        .collect()
}

/// Starts an RDP session for a saved connection. Like `open_ssh_session`; `frames`
/// receives the binary frame messages described in rdp/frames.rs. `width` and `height`
/// are the desired desktop size in pixels. `username` is the one typed at the sign-in
/// prompt; it replaces the saved one for this session only.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn open_rdp_session(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    connection_id: String,
    width: u32,
    height: u32,
    username: Option<String>,
    secret: Option<Zeroizing<String>>,
    frames: Channel<InvokeResponseBody>,
) -> AppResult<()> {
    let id = parse_id(&session_id)?;
    let (mut connection, secret_ref) = {
        let conn = state.db.lock()?;
        repo::get_connection_with_ref(&conn, &connection_id)?
    };
    if connection.protocol != Protocol::Rdp {
        return Err(AppError::InvalidInput(format!(
            "{} connections cannot open a remote desktop",
            connection.protocol.as_str()
        )));
    }
    let other_user = apply_typed_username(&mut connection, username.as_deref())?;
    // The stored password belongs to the saved username; never send it for another one.
    let has_ref = secret_ref.is_some() && !other_user;
    let secret = resolve_secret(&state, &connection, has_ref, secret)?;
    let (width, height) = clamp_desktop_size(width, height);
    let events: Arc<dyn EventSink> = Arc::new(app);
    state.sessions.open_rdp(
        events,
        state.db.clone(),
        RdpParams {
            id,
            connection,
            secret,
            width,
            height,
            frames: Box::new(move |msg| frames.send(InvokeResponseBody::Raw(msg)).is_ok()),
        },
    )
}

/// Uses the username typed at the sign-in prompt, if any, instead of the saved one.
/// Returns whether it is a different user.
fn apply_typed_username(connection: &mut Connection, typed: Option<&str>) -> AppResult<bool> {
    let Some(typed) = typed else {
        return Ok(false);
    };
    let typed = normalize_username(typed)?;
    let other = typed != connection.username;
    connection.username = typed;
    Ok(other)
}

/// Starts a VNC session for a saved connection; like `open_rdp_session`. `width` and
/// `height` are the tab's size: the desktop follows it if the server supports resizing.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn open_vnc_session(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    connection_id: String,
    width: u32,
    height: u32,
    secret: Option<Zeroizing<String>>,
    frames: Channel<InvokeResponseBody>,
) -> AppResult<()> {
    let id = parse_id(&session_id)?;
    let (connection, secret_ref) = {
        let conn = state.db.lock()?;
        repo::get_connection_with_ref(&conn, &connection_id)?
    };
    if connection.protocol != Protocol::Vnc {
        return Err(AppError::InvalidInput(format!(
            "{} connections cannot open a VNC desktop",
            connection.protocol.as_str()
        )));
    }
    let secret = resolve_secret(&state, &connection, secret_ref.is_some(), secret)?;
    let jump_hosts = jump_hops(&state, &connection)?;
    let (width, height) = vnc::clamp_desktop_size(width, height);
    let events: Arc<dyn EventSink> = Arc::new(app);
    state.sessions.open_vnc(
        events,
        state.db.clone(),
        VncParams {
            id,
            connection,
            secret,
            width,
            height,
            frames: Box::new(move |msg| frames.send(InvokeResponseBody::Raw(msg)).is_ok()),
            jump_hosts,
        },
    )
}

/// Label prefix of pop-out desktop windows; the rest of the label is the session id.
pub const DESKTOP_WINDOW_PREFIX: &str = "desktop-";

/// Pop-out windows whose session moved back to a tab: closing them must not end it.
#[derive(Default)]
pub struct ReleasedWindows(Mutex<HashSet<String>>);

impl ReleasedWindows {
    fn release(&self, label: &str) {
        if let Ok(mut set) = self.0.lock() {
            set.insert(label.to_owned());
        }
    }

    /// True (once) if the window's session was handed back, so it must stay open.
    pub fn take(&self, label: &str) -> bool {
        self.0.lock().is_ok_and(|mut set| set.remove(label))
    }
}

/// Event the main window gets when a pop-out asks to go back into a tab.
const RETURN_EVENT: &str = "desktop:return";

/// From a pop-out window: asks the main window to take its session back into a tab. The
/// main window then calls `attach_desktop`, which closes this window once the session's
/// frames go to the tab.
#[tauri::command]
pub fn return_desktop_to_tab(
    app: AppHandle,
    window: WebviewWindow,
    session_id: String,
    connection_id: String,
) -> AppResult<()> {
    let id = parse_id(&session_id)?;
    let connection = Uuid::parse_str(&connection_id)
        .map_err(|_| AppError::InvalidInput("invalid connection id".into()))?;
    if window.label() != format!("{DESKTOP_WINDOW_PREFIX}{id}") {
        return Err(AppError::InvalidInput(
            "the session belongs to another window".into(),
        ));
    }
    let main = app
        .get_webview_window(MAIN_WINDOW)
        .ok_or_else(|| AppError::NotFound("the main window is closed".into()))?;
    app.emit_to(
        MAIN_WINDOW,
        RETURN_EVENT,
        serde_json::json!({ "sessionId": id, "connectionId": connection }),
    )
    .map_err(|e| AppError::Internal(format!("could not reach the main window: {e}")))?;
    let _ = main.unminimize();
    let _ = main.set_focus();
    Ok(())
}

const MAIN_WINDOW: &str = "main";

/// Moves a connected RDP or VNC session out of its tab into its own resizable window, labelled
/// `desktop-<session id>`. The window loads the app with `?desktop=<session id>&connection=
/// <connection id>` and takes the session over with `attach_desktop`; closing it ends the
/// session (lib.rs). It opens where this connection's last pop-out was, if that is still on
/// a screen; otherwise `width` and `height` are its starting inner size.
#[tauri::command]
pub async fn open_desktop_window(
    app: AppHandle,
    state: State<'_, AppState>,
    windows: State<'_, DesktopWindows>,
    session_id: String,
    connection_id: String,
    width: f64,
    height: f64,
) -> AppResult<()> {
    let id = parse_id(&session_id)?;
    let connection = {
        let conn = state.db.lock()?;
        repo::get_connection_with_ref(&conn, &connection_id)?.0
    };
    if !matches!(connection.protocol, Protocol::Rdp | Protocol::Vnc) {
        return Err(AppError::InvalidInput(
            "only RDP and VNC desktops can be popped out".into(),
        ));
    }
    let connection_uuid = Uuid::parse_str(&connection.id)
        .map_err(|_| AppError::InvalidInput("invalid connection id".into()))?;
    let size = |v: f64, default: f64| {
        if v.is_finite() {
            v.clamp(MIN_WINDOW.0, 8192.0)
        } else {
            default
        }
    };
    let saved = crate::db::window_geometry::get(&state.db, &connection.id)?;
    let areas: Vec<Area> = app
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let r = m.work_area();
            Area {
                x: r.position.x,
                y: r.position.y,
                width: r.size.width,
                height: r.size.height,
            }
        })
        .collect();
    let restore = saved.and_then(|g| desktop_window::place(&g, &areas).map(|p| (p, g.maximized)));

    let label = format!("{DESKTOP_WINDOW_PREFIX}{id}");
    let url = format!("index.html?desktop={id}&connection={connection_uuid}");
    let window = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(url.into()))
        .title(format!("{} — Nightprowl", connection.name))
        .inner_size(size(width, 1024.0), size(height, 768.0).max(MIN_WINDOW.1))
        .min_inner_size(MIN_WINDOW.0, MIN_WINDOW.1)
        .resizable(true)
        // Shown once it is in its saved place, so it does not jump there.
        .visible(restore.is_none())
        .build()
        .map_err(|e| AppError::Internal(format!("could not open the window: {e}")))?;
    windows.insert(
        &label,
        &connection.id,
        restore.map(|((p, s), maximized)| WindowGeometry {
            x: p.x,
            y: p.y,
            width: s.width,
            height: s.height,
            maximized,
        }),
    );
    if let Some(((position, size), maximized)) = restore {
        // Physical pixels: the place is kept on the same screen, at that screen's scale.
        let _ = window.set_size(size);
        let _ = window.set_position(position);
        if maximized {
            let _ = window.maximize();
        }
        if let Err(e) = window.show() {
            tracing::warn!(error = %e, "could not show the pop-out window");
        }
        let _ = window.set_focus();
    }
    tracing::info!(session = %id, restored = restore.is_some(), "desktop moved to its own window");
    Ok(())
}

/// Smallest pop-out window (inner size).
const MIN_WINDOW: (f64, f64) = (480.0, 320.0);

/// Security info of a desktop session that a pop-out window took over; one of the two is set.
#[derive(Debug, Serialize)]
pub struct DesktopInfo {
    pub rdp: Option<RdpInfo>,
    pub vnc: Option<vnc::VncInfo>,
}

/// Sends an RDP or VNC session's frames to the calling window's `frames` channel from
/// now on, starting with the desktop size and the whole desktop. Returns the session's
/// security info, for the window's badges and info panel.
#[tauri::command]
pub async fn attach_desktop(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    released: State<'_, ReleasedWindows>,
    session_id: String,
    frames: Channel<InvokeResponseBody>,
) -> AppResult<DesktopInfo> {
    let id = parse_id(&session_id)?;
    let info = attach(&state, id, frames).await?;
    // Back in a tab: the pop-out window that had the session closes, leaving it running.
    let popout = format!("{DESKTOP_WINDOW_PREFIX}{id}");
    if window.label() != popout
        && let Some(w) = app.get_webview_window(&popout)
    {
        released.release(&popout);
        if let Err(e) = w.close() {
            tracing::warn!(error = %e, "could not close the pop-out window");
        }
        tracing::info!(session = %id, "desktop moved back to a tab");
    }
    Ok(info)
}

async fn attach(
    state: &AppState,
    id: Uuid,
    frames: Channel<InvokeResponseBody>,
) -> AppResult<DesktopInfo> {
    let reply = state.sessions.attach_desktop(
        id,
        Box::new(move |msg| frames.send(InvokeResponseBody::Raw(msg)).is_ok()),
    )?;
    let not_connected = |_| AppError::NotFound("the session is not connected".into());
    Ok(match reply {
        AttachReply::Rdp(rx) => DesktopInfo {
            rdp: Some(rx.await.map_err(not_connected)?),
            vnc: None,
        },
        AttachReply::Vnc(rx) => DesktopInfo {
            rdp: None,
            vnc: Some(rx.await.map_err(not_connected)?),
        },
    })
}

/// A password typed at a prompt wins; otherwise the stored one, if any.
fn resolve_secret(
    state: &AppState,
    connection: &Connection,
    has_ref: bool,
    typed: Option<Zeroizing<String>>,
) -> AppResult<Option<Zeroizing<String>>> {
    match typed.filter(|s| !s.is_empty()) {
        Some(s) => Ok(Some(s)),
        None if has_ref && connection.auth_method.stores_secret() => {
            state.secrets.get(&connection_account(&connection.id))
        }
        None => Ok(None),
    }
}

/// Keyboard and mouse input for a VNC session.
#[tauri::command]
pub fn vnc_input(
    state: State<'_, AppState>,
    session_id: String,
    events: Vec<VncInputEvent>,
) -> AppResult<()> {
    if events.len() > VNC_MAX_EVENTS {
        return Err(AppError::InvalidInput("too many input events".into()));
    }
    state.sessions.vnc_input(parse_id(&session_id)?, events)
}

/// Asks the server to resize the remote desktop (needs ExtendedDesktopSize support).
#[tauri::command]
pub fn vnc_resize(
    state: State<'_, AppState>,
    session_id: String,
    width: u32,
    height: u32,
) -> AppResult<()> {
    state
        .sessions
        .vnc_resize(parse_id(&session_id)?, width, height)
}

/// The RDP or VNC desktop got keyboard focus. If its connection shares the clipboard,
/// the local clipboard's text is offered to the server when it changed. The text itself
/// never passes through the frontend.
#[tauri::command]
pub fn desktop_clipboard_sync(state: State<'_, AppState>, session_id: String) -> AppResult<()> {
    state
        .sessions
        .desktop_clipboard_sync(parse_id(&session_id)?)
}

/// Keyboard and mouse input for an RDP session.
#[tauri::command]
pub fn rdp_input(
    state: State<'_, AppState>,
    session_id: String,
    events: Vec<InputEvent>,
) -> AppResult<()> {
    if events.len() > MAX_EVENTS {
        return Err(AppError::InvalidInput("too many input events".into()));
    }
    state.sessions.rdp_input(parse_id(&session_id)?, events)
}

/// Asks the server to resize the remote desktop (needs Display Control on the server).
#[tauri::command]
pub fn rdp_resize(
    state: State<'_, AppState>,
    session_id: String,
    width: u32,
    height: u32,
) -> AppResult<()> {
    state
        .sessions
        .rdp_resize(parse_id(&session_id)?, width, height)
}

#[tauri::command]
pub fn session_input(
    state: State<'_, AppState>,
    session_id: String,
    data: String,
) -> AppResult<()> {
    if data.len() > MAX_INPUT_BYTES {
        return Err(AppError::InvalidInput("input is too large".into()));
    }
    state
        .sessions
        .input(parse_id(&session_id)?, data.into_bytes())
}

#[tauri::command]
pub fn session_resize(
    state: State<'_, AppState>,
    session_id: String,
    cols: u32,
    rows: u32,
) -> AppResult<()> {
    state.sessions.resize(parse_id(&session_id)?, cols, rows)
}

#[tauri::command]
pub fn close_session(state: State<'_, AppState>, session_id: String) -> AppResult<()> {
    state.sessions.close(parse_id(&session_id)?)
}

#[tauri::command]
pub fn answer_host_key(
    state: State<'_, AppState>,
    session_id: String,
    accept: bool,
) -> AppResult<()> {
    state
        .sessions
        .answer_host_key(parse_id(&session_id)?, accept)
}

/// Answers a jump host's password, passphrase or PIN question (`session:{id}:secret`);
/// no secret cancels the connection. The secret is used for that sign-in only.
#[tauri::command]
pub fn answer_secret(
    state: State<'_, AppState>,
    session_id: String,
    secret: Option<Zeroizing<String>>,
) -> AppResult<()> {
    state.sessions.answer_secret(parse_id(&session_id)?, secret)
}

/// Opens an http(s) link from the terminal in the system browser.
#[tauri::command]
pub fn open_external_url(app: AppHandle, url: String) -> AppResult<()> {
    use tauri_plugin_opener::OpenerExt;
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) || url.len() > 4096 {
        return Err(AppError::InvalidInput(
            "only http and https links can be opened".into(),
        ));
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| AppError::Internal(format!("could not open the link: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::db::models::tests::ssh_input;

    #[test]
    fn typed_username_replaces_the_saved_one() {
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let id = Uuid::new_v4().to_string();
        let mut c = repo::insert_connection(&conn, &id, ssh_input(), None).unwrap();

        assert!(!apply_typed_username(&mut c, None).unwrap());
        assert!(!apply_typed_username(&mut c, Some(" deploy ")).unwrap());
        assert_eq!(c.username, "deploy");
        // Another user: the stored password must not be used.
        assert!(apply_typed_username(&mut c, Some("CORP\\alice")).unwrap());
        assert_eq!(c.username, "CORP\\alice");
        assert!(apply_typed_username(&mut c, Some("a\nb")).is_err());
    }
}
