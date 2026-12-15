//! Session commands (SSH terminals and RDP desktops). Output and status flow back as
//! events (see session/); RDP frames come back over the channel passed to
//! `open_rdp_session`.

use std::sync::Arc;

use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, State};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::AppState;
use crate::db::models::Protocol;
use crate::db::repo;
use crate::error::{AppError, AppResult};
use crate::rdp::input::{InputEvent, MAX_EVENTS};
use crate::rdp::{RdpParams, clamp_desktop_size};
use crate::secrets::connection_account;
use crate::session::{EventSink, OpenParams};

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
    let secret = match secret.filter(|s| !s.is_empty()) {
        Some(s) => Some(s),
        None if secret_ref.is_some() && connection.auth_method.stores_secret() => {
            state.secrets.get(&connection_account(&connection.id))?
        }
        None => None,
    };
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
        },
    )
}

/// Starts an RDP session for a saved connection. Like `open_ssh_session`; `frames`
/// receives the binary frame messages described in rdp/frames.rs. `width` and `height`
/// are the desired desktop size in pixels.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn open_rdp_session(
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
    if connection.protocol != Protocol::Rdp {
        return Err(AppError::InvalidInput(format!(
            "{} connections cannot open a remote desktop",
            connection.protocol.as_str()
        )));
    }
    let secret = match secret.filter(|s| !s.is_empty()) {
        Some(s) => Some(s),
        None if secret_ref.is_some() && connection.auth_method.stores_secret() => {
            state.secrets.get(&connection_account(&connection.id))?
        }
        None => None,
    };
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
