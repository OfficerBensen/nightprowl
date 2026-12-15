//! Known hosts manager: list the trusted SSH host keys and RDP/VNC certificates, and stop
//! trusting one. Trusting happens only through the prompt during a connect.

use tauri::State;

use super::AppState;
use crate::db::known_hosts::{self, KnownHost};
use crate::db::models::MAX_HOST_LEN;
use crate::db::tls_certs;
use crate::error::{AppError, AppResult};

#[tauri::command]
pub fn list_known_hosts(state: State<'_, AppState>) -> AppResult<Vec<KnownHost>> {
    let mut all = known_hosts::list(&state.db)?;
    all.extend(tls_certs::list(&state.db)?);
    all.sort_by(|a, b| (&a.host, a.port, a.added_at).cmp(&(&b.host, b.port, b.added_at)));
    Ok(all)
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
    // A TLS certificate fingerprint is hex; an SSH one is "SHA256:…". Try both stores.
    if !tls_certs::remove(&state.db, &host, port, &fingerprint)? {
        known_hosts::remove(&state.db, &host, port, &fingerprint)?;
    }
    tracing::info!(%host, port, %fingerprint, "host key removed from known hosts");
    Ok(())
}
