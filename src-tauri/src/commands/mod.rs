//! Tauri command handlers. Every command returns `AppResult<T>`.

pub mod connections;
pub mod transfer;

use serde::Serialize;

use crate::db::Db;
use crate::error::AppResult;
use crate::secrets::SharedSecretStore;

/// State managed by Tauri and shared by all commands.
pub struct AppState {
    pub db: Db,
    pub secrets: SharedSecretStore,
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
