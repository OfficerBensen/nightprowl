//! Smart-card commands: list inserted cards, choose the PKCS#11 module, and lock the
//! cards (log them out, so the next SSH login asks for the PIN again).

use tauri::State;

use super::AppState;
use crate::db::settings;
use crate::error::{AppError, AppResult};
use crate::smartcard::{self, CardStatus, module};

/// The module in use and the cards it sees. Runs on a blocking thread: PKCS#11 calls
/// wait on the reader.
#[tauri::command]
pub async fn smart_card_status(state: State<'_, AppState>) -> AppResult<CardStatus> {
    let (path, configured) = smartcard::module_path(&state.db)?;
    let cards = state.sessions.cards().clone();
    tauri::async_runtime::spawn_blocking(move || cards.status(path.as_deref(), configured))
        .await
        .map_err(|e| AppError::Internal(format!("smart-card task failed: {e}")))
}

/// Sets the PKCS#11 module path, or clears it (None) to use auto-detection. Changing the
/// module logs out every card on the old one.
#[tauri::command]
pub fn set_pkcs11_module(state: State<'_, AppState>, path: Option<String>) -> AppResult<()> {
    let value = match path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => Some(
            module::validate(p)
                .map_err(AppError::InvalidInput)?
                .display()
                .to_string(),
        ),
        None => None,
    };
    settings::set(&state.db, settings::PKCS11_MODULE, value.as_deref())?;
    tracing::info!(
        configured = value.is_some(),
        "pkcs11 module setting changed"
    );
    Ok(())
}

/// Logs out every unlocked card.
#[tauri::command]
pub async fn lock_smart_cards(state: State<'_, AppState>) -> AppResult<()> {
    let cards = state.sessions.cards().clone();
    tauri::async_runtime::spawn_blocking(move || cards.lock_all())
        .await
        .map_err(|e| AppError::Internal(format!("smart-card task failed: {e}")))
}
