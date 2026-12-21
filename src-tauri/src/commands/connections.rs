//! Folder and connection commands. The plain functions hold the logic (and are unit
//! tested); the `#[tauri::command]` wrappers only pull them out of managed state.

use serde::Deserialize;
use tauri::State;
use zeroize::Zeroizing;

use super::AppState;
use crate::db::models::{Connection, ConnectionInput, Folder, FolderInput, MAX_NAME_LEN};
use crate::db::{Db, new_id, repo};
use crate::error::{AppError, AppResult};
use crate::secrets::{SecretStore, connection_account};

/// What to do with a connection's stored secret on update.
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum SecretUpdate {
    Keep,
    Set { value: Zeroizing<String> },
    Clear,
}

fn non_empty(secret: Option<Zeroizing<String>>) -> Option<Zeroizing<String>> {
    secret.filter(|s| !s.is_empty())
}

fn no_secret_allowed() -> AppError {
    AppError::InvalidInput("this auth method does not use a stored password or passphrase".into())
}

pub fn create(
    db: &Db,
    secrets: &dyn SecretStore,
    input: ConnectionInput,
    secret: Option<Zeroizing<String>>,
) -> AppResult<Connection> {
    let secret = non_empty(secret);
    if secret.is_some() && !input.auth_method.stores_secret() {
        return Err(no_secret_allowed());
    }
    let id = new_id();
    let account = secret.as_ref().map(|_| connection_account(&id));

    let mut conn = db.lock()?;
    let tx = conn.transaction()?;
    let created = repo::insert_connection(&tx, &id, input, account.as_deref())?;
    if let (Some(account), Some(secret)) = (&account, &secret) {
        secrets.set(account, secret)?; // on failure the transaction rolls back
    }
    if let Err(e) = tx.commit() {
        if let Some(account) = &account {
            let _ = secrets.delete(account);
        }
        return Err(e.into());
    }
    tracing::info!(id = %created.id, protocol = created.protocol.as_str(), "connection created");
    Ok(created)
}

pub fn update(
    db: &Db,
    secrets: &dyn SecretStore,
    id: &str,
    input: ConnectionInput,
    secret: SecretUpdate,
) -> AppResult<Connection> {
    let account = connection_account(id);
    let mut conn = db.lock()?;
    let tx = conn.transaction()?;
    let (existing, old_ref) = repo::get_connection_with_ref(&tx, id)?;

    let auth = input.auth_method;
    let mut secret = match secret {
        SecretUpdate::Set { value } if value.is_empty() => SecretUpdate::Clear,
        other => other,
    };
    if !auth.stores_secret() {
        if matches!(secret, SecretUpdate::Set { .. }) {
            return Err(no_secret_allowed());
        }
        secret = SecretUpdate::Clear;
    } else if auth != existing.auth_method && matches!(secret, SecretUpdate::Keep) {
        // A password is not a key passphrase (or vice versa): drop the old one.
        secret = SecretUpdate::Clear;
    }

    let (new_ref, delete_after_commit) = match &secret {
        SecretUpdate::Keep => (old_ref.clone(), false),
        SecretUpdate::Set { .. } => (Some(account.clone()), false),
        SecretUpdate::Clear => (None, old_ref.is_some()),
    };

    let updated = repo::update_connection(&tx, id, input, new_ref.as_deref())?;
    if let SecretUpdate::Set { value } = &secret {
        secrets.set(&account, value)?;
    }
    tx.commit()?;

    if delete_after_commit && let Err(e) = secrets.delete(&account) {
        tracing::warn!(id, error = %e, "could not remove old secret from keyring");
    }
    tracing::info!(id, "connection updated");
    Ok(updated)
}

pub fn delete(db: &Db, secrets: &dyn SecretStore, id: &str) -> AppResult<()> {
    {
        let conn = db.lock()?;
        repo::delete_connection(&conn, id)?;
    }
    if let Err(e) = secrets.delete(&connection_account(id)) {
        tracing::warn!(id, error = %e, "could not remove secret from keyring");
    }
    tracing::info!(id, "connection deleted");
    Ok(())
}

fn copy_name(name: &str) -> String {
    let suffix = " (copy)";
    let keep = MAX_NAME_LEN.saturating_sub(suffix.chars().count());
    let base: String = name.chars().take(keep).collect();
    format!("{base}{suffix}")
}

/// Copies a connection, including its stored secret. The copy goes right after the original.
pub fn duplicate(db: &Db, secrets: &dyn SecretStore, id: &str) -> AppResult<Connection> {
    let (source, old_ref) = {
        let conn = db.lock()?;
        repo::get_connection_with_ref(&conn, id)?
    };
    let secret = match &old_ref {
        Some(r) => secrets.get(r)?,
        None => None,
    };
    let mut input = ConnectionInput::from(&source);
    input.name = copy_name(&source.name);
    let copy = create(db, secrets, input, secret)?;
    // The copy exists by now; if it cannot be placed it just stays at the end of the folder.
    let mut conn = db.lock()?;
    let placed = conn.transaction().map_err(AppError::from).and_then(|tx| {
        repo::move_connection_after(&tx, &copy.id, &source)?;
        Ok(tx.commit()?)
    });
    if let Err(e) = placed {
        tracing::warn!(id = %copy.id, error = %e, "could not place the copy after its original");
    }
    Ok(copy)
}

#[tauri::command]
pub async fn list_connections(state: State<'_, AppState>) -> AppResult<Vec<Connection>> {
    repo::list_connections(&*state.db.lock()?)
}

#[tauri::command]
pub async fn create_connection(
    state: State<'_, AppState>,
    input: ConnectionInput,
    secret: Option<Zeroizing<String>>,
) -> AppResult<Connection> {
    create(&state.db, state.secrets.as_ref(), input, secret)
}

#[tauri::command]
pub async fn update_connection(
    state: State<'_, AppState>,
    id: String,
    input: ConnectionInput,
    secret: SecretUpdate,
) -> AppResult<Connection> {
    update(&state.db, state.secrets.as_ref(), &id, input, secret)
}

#[tauri::command]
pub async fn delete_connection(state: State<'_, AppState>, id: String) -> AppResult<()> {
    delete(&state.db, state.secrets.as_ref(), &id)
}

#[tauri::command]
pub async fn duplicate_connection(state: State<'_, AppState>, id: String) -> AppResult<Connection> {
    duplicate(&state.db, state.secrets.as_ref(), &id)
}

/// Moves a connection into a folder (none: Ungrouped), before another connection there or
/// to the end. Never touches its other fields or its secret.
#[tauri::command]
pub async fn move_connection(
    state: State<'_, AppState>,
    id: String,
    folder_id: Option<String>,
    before_id: Option<String>,
) -> AppResult<()> {
    let mut conn = state.db.lock()?;
    let tx = conn.transaction()?;
    repo::move_connection(&tx, &id, folder_id.as_deref(), before_id.as_deref())?;
    tx.commit()?;
    Ok(())
}

#[tauri::command]
pub async fn list_folders(state: State<'_, AppState>) -> AppResult<Vec<Folder>> {
    repo::list_folders(&*state.db.lock()?)
}

#[tauri::command]
pub async fn create_folder(state: State<'_, AppState>, input: FolderInput) -> AppResult<Folder> {
    repo::insert_folder(&*state.db.lock()?, input)
}

#[tauri::command]
pub async fn update_folder(
    state: State<'_, AppState>,
    id: String,
    input: FolderInput,
) -> AppResult<Folder> {
    repo::update_folder(&*state.db.lock()?, &id, input)
}

#[tauri::command]
pub async fn delete_folder(state: State<'_, AppState>, id: String) -> AppResult<()> {
    let mut conn = state.db.lock()?;
    let tx = conn.transaction()?;
    repo::delete_folder(&tx, &id)?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::*;
    use crate::db::models::AuthMethod;
    use crate::db::models::tests::ssh_input;
    use crate::secrets::MemoryStore;

    fn pw(s: &str) -> Option<Zeroizing<String>> {
        Some(Zeroizing::new(s.into()))
    }

    fn secret_of(store: &MemoryStore, id: &str) -> Option<String> {
        store
            .get(&connection_account(id))
            .unwrap()
            .map(|s| s.to_string())
    }

    #[test]
    fn create_stores_secret_in_keyring_not_db() {
        let db = Db::open_in_memory().unwrap();
        let store = MemoryStore::default();
        let c = create(&db, &store, ssh_input(), pw("hunter2")).unwrap();
        assert!(c.has_secret);
        assert_eq!(secret_of(&store, &c.id).as_deref(), Some("hunter2"));

        let conn = db.lock().unwrap();
        let dump: String = conn
            .query_row(
                "SELECT group_concat(COALESCE(secret_ref,'') || name || host || notes) FROM connections",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!dump.contains("hunter2"));
    }

    #[test]
    fn create_rolls_back_when_keyring_fails() {
        let db = Db::open_in_memory().unwrap();
        let store = MemoryStore::default();
        store.fail.store(true, Ordering::SeqCst);
        assert!(create(&db, &store, ssh_input(), pw("x")).is_err());
        assert!(
            repo::list_connections(&db.lock().unwrap())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn create_rejects_secret_for_agent_and_smartcard() {
        let db = Db::open_in_memory().unwrap();
        let store = MemoryStore::default();
        for auth in [AuthMethod::Agent, AuthMethod::SmartCard] {
            let mut input = ssh_input();
            input.auth_method = auth;
            assert!(matches!(
                create(&db, &store, input, pw("1234")),
                Err(AppError::InvalidInput(_))
            ));
        }
        assert_eq!(store.len(), 0);
    }

    #[test]
    fn update_secret_actions() {
        let db = Db::open_in_memory().unwrap();
        let store = MemoryStore::default();
        let c = create(&db, &store, ssh_input(), pw("one")).unwrap();

        let u = update(&db, &store, &c.id, ssh_input(), SecretUpdate::Keep).unwrap();
        assert!(u.has_secret);
        assert_eq!(secret_of(&store, &c.id).as_deref(), Some("one"));

        let value = Zeroizing::new("two".to_string());
        update(&db, &store, &c.id, ssh_input(), SecretUpdate::Set { value }).unwrap();
        assert_eq!(secret_of(&store, &c.id).as_deref(), Some("two"));

        let u = update(&db, &store, &c.id, ssh_input(), SecretUpdate::Clear).unwrap();
        assert!(!u.has_secret);
        assert_eq!(store.len(), 0);
    }

    #[test]
    fn changing_auth_method_drops_old_secret() {
        let db = Db::open_in_memory().unwrap();
        let store = MemoryStore::default();
        let c = create(&db, &store, ssh_input(), pw("pw")).unwrap();

        let mut input = ssh_input();
        input.auth_method = AuthMethod::Key;
        input.key_path = Some("~/.ssh/id_ed25519".into());
        let u = update(&db, &store, &c.id, input, SecretUpdate::Keep).unwrap();
        assert!(!u.has_secret);
        assert_eq!(store.len(), 0);

        let mut input = ssh_input();
        input.auth_method = AuthMethod::Agent;
        let value = Zeroizing::new("x".to_string());
        assert!(update(&db, &store, &c.id, input, SecretUpdate::Set { value }).is_err());
    }

    #[test]
    fn delete_and_duplicate() {
        let db = Db::open_in_memory().unwrap();
        let store = MemoryStore::default();
        let c = create(&db, &store, ssh_input(), pw("pw")).unwrap();

        let d = duplicate(&db, &store, &c.id).unwrap();
        assert_ne!(d.id, c.id);
        assert_eq!(d.name, "web-1 (copy)");
        assert_eq!(secret_of(&store, &d.id).as_deref(), Some("pw"));

        // A second copy lands between the original and the first one.
        let e = duplicate(&db, &store, &c.id).unwrap();
        let ids: Vec<String> = repo::list_connections(&db.lock().unwrap())
            .unwrap()
            .into_iter()
            .map(|x| x.id)
            .collect();
        assert_eq!(ids, [c.id.clone(), e.id, d.id.clone()]);

        delete(&db, &store, &c.id).unwrap();
        assert!(secret_of(&store, &c.id).is_none());
        assert_eq!(secret_of(&store, &d.id).as_deref(), Some("pw"));
        assert!(matches!(
            delete(&db, &store, &c.id),
            Err(AppError::NotFound(_))
        ));
    }

    #[test]
    fn copy_name_respects_max_len() {
        let long = "x".repeat(MAX_NAME_LEN);
        assert_eq!(copy_name(&long).chars().count(), MAX_NAME_LEN);
    }
}
