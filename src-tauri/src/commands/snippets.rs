//! Saved command snippets for terminals (db/snippets.rs). Their text is never logged.

use tauri::State;

use super::AppState;
use crate::db::snippets::{self, Snippet, SnippetInput};
use crate::error::AppResult;

#[tauri::command]
pub fn list_snippets(state: State<'_, AppState>) -> AppResult<Vec<Snippet>> {
    snippets::list(&state.db)
}

/// Creates a snippet, or updates the one with `id`.
#[tauri::command]
pub fn save_snippet(
    state: State<'_, AppState>,
    id: Option<String>,
    input: SnippetInput,
) -> AppResult<Snippet> {
    match id {
        Some(id) => snippets::update(&state.db, &id, input),
        None => snippets::create(&state.db, input),
    }
}

#[tauri::command]
pub fn delete_snippet(state: State<'_, AppState>, id: String) -> AppResult<()> {
    snippets::delete(&state.db, &id)
}
