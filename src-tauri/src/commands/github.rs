//! About, "Report issue" and update-check commands. See github.rs for what is sent.

use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use super::AppState;
use crate::db::settings;
use crate::error::{AppError, AppResult};
use crate::github::{self, IssueReport, ProjectPage, UpdateCheck};

#[tauri::command]
pub async fn check_for_updates() -> AppResult<UpdateCheck> {
    let result = github::check_for_updates().await;
    match &result {
        Ok(UpdateCheck::Available { version, .. }) => tracing::info!(%version, "update available"),
        Ok(UpdateCheck::UpToDate) => tracing::info!("no newer release"),
        Err(e) => tracing::warn!(error = %e, "update check failed"),
    }
    result
}

/// Whether to check for updates when the app starts. Off unless the user turned it on.
#[tauri::command]
pub fn startup_update_check(state: State<'_, AppState>) -> AppResult<bool> {
    Ok(settings::get(&state.db, settings::STARTUP_UPDATE_CHECK)?.as_deref() == Some("1"))
}

#[tauri::command]
pub fn set_startup_update_check(state: State<'_, AppState>, enabled: bool) -> AppResult<()> {
    settings::set(
        &state.db,
        settings::STARTUP_UPDATE_CHECK,
        enabled.then_some("1"),
    )
}

/// The text a new issue starts with, for the user to see before the browser opens.
#[tauri::command]
pub fn issue_report() -> AppResult<IssueReport> {
    Ok(github::issue_report())
}

/// Opens one of the project's own pages (website or GitHub) in the system browser.
#[tauri::command]
pub fn open_project_page(app: AppHandle, page: ProjectPage) -> AppResult<()> {
    app.opener()
        .open_url(page.url()?, None::<&str>)
        .map_err(|e| AppError::Internal(format!("could not open the browser: {e}")))
}
