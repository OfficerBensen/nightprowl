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
    include_str!("../../migrations/0013_connection_order.sql"),
    include_str!("../../migrations/0014_telnet_serial_wsl.sql"),
    include_str!("../../migrations/0015_local_shell.sql"),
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
    if current == MIGRATIONS.len() {
        return Ok(());
    }
    // Off while the schema changes: rebuilding a table drops the old one, which would
    // otherwise delete the rows that refer to it. It cannot be switched inside a
    // transaction, so each migration checks the references before it commits instead.
    conn.pragma_update(None, "foreign_keys", false)?;
    let applied = apply_migrations(conn, current);
    conn.pragma_update(None, "foreign_keys", true)?;
    applied
}

fn apply_migrations(conn: &mut SqliteConn, current: usize) -> AppResult<()> {
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let version = index + 1;
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        if tx
            .prepare("PRAGMA foreign_key_check")?
            .query([])?
            .next()?
            .is_some()
        {
            return Err(AppError::Database(format!(
                "migration {version} would leave broken references"
            )));
        }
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
    fn existing_connections_keep_their_alphabetical_order() {
        let mut conn = SqliteConn::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        for sql in &MIGRATIONS[..12] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 12).unwrap();
        conn.execute_batch(
            "INSERT INTO folders (id, name, created_at) VALUES ('f', 'Prod', 0);
             INSERT INTO connections (id, name, protocol, host, port, auth_method, folder_id, created_at, updated_at)
             VALUES ('1', 'web', 'ssh', 'h', 22, 'agent', NULL, 0, 0),
                    ('2', 'Db', 'ssh', 'h', 22, 'agent', NULL, 0, 0),
                    ('3', 'api', 'ssh', 'h', 22, 'agent', NULL, 0, 0),
                    ('4', 'API', 'ssh', 'h', 22, 'agent', NULL, 0, 0),
                    ('5', 'zeta', 'ssh', 'h', 22, 'agent', 'f', 0, 0),
                    ('6', 'Beta', 'ssh', 'h', 22, 'agent', 'f', 0, 0);",
        )
        .unwrap();

        migrate(&mut conn).unwrap();
        let places = |folder: Option<&str>| -> Vec<(String, i64)> {
            conn.prepare(
                "SELECT id, position FROM connections WHERE folder_id IS ?1 ORDER BY position",
            )
            .unwrap()
            .query_map([folder], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
        };
        let at = |id: &str, n: i64| (id.to_owned(), n);
        assert_eq!(
            places(None),
            [at("3", 0), at("4", 1), at("2", 2), at("1", 3)]
        );
        assert_eq!(places(Some("f")), [at("6", 0), at("5", 1)]);
    }

    #[test]
    fn rebuilding_connections_keeps_what_refers_to_them() {
        let mut conn = SqliteConn::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        for sql in &MIGRATIONS[..13] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 13).unwrap();
        conn.execute_batch(
            "INSERT INTO connections (id, name, protocol, host, port, auth_method, secret_ref, jump_host_id, position, created_at, updated_at)
             VALUES ('hop', 'hop', 'ssh', 'h', 22, 'agent', NULL, NULL, 4, 1, 2),
                    ('c', 'c', 'ssh', 'h', 22, 'password', 'connection:c', 'hop', 7, 1, 2);
             INSERT INTO connection_tags VALUES ('c', 'prod');
             INSERT INTO port_forwards (connection_id, position, kind, bind_address, bind_port)
             VALUES ('c', 0, 'dynamic', '127.0.0.1', 1080);
             INSERT INTO window_geometry (connection_id, x, y, width, height, updated_at)
             VALUES ('c', 1, 2, 3, 4, 0);",
        )
        .unwrap();

        migrate(&mut conn).unwrap();
        let row: (String, String, i64) = conn
            .query_row(
                "SELECT secret_ref, jump_host_id, position FROM connections WHERE id = 'c'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(row, ("connection:c".into(), "hop".into(), 7));
        let count = |conn: &SqliteConn, table: &str| -> i64 {
            conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap()
        };
        for table in ["connection_tags", "port_forwards", "window_geometry"] {
            assert_eq!(count(&conn, table), 1, "{table}");
        }

        // The references still work, and are enforced again.
        conn.execute("DELETE FROM connections WHERE id = 'hop'", [])
            .unwrap();
        let jump: Option<String> = conn
            .query_row(
                "SELECT jump_host_id FROM connections WHERE id = 'c'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(jump, None);
        conn.execute("DELETE FROM connections WHERE id = 'c'", [])
            .unwrap();
        for table in ["connection_tags", "port_forwards", "window_geometry"] {
            assert_eq!(count(&conn, table), 0, "{table}");
        }
    }

    #[test]
    fn local_shell_migration_keeps_serial_settings() {
        let mut conn = SqliteConn::open_in_memory().unwrap();
        for sql in &MIGRATIONS[..14] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 14).unwrap();
        conn.execute_batch(
            "INSERT INTO connections (id, name, protocol, host, port, auth_method, position, created_at, updated_at,
                 serial_baud_rate, serial_data_bits, serial_parity, serial_stop_bits, serial_flow_control)
             VALUES ('s', 'console', 'serial', 'COM3', 0, 'none', 5, 1, 2, 115200, 7, 'even', 2, 'rtscts');",
        )
        .unwrap();

        migrate(&mut conn).unwrap();
        let row: (i64, i64, i64, String, i64, String) = conn
            .query_row(
                "SELECT position, serial_baud_rate, serial_data_bits, serial_parity,
                        serial_stop_bits, serial_flow_control FROM connections WHERE id = 's'",
                [],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(row, (5, 115_200, 7, "even".into(), 2, "rtscts".into()));
    }

    #[test]
    fn refuses_newer_schema() {
        let mut conn = SqliteConn::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 999).unwrap();
        assert!(migrate(&mut conn).is_err());
    }
}
