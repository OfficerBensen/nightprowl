//! Trusted SSH host keys. A host key is stored only after the user accepts it, and a
//! changed key is reported (never silently replaced) until the user confirms the change.

use rusqlite::{Connection as SqliteConn, params};
use serde::Serialize;

use super::{Db, now};
use crate::error::{AppError, AppResult};

/// A trusted host key, as listed in the Known hosts manager. The key itself stays in
/// the backend; the frontend sees its type and fingerprint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownHost {
    pub host: String,
    pub port: u16,
    pub key_type: String,
    pub fingerprint: String,
    pub added_at: i64,
}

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

/// The key types ("ssh-ed25519", "ssh-rsa", …) trusted for host:port, in the order they
/// were added.
pub fn known_key_types(db: &Db, host: &str, port: u16) -> AppResult<Vec<String>> {
    let conn = db.lock()?;
    let mut stmt = conn.prepare(
        "SELECT key FROM known_hosts WHERE host = ?1 AND port = ?2 ORDER BY added_at, key",
    )?;
    let keys = stmt
        .query_map(params![host_key(host), port], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut types: Vec<String> = Vec::new();
    for key in keys {
        if let Some(t) = key.split_whitespace().next()
            && !types.iter().any(|x| x == t)
        {
            types.push(t.to_owned());
        }
    }
    Ok(types)
}

/// Every trusted host key, sorted by host then port.
pub fn list(db: &Db) -> AppResult<Vec<KnownHost>> {
    let conn = db.lock()?;
    let mut stmt = conn.prepare(
        "SELECT host, port, key, fingerprint, added_at FROM known_hosts
         ORDER BY host, port, added_at",
    )?;
    let rows = stmt
        .query_map([], |r| {
            let key: String = r.get(2)?;
            Ok(KnownHost {
                host: r.get(0)?,
                port: r.get(1)?,
                key_type: key.split_whitespace().next().unwrap_or_default().to_owned(),
                fingerprint: r.get(3)?,
                added_at: r.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Stops trusting the key with `fingerprint` for host:port. The next connection asks
/// again, as on a first connect.
pub fn remove(db: &Db, host: &str, port: u16, fingerprint: &str) -> AppResult<()> {
    let conn = db.lock()?;
    let n = conn.execute(
        "DELETE FROM known_hosts WHERE host = ?1 AND port = ?2 AND fingerprint = ?3",
        params![host_key(host), port, fingerprint],
    )?;
    if n == 0 {
        return Err(AppError::NotFound(format!(
            "no trusted key {fingerprint} for {host}:{port}"
        )));
    }
    Ok(())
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
    fn key_types_list_and_remove() {
        let db = Db::open_in_memory().unwrap();
        let rsa = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAAB";
        trust(&db, "Web1", 22, KEY_A, "SHA256:a", false).unwrap();
        trust(&db, "web1", 22, rsa, "SHA256:r", false).unwrap();
        trust(&db, "db1", 2222, KEY_B, "SHA256:b", false).unwrap();

        let mut types = known_key_types(&db, "WEB1", 22).unwrap();
        types.sort();
        assert_eq!(types, ["ssh-ed25519", "ssh-rsa"]);
        assert!(known_key_types(&db, "web1", 23).unwrap().is_empty());

        let all = list(&db).unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].host, "db1");
        assert_eq!(all[0].port, 2222);
        assert_eq!(all[0].key_type, "ssh-ed25519");

        remove(&db, "Web1", 22, "SHA256:r").unwrap();
        assert_eq!(known_key_types(&db, "web1", 22).unwrap(), ["ssh-ed25519"]);
        assert!(matches!(
            remove(&db, "web1", 22, "SHA256:r"),
            Err(AppError::NotFound(_))
        ));
        // Removing the last key makes the host unknown again.
        remove(&db, "web1", 22, "SHA256:a").unwrap();
        assert_eq!(
            check(&db, "web1", 22, KEY_A).unwrap(),
            HostKeyStatus::Unknown
        );
    }

    #[test]
    fn normalize_drops_comment() {
        assert_eq!(normalize_key(&format!("  {KEY_A}  me@host ")), KEY_A);
    }
}
