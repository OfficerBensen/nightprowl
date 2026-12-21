//! Tauri command handlers. Every command returns `AppResult<T>`.

pub mod connections;
pub mod desktop_window;
pub mod github;
pub mod known_hosts;
pub mod sessions;
pub mod sftp;
pub mod smartcard;
pub mod snippets;
pub mod transfer;

use std::sync::Arc;

use serde::Serialize;

use crate::db::Db;
use crate::error::AppResult;
use crate::secrets::SharedSecretStore;
use crate::session::SessionManager;
use crate::sftp::transfer::TransferManager;

/// State managed by Tauri and shared by all commands.
pub struct AppState {
    pub db: Arc<Db>,
    pub secrets: SharedSecretStore,
    pub sessions: Arc<SessionManager>,
    pub transfers: Arc<TransferManager>,
}

#[derive(Debug, Serialize)]
pub struct AppInfo {
    name: &'static str,
    version: &'static str,
}

/// Smoke-test command used by the frontend to confirm the IPC bridge works.
#[tauri::command]
pub fn app_info() -> AppResult<AppInfo> {
    Ok(AppInfo {
        name: "Nightprowl",
        version: env!("CARGO_PKG_VERSION"),
    })
}
