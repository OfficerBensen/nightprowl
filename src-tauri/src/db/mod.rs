//! SQLite connection store with numbered migrations. Holds no secrets: a connection's
//! password or passphrase lives in the OS keyring and SQLite keeps only its reference.

pub mod known_hosts;
pub mod models;
pub mod repo;
pub mod settings;
pub mod snippets;
pub mod tls_certs;
pub mod transfer;
pub mod window_geometry;

use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection as SqliteConn;

use crate::error::{AppError, AppResult};

/// Migrations in order. Migration N (1-based) brings the schema to `user_version` N.
/// Never edit a shipped migration; add a new file instead.
const MIGRATIONS: &[&str] = &[
    include_str!("../../migrations/0001_connections.sql"),
    include_str!("../../migrations/0002_known_hosts.sql"),
    include_str!("../../migrations/0003_rdp_certificates.sql"),
    include_str!("../../migrations/0004_tls_certificates.sql"),
    include_str!("../../migrations/0005_app_settings.sql"),
    include_str!("../../migrations/0006_x11_forwarding.sql"),
    include_str!("../../migrations/0007_shared_clipboard.sql"),
    include_str!("../../migrations/0008_desktop_scaling.sql"),
    include_str!("../../migrations/0009_window_geometry.sql"),
    include_str!("../../migrations/0010_jump_hosts.sql"),
    include_str!("../../migrations/0011_port_forwards.sql"),
    include_str!("../../migrations/0012_snippets.sql"),
];

pub struct Db {
    conn: Mutex<SqliteConn>,
}

impl Db {
    pub fn open(path: &Path) -> AppResult<Self> {
        Self::init(SqliteConn::open(path)?)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> AppResult<Self> {
        Self::init(SqliteConn::open_in_memory()?)
    }

    fn init(mut conn: SqliteConn) -> AppResult<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        // journal_mode returns a row, so it needs the _and_check variant.
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        migrate(&mut conn)?;
        Ok(Db {
            conn: Mutex::new(conn),
        })
    }

    pub fn lock(&self) -> AppResult<MutexGuard<'_, SqliteConn>> {
        self.conn
            .lock()
            .map_err(|_| AppError::Internal("database lock poisoned".into()))
    }
}

fn migrate(conn: &mut SqliteConn) -> AppResult<()> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let current = usize::try_from(current)
        .map_err(|_| AppError::Database(format!("invalid schema version {current}")))?;
    if current > MIGRATIONS.len() {
        return Err(AppError::Database(format!(
            "database schema version {current} is newer than this app supports ({})",
            MIGRATIONS.len()
        )));
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let version = index + 1;
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", version as i64)?;
        tx.commit()?;
        tracing::info!(version, "applied database migration");
    }
    Ok(())
}

/// Seconds since the Unix epoch.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_apply_and_are_idempotent() {
        let db = Db::open_in_memory().unwrap();
        let mut conn = db.lock().unwrap();
        let v: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(v, MIGRATIONS.len() as i64);
        migrate(&mut conn).unwrap();
        let fk: i64 = conn
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1);
    }

    #[test]
    fn refuses_newer_schema() {
        let mut conn = SqliteConn::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 999).unwrap();
        assert!(migrate(&mut conn).is_err());
    }
}
