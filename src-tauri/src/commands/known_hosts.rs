//! Known hosts manager: list the trusted SSH host keys and stop trusting one.
//! Trusting a key happens only through the host-key prompt during a connect.

use tauri::State;

use super::AppState;
use crate::db::known_hosts::{self, KnownHost};
use crate::db::models::MAX_HOST_LEN;
use crate::error::{AppError, AppResult};

#[tauri::command]
pub fn list_known_hosts(state: State<'_, AppState>) -> AppResult<Vec<KnownHost>> {
    known_hosts::list(&state.db)
}

#[tauri::command]
pub fn remove_known_host(
    state: State<'_, AppState>,
    host: String,
    port: u16,
    fingerprint: String,
) -> AppResult<()> {
    if host.len() > MAX_HOST_LEN || fingerprint.len() > 128 || port == 0 {
        return Err(AppError::InvalidInput("invalid known host".into()));
    }
    known_hosts::remove(&state.db, &host, port, &fingerprint)?;
    tracing::info!(%host, port, %fingerprint, "host key removed from known hosts");
    Ok(())
}
