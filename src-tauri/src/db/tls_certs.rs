//! Pinned TLS server certificates (those that do not chain to the OS trust store), for
//! RDP and VNC (VeNCrypt). A certificate is stored only after the user accepts it, and a
//! changed certificate is reported (never silently replaced) until the user confirms
//! the change.

use rusqlite::params;

use super::known_hosts::{HostKeyStatus, KnownHost};
use super::{Db, now};
use crate::error::AppResult;

/// Which protocol a certificate was pinned for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Rdp,
    Vnc,
}

impl Service {
    fn as_str(self) -> &'static str {
        match self {
            Service::Rdp => "rdp",
            Service::Vnc => "vnc",
        }
    }

    /// Key type shown in the Known hosts manager.
    fn key_type(service: &str) -> &'static str {
        if service == "vnc" {
            "VNC certificate"
        } else {
            "RDP certificate"
        }
    }
}

fn host_key(host: &str) -> String {
    host.trim().to_ascii_lowercase()
}

pub fn check(db: &Db, host: &str, port: u16, fingerprint: &str) -> AppResult<HostKeyStatus> {
    let conn = db.lock()?;
    let mut stmt =
        conn.prepare("SELECT fingerprint FROM tls_certificates WHERE host = ?1 AND port = ?2")?;
    let known = stmt
        .query_map(params![host_key(host), port], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if known.is_empty() {
        Ok(HostKeyStatus::Unknown)
    } else if known.iter().any(|fp| fp == fingerprint) {
        Ok(HostKeyStatus::Trusted)
    } else {
        Ok(HostKeyStatus::Changed {
            known_fingerprints: known,
        })
    }
}

/// Trusts the certificate for host:port. With `replace`, every other certificate stored
/// for host:port is removed first (the user confirmed a changed certificate).
pub fn trust(
    db: &Db,
    service: Service,
    host: &str,
    port: u16,
    fingerprint: &str,
    subject: &str,
    replace: bool,
) -> AppResult<()> {
    let mut conn = db.lock()?;
    let tx = conn.transaction()?;
    let host = host_key(host);
    if replace {
        tx.execute(
            "DELETE FROM tls_certificates WHERE host = ?1 AND port = ?2",
            params![host, port],
        )?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO tls_certificates (host, port, fingerprint, subject, added_at, service)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![host, port, fingerprint, subject, now(), service.as_str()],
    )?;
    tx.commit()?;
    Ok(())
}

/// Every trusted certificate, in the Known hosts manager's shape.
pub fn list(db: &Db) -> AppResult<Vec<KnownHost>> {
    let conn = db.lock()?;
    let mut stmt = conn.prepare(
        "SELECT host, port, fingerprint, added_at, service FROM tls_certificates
         ORDER BY host, port, added_at",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(KnownHost {
                host: r.get(0)?,
                port: r.get(1)?,
                key_type: Service::key_type(&r.get::<_, String>(4)?).to_owned(),
                fingerprint: r.get(2)?,
                added_at: r.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Stops trusting a certificate. Returns false if none matched.
pub fn remove(db: &Db, host: &str, port: u16, fingerprint: &str) -> AppResult<bool> {
    let conn = db.lock()?;
    let n = conn.execute(
        "DELETE FROM tls_certificates WHERE host = ?1 AND port = ?2 AND fingerprint = ?3",
        params![host_key(host), port, fingerprint],
    )?;
    Ok(n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_connect_trust_change_and_remove() {
        let db = Db::open_in_memory().unwrap();
        assert_eq!(
            check(&db, "Win1", 3389, "AA").unwrap(),
            HostKeyStatus::Unknown
        );
        trust(&db, Service::Rdp, "Win1", 3389, "AA", "CN=win1", false).unwrap();
        assert_eq!(
            check(&db, "win1", 3389, "AA").unwrap(),
            HostKeyStatus::Trusted
        );
        assert_eq!(
            check(&db, "win1", 3390, "AA").unwrap(),
            HostKeyStatus::Unknown
        );
        assert_eq!(
            check(&db, "win1", 3389, "BB").unwrap(),
            HostKeyStatus::Changed {
                known_fingerprints: vec!["AA".into()]
            }
        );
        trust(&db, Service::Rdp, "win1", 3389, "BB", "CN=win1", true).unwrap();
        assert!(matches!(
            check(&db, "win1", 3389, "AA").unwrap(),
            HostKeyStatus::Changed { .. }
        ));

        let all = list(&db).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].key_type, "RDP certificate");
        assert_eq!(all[0].fingerprint, "BB");

        assert!(!remove(&db, "WIN1", 3389, "AA").unwrap());
        assert!(remove(&db, "WIN1", 3389, "BB").unwrap());
        assert_eq!(
            check(&db, "win1", 3389, "BB").unwrap(),
            HostKeyStatus::Unknown
        );
    }

    #[test]
    fn vnc_certificates_are_labelled() {
        let db = Db::open_in_memory().unwrap();
        trust(&db, Service::Vnc, "pi", 5900, "CC", "CN=pi", false).unwrap();
        trust(&db, Service::Rdp, "pi", 3389, "DD", "CN=pi", false).unwrap();
        let all = list(&db).unwrap();
        let types: Vec<_> = all.iter().map(|k| (k.port, k.key_type.as_str())).collect();
        assert_eq!(
            types,
            vec![(3389, "RDP certificate"), (5900, "VNC certificate")]
        );
    }

    #[test]
    fn ssh_keys_and_certificates_are_separate() {
        let db = Db::open_in_memory().unwrap();
        super::super::known_hosts::trust(&db, "h", 3389, "ssh-ed25519 AAAA", "SHA256:x", false)
            .unwrap();
        assert_eq!(check(&db, "h", 3389, "AA").unwrap(), HostKeyStatus::Unknown);
    }
}
