//! SFTP commands for a connected session. The frontend sends remote paths only; local
//! files and folders are picked in native dialogs opened here, so the frontend never
//! chooses or sees local paths (and needs no dialog or fs permission).

use std::path::PathBuf;
use std::sync::Arc;

use tauri::{AppHandle, Runtime, State};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

use super::AppState;
use crate::error::{AppError, AppResult};
use crate::session::EventSink;
use crate::sftp::transfer::{ConflictDecision, Request};
use crate::sftp::{self, RemoteEntry, paths};

/// Largest number of remote items one download may start from.
const MAX_SELECTION: usize = 10_000;

fn parse_id(id: &str, what: &str) -> AppResult<Uuid> {
    Uuid::parse_str(id).map_err(|_| AppError::InvalidInput(format!("invalid {what} id")))
}

/// What the native dialog should pick.
enum Pick {
    Files,
    Folder,
}

async fn pick<R: Runtime>(app: AppHandle<R>, what: Pick, title: &str) -> AppResult<Vec<PathBuf>> {
    let title = title.to_owned();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let dialog = app.dialog().file().set_title(title);
        match what {
            Pick::Files => dialog.blocking_pick_files().unwrap_or_default(),
            Pick::Folder => dialog.blocking_pick_folder().into_iter().collect(),
        }
    })
    .await
    .map_err(|e| AppError::Internal(format!("file dialog failed: {e}")))?;
    picked
        .into_iter()
        .map(|p| {
            p.into_path()
                .map_err(|e| AppError::Internal(format!("unsupported file location: {e}")))
        })
        .collect()
}

/// Absolute path of the login folder; also opens the session's SFTP channel.
#[tauri::command]
pub async fn sftp_home(state: State<'_, AppState>, session_id: String) -> AppResult<String> {
    let sftp = state
        .sessions
        .sftp(parse_id(&session_id, "session")?)
        .await?;
    sftp::home(&sftp).await
}

#[tauri::command]
pub async fn sftp_list(
    state: State<'_, AppState>,
    session_id: String,
    path: String,
) -> AppResult<Vec<RemoteEntry>> {
    let sftp = state
        .sessions
        .sftp(parse_id(&session_id, "session")?)
        .await?;
    sftp::list(&sftp, &path).await
}

/// Creates folder `name` inside `parent`; returns its path.
#[tauri::command]
pub async fn sftp_mkdir(
    state: State<'_, AppState>,
    session_id: String,
    parent: String,
    name: String,
) -> AppResult<String> {
    let sftp = state
        .sessions
        .sftp(parse_id(&session_id, "session")?)
        .await?;
    sftp::mkdir(&sftp, &parent, &name).await
}

/// Asks for local files (or one folder) and uploads them into `remote_dir`. Subscribe
/// to `transfer:{transfer_id}:*` first. Returns how many items were picked, or `None`
/// if the dialog was cancelled (no transfer starts).
#[tauri::command]
pub async fn sftp_upload<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    session_id: String,
    transfer_id: String,
    remote_dir: String,
    folder: bool,
) -> AppResult<Option<usize>>
where
    AppHandle<R>: EventSink,
{
    let session = parse_id(&session_id, "session")?;
    let transfer = parse_id(&transfer_id, "transfer")?;
    paths::check_remote_path(&remote_dir)?;
    let sftp = state.sessions.sftp(session).await?;
    let (what, title) = if folder {
        (Pick::Folder, "Upload folder")
    } else {
        (Pick::Files, "Upload files")
    };
    let sources = pick(app.clone(), what, title).await?;
    if sources.is_empty() {
        return Ok(None);
    }
    let count = sources.len();
    let events: Arc<dyn EventSink> = Arc::new(app);
    state.transfers.start(
        events,
        sftp,
        transfer,
        Request::Upload {
            sources,
            remote_dir,
        },
    )?;
    Ok(Some(count))
}

/// Asks for a local folder and downloads `remote_paths` (files or folders) into it.
/// Subscribe to `transfer:{transfer_id}:*` first. Returns the folder's name, or `None`
/// if the dialog was cancelled.
#[tauri::command]
pub async fn sftp_download<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    session_id: String,
    transfer_id: String,
    remote_paths: Vec<String>,
) -> AppResult<Option<String>>
where
    AppHandle<R>: EventSink,
{
    let session = parse_id(&session_id, "session")?;
    let transfer = parse_id(&transfer_id, "transfer")?;
    if remote_paths.is_empty() || remote_paths.len() > MAX_SELECTION {
        return Err(AppError::InvalidInput("select what to download".into()));
    }
    for p in &remote_paths {
        paths::check_remote_path(p)?;
    }
    let sftp = state.sessions.sftp(session).await?;
    let Some(local_dir) = pick(app.clone(), Pick::Folder, "Download to")
        .await?
        .into_iter()
        .next()
    else {
        return Ok(None);
    };
    let shown = local_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| local_dir.display().to_string());
    let events: Arc<dyn EventSink> = Arc::new(app);
    state.transfers.start(
        events,
        sftp,
        transfer,
        Request::Download {
            sources: remote_paths,
            local_dir,
        },
    )?;
    Ok(Some(shown))
}

#[tauri::command]
pub fn answer_transfer_conflict(
    state: State<'_, AppState>,
    transfer_id: String,
    decision: ConflictDecision,
) -> AppResult<()> {
    state
        .transfers
        .answer_conflict(parse_id(&transfer_id, "transfer")?, decision)
}

#[tauri::command]
pub fn cancel_transfer(state: State<'_, AppState>, transfer_id: String) -> AppResult<()> {
    state.transfers.cancel(parse_id(&transfer_id, "transfer")?)
}
