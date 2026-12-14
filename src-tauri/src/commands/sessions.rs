//! Terminal session commands. Output and status flow back as events (see session/).

use std::sync::Arc;

use tauri::{AppHandle, State};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::AppState;
use crate::db::models::Protocol;
use crate::db::repo;
use crate::error::{AppError, AppResult};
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
