//! JSON import/export. The backend opens the native file dialog itself, so the frontend
//! never picks or receives file-system paths and needs no dialog or fs permission.

use std::io::Read;
use std::path::PathBuf;

use tauri::{AppHandle, Runtime, State};
use tauri_plugin_dialog::DialogExt;

use super::AppState;
use crate::db::transfer::{self, ImportSummary, MAX_IMPORT_BYTES};
use crate::error::{AppError, AppResult};

const FILTER: (&str, &[&str]) = ("Nightprowl connections", &["json"]);

async fn pick<R: Runtime>(app: AppHandle<R>, save: bool) -> AppResult<Option<PathBuf>> {
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let dialog = app.dialog().file().add_filter(FILTER.0, FILTER.1);
        if save {
            dialog
                .set_file_name("nightprowl-connections.json")
                .blocking_save_file()
        } else {
            dialog.blocking_pick_file()
        }
    })
    .await
    .map_err(|e| AppError::Internal(format!("file dialog failed: {e}")))?;
    picked
        .map(|p| {
            p.into_path()
                .map_err(|e| AppError::Internal(format!("unsupported file location: {e}")))
        })
        .transpose()
}

/// Exports all folders and connections (no secrets). Returns the file name written, or
/// `None` if the user cancelled.
#[tauri::command]
pub async fn export_connections<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
) -> AppResult<Option<String>> {
    let Some(path) = pick(app, true).await? else {
        return Ok(None);
    };
    let json = {
        let conn = state.db.lock()?;
        let file = transfer::export(&conn)?;
        serde_json::to_string_pretty(&file)
            .map_err(|e| AppError::Internal(format!("could not encode export: {e}")))?
    };
    std::fs::write(&path, json)
        .map_err(|e| AppError::Internal(format!("could not write export file: {e}")))?;
    tracing::info!("connections exported");
    Ok(Some(display_name(&path)))
}

/// Imports a file picked by the user. Returns `None` if the user cancelled.
#[tauri::command]
pub async fn import_connections<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
) -> AppResult<Option<ImportSummary>> {
    let Some(path) = pick(app, false).await? else {
        return Ok(None);
    };
    let json = read_limited(&path)?;
    let file = transfer::parse(&json)?;
    let mut conn = state.db.lock()?;
    let tx = conn.transaction()?;
    let summary = transfer::import(&tx, file)?;
    tx.commit()?;
    tracing::info!(
        folders = summary.folders,
        connections = summary.connections,
        "connections imported"
    );
    Ok(Some(summary))
}

fn read_limited(path: &PathBuf) -> AppResult<String> {
    let io_err = |e: std::io::Error| AppError::InvalidInput(format!("could not read file: {e}"));
    let file = std::fs::File::open(path).map_err(io_err)?;
    let mut json = String::new();
    file.take(MAX_IMPORT_BYTES + 1)
        .read_to_string(&mut json)
        .map_err(io_err)?;
    if json.len() as u64 > MAX_IMPORT_BYTES {
        return Err(AppError::InvalidInput("import file is too large".into()));
    }
    Ok(json)
}

fn display_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}
