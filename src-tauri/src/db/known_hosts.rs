//! Trusted SSH host keys. A host key is stored only after the user accepts it, and a
//! changed key is reported (never silently replaced) until the user confirms the change.

use rusqlite::{Connection as SqliteConn, params};

use super::{Db, now};
use crate::error::AppResult;

/// Result of looking up a server's host key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyStatus {
    /// The key is trusted for this host and port.
    Trusted,
    /// Nothing is stored for this host and port (first connect).
    Unknown,
    /// Other keys are trusted for this host and port, but not this one.
    Changed { known_fingerprints: Vec<String> },
}

/// Lowercased host name; DNS names are case-insensitive.
fn host_key(host: &str) -> String {
    host.trim().to_ascii_lowercase()
}

/// The key as "<algorithm> <base64>", without a comment or surrounding whitespace.
pub fn normalize_key(openssh: &str) -> String {
    openssh
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn check(db: &Db, host: &str, port: u16, key: &str) -> AppResult<HostKeyStatus> {
    let conn = db.lock()?;
    check_conn(&conn, host, port, key)
}

fn check_conn(conn: &SqliteConn, host: &str, port: u16, key: &str) -> AppResult<HostKeyStatus> {
    let key = normalize_key(key);
    let mut stmt =
        conn.prepare("SELECT key, fingerprint FROM known_hosts WHERE host = ?1 AND port = ?2")?;
    let rows = stmt
        .query_map(params![host_key(host), port], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if rows.is_empty() {
        return Ok(HostKeyStatus::Unknown);
    }
    if rows.iter().any(|(k, _)| *k == key) {
        return Ok(HostKeyStatus::Trusted);
    }
    Ok(HostKeyStatus::Changed {
        known_fingerprints: rows.into_iter().map(|(_, fp)| fp).collect(),
    })
}

/// Trusts `key` for host:port. With `replace`, every other key stored for host:port is
/// removed first (the user confirmed a changed key).
pub fn trust(
    db: &Db,
    host: &str,
    port: u16,
    key: &str,
    fingerprint: &str,
    replace: bool,
) -> AppResult<()> {
    let mut conn = db.lock()?;
    let tx = conn.transaction()?;
    let host = host_key(host);
    if replace {
        tx.execute(
            "DELETE FROM known_hosts WHERE host = ?1 AND port = ?2",
            params![host, port],
        )?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO known_hosts (host, port, key, fingerprint, added_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![host, port, normalize_key(key), fingerprint, now()],
    )?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_A: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAA";
    const KEY_B: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBBB";

    #[test]
    fn first_connect_then_trusted() {
        let db = Db::open_in_memory().unwrap();
        assert_eq!(
            check(&db, "Web1", 22, KEY_A).unwrap(),
            HostKeyStatus::Unknown
        );
        trust(
            &db,
            "Web1",
            22,
            &format!("{KEY_A} root@web1"),
            "SHA256:a",
            false,
        )
        .unwrap();
        assert_eq!(
            check(&db, "web1", 22, KEY_A).unwrap(),
            HostKeyStatus::Trusted
        );
        // Another port is another host.
        assert_eq!(
            check(&db, "web1", 2222, KEY_A).unwrap(),
            HostKeyStatus::Unknown
        );
    }

    #[test]
    fn changed_key_is_reported_until_replaced() {
        let db = Db::open_in_memory().unwrap();
        trust(&db, "web1", 22, KEY_A, "SHA256:a", false).unwrap();
        assert_eq!(
            check(&db, "web1", 22, KEY_B).unwrap(),
            HostKeyStatus::Changed {
                known_fingerprints: vec!["SHA256:a".into()]
            }
        );
        trust(&db, "web1", 22, KEY_B, "SHA256:b", true).unwrap();
        assert_eq!(
            check(&db, "web1", 22, KEY_B).unwrap(),
            HostKeyStatus::Trusted
        );
        assert!(matches!(
            check(&db, "web1", 22, KEY_A).unwrap(),
            HostKeyStatus::Changed { .. }
        ));
    }

    #[test]
    fn normalize_drops_comment() {
        assert_eq!(normalize_key(&format!("  {KEY_A}  me@host ")), KEY_A);
    }
}
