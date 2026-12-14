//! Tauri command handlers. Every command returns `AppResult<T>`.

use serde::Serialize;

use crate::error::AppResult;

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
