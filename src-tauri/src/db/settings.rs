//! App-wide settings. Set only through their own commands; an imported connections file
//! never touches them. Values are not secret.

use rusqlite::{OptionalExtension, params};

use super::{Db, now};
use crate::error::AppResult;

/// Path of the PKCS#11 module used for smart cards (see smartcard/module.rs).
pub const PKCS11_MODULE: &str = "pkcs11_module";
/// "1" to check GitHub for a newer release when the app starts; absent means off.
pub const STARTUP_UPDATE_CHECK: &str = "startup_update_check";

pub fn get(db: &Db, key: &str) -> AppResult<Option<String>> {
    let conn = db.lock()?;
    Ok(conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?)
}

/// Sets `key`, or removes it when `value` is None.
pub fn set(db: &Db, key: &str, value: Option<&str>) -> AppResult<()> {
    let conn = db.lock()?;
    match value {
        Some(v) => conn.execute(
            "INSERT INTO app_settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, v, now()],
        )?,
        None => conn.execute("DELETE FROM app_settings WHERE key = ?1", params![key])?,
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_get_replace_and_clear() {
        let db = Db::open_in_memory().unwrap();
        assert_eq!(get(&db, PKCS11_MODULE).unwrap(), None);
        set(&db, PKCS11_MODULE, Some("/a.so")).unwrap();
        set(&db, PKCS11_MODULE, Some("/b.so")).unwrap();
        assert_eq!(get(&db, PKCS11_MODULE).unwrap().as_deref(), Some("/b.so"));
        set(&db, PKCS11_MODULE, None).unwrap();
        assert_eq!(get(&db, PKCS11_MODULE).unwrap(), None);
    }
}
