//! JSON import/export of folders and connections. Exports never contain secrets or
//! keyring references; imported connections start without a stored secret.

use std::collections::{HashMap, HashSet};

use rusqlite::Connection as SqliteConn;
use serde::{Deserialize, Serialize};

use super::models::{ConnectionInput, CryptoProfile, FolderInput};
use super::{new_id, now, repo};
use crate::error::{AppError, AppResult};

pub const FORMAT: &str = "nightprowl-connections";
pub const VERSION: u32 = 1;
/// Refuse to parse import files larger than this.
pub const MAX_IMPORT_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportFile {
    pub format: String,
    pub version: u32,
    pub exported_at: i64,
    pub folders: Vec<ExportFolder>,
    pub connections: Vec<ExportConnection>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportFolder {
    pub id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    pub name: String,
}

/// A connection in an export: exactly the editable fields, which hold no secrets.
/// Unknown fields (such as a "password" someone added by hand) make the import fail.
pub type ExportConnection = ConnectionInput;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub folders: usize,
    pub connections: usize,
    /// Imported connections with the Legacy profile (weak SSH algorithms, or
    /// unencrypted VNC), so the user is told about them.
    pub legacy: usize,
    /// Imported connections that had X11 forwarding on; it is turned off on import, so
    /// a file cannot open the local display to a server the user has not chosen.
    pub x11_disabled: usize,
    /// Imported connections that had the shared clipboard on; it is turned off on import,
    /// so a file cannot hand the local clipboard to a server the user has not chosen.
    pub clipboard_disabled: usize,
    /// Imported connections that had port forwards on; they are kept but turned off, so a
    /// file cannot open listening ports or reach into networks the user has not chosen.
    pub forwards_disabled: usize,
}

pub fn export(conn: &SqliteConn) -> AppResult<ExportFile> {
    let folders = repo::list_folders(conn)?
        .into_iter()
        .map(|f| ExportFolder {
            id: f.id,
            parent_id: f.parent_id,
            name: f.name,
        })
        .collect();
    let connections = repo::list_connections(conn)?
        .iter()
        .map(|c| ExportConnection {
            id: Some(c.id.clone()),
            ..ExportConnection::from(c)
        })
        .collect();
    Ok(ExportFile {
        format: FORMAT.into(),
        version: VERSION,
        exported_at: now(),
        folders,
        connections,
    })
}

pub fn parse(json: &str) -> AppResult<ExportFile> {
    let file: ExportFile = serde_json::from_str(json)
        .map_err(|e| AppError::InvalidInput(format!("not a valid Nightprowl export: {e}")))?;
    if file.format != FORMAT {
        return Err(AppError::InvalidInput(format!(
            "unexpected format '{}', expected '{FORMAT}'",
            file.format
        )));
    }
    if file.version != VERSION {
        return Err(AppError::InvalidInput(format!(
            "unsupported export version {} (this app reads version {VERSION})",
            file.version
        )));
    }
    Ok(file)
}

/// Imports everything with fresh ids. Run inside a transaction: on error nothing is kept.
/// Folders whose parent is missing (or that form a cycle) are placed at the top level.
pub fn import(conn: &SqliteConn, file: ExportFile) -> AppResult<ImportSummary> {
    let known: HashSet<&str> = file.folders.iter().map(|f| f.id.as_str()).collect();
    if known.len() != file.folders.len() {
        return Err(AppError::InvalidInput(
            "duplicate folder id in import".into(),
        ));
    }

    let mut id_map: HashMap<String, String> = HashMap::new();
    let mut pending: Vec<&ExportFolder> = file.folders.iter().collect();
    while !pending.is_empty() {
        let before = pending.len();
        let mut rest = Vec::new();
        for f in pending {
            let parent = match f.parent_id.as_deref() {
                None => Some(None),
                Some(p) if !known.contains(p) => Some(None),
                Some(p) => id_map.get(p).map(|new| Some(new.clone())),
            };
            match parent {
                Some(parent_id) => {
                    let new = repo::insert_folder(
                        conn,
                        FolderInput {
                            name: f.name.clone(),
                            parent_id,
                        },
                    )
                    .map_err(|e| prefix(e, &format!("folder '{}'", f.name)))?;
                    id_map.insert(f.id.clone(), new.id);
                }
                None => rest.push(f),
            }
        }
        if rest.len() == before {
            // Cycle: break it by putting the first remaining folder at the top level.
            let f = rest.remove(0);
            let new = repo::insert_folder(
                conn,
                FolderInput {
                    name: f.name.clone(),
                    parent_id: None,
                },
            )?;
            id_map.insert(f.id.clone(), new.id);
        }
        pending = rest;
    }

    let mut count = 0;
    let mut legacy = 0;
    let mut x11_disabled = 0;
    let mut clipboard_disabled = 0;
    let mut forwards_disabled = 0;
    // Jump hosts are linked once every connection has its new id.
    let mut conn_ids: HashMap<String, String> = HashMap::new();
    let mut jumps: Vec<(String, String)> = Vec::new();
    for c in file.connections {
        let mut input = c;
        let old_id = input.id.take();
        let jump = input.jump_host_id.take();
        input.folder_id = input.folder_id.and_then(|f| id_map.get(&f).cloned());
        if std::mem::take(&mut input.x11_forwarding) {
            x11_disabled += 1;
        }
        if std::mem::take(&mut input.shared_clipboard) {
            clipboard_disabled += 1;
        }
        let mut had_forward = false;
        for f in &mut input.port_forwards {
            had_forward |= std::mem::take(&mut f.enabled);
        }
        if had_forward {
            forwards_disabled += 1;
        }
        let name = input.name.clone();
        let saved = repo::insert_connection(conn, &new_id(), input, None)
            .map_err(|e| prefix(e, &format!("connection '{name}'")))?;
        if let Some(old) = old_id
            && conn_ids.insert(old, saved.id.clone()).is_some()
        {
            return Err(AppError::InvalidInput(
                "duplicate connection id in import".into(),
            ));
        }
        if let Some(jump) = jump {
            jumps.push((saved.id.clone(), jump));
        }
        count += 1;
        if saved.crypto_profile == CryptoProfile::Legacy {
            legacy += 1;
        }
    }

    // A jump host that is not in the file, or would make a loop, is left out: that
    // connection connects directly.
    for (id, old_jump) in jumps {
        if let Some(jump) = conn_ids.get(&old_jump)
            && let Err(e) = repo::set_jump_host(conn, &id, Some(jump))
        {
            tracing::warn!(error = %e, "imported jump host left out");
        }
    }

    Ok(ImportSummary {
        folders: id_map.len(),
        connections: count,
        legacy,
        x11_disabled,
        clipboard_disabled,
        forwards_disabled,
    })
}

fn prefix(e: AppError, what: &str) -> AppError {
    match e {
        AppError::InvalidInput(m) => AppError::InvalidInput(format!("{what}: {m}")),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::db::models::tests::ssh_input;

    #[test]
    fn export_import_round_trip_without_secrets() {
        let src = Db::open_in_memory().unwrap();
        let json = {
            let conn = src.lock().unwrap();
            let parent = repo::insert_folder(
                &conn,
                FolderInput {
                    name: "Prod".into(),
                    parent_id: None,
                },
            )
            .unwrap();
            let child = repo::insert_folder(
                &conn,
                FolderInput {
                    name: "EU".into(),
                    parent_id: Some(parent.id),
                },
            )
            .unwrap();
            let mut input = ssh_input();
            input.folder_id = Some(child.id);
            repo::insert_connection(&conn, &new_id(), input, Some("connection:x")).unwrap();
            serde_json::to_string(&export(&conn).unwrap()).unwrap()
        };
        assert!(!json.contains("secret"));
        assert!(!json.contains("connection:x"));

        let dst = Db::open_in_memory().unwrap();
        let mut conn = dst.lock().unwrap();
        let tx = conn.transaction().unwrap();
        let summary = import(&tx, parse(&json).unwrap()).unwrap();
        tx.commit().unwrap();
        assert_eq!(
            summary,
            ImportSummary {
                folders: 2,
                connections: 1,
                legacy: 0,
                x11_disabled: 0,
                clipboard_disabled: 0,
                forwards_disabled: 0,
            }
        );

        let c = &repo::list_connections(&conn).unwrap()[0];
        assert!(!c.has_secret);
        let folder = repo::get_folder(&conn, c.folder_id.as_deref().unwrap()).unwrap();
        assert_eq!(folder.name, "EU");
        let parent = repo::get_folder(&conn, folder.parent_id.as_deref().unwrap()).unwrap();
        assert_eq!(parent.name, "Prod");
    }

    #[test]
    fn rejects_files_with_secret_fields_or_wrong_format() {
        let base = r#"{"format":"nightprowl-connections","version":1,"exportedAt":0,"folders":[],"connections":[{"name":"a","protocol":"ssh","host":"h","port":22,"authMethod":"password","password":"hunter2"}]}"#;
        assert!(parse(base).is_err());
        assert!(
            parse(r#"{"format":"other","version":1,"exportedAt":0,"folders":[],"connections":[]}"#)
                .is_err()
        );
        assert!(parse(r#"{"format":"nightprowl-connections","version":9,"exportedAt":0,"folders":[],"connections":[]}"#).is_err());
    }

    #[test]
    fn invalid_connection_rolls_back_whole_import() {
        let json = r#"{"format":"nightprowl-connections","version":1,"exportedAt":0,
            "folders":[{"id":"f1","name":"A"}],
            "connections":[{"name":"","protocol":"ssh","host":"h","port":22,"authMethod":"agent"}]}"#;
        let db = Db::open_in_memory().unwrap();
        let mut conn = db.lock().unwrap();
        {
            let tx = conn.transaction().unwrap();
            assert!(import(&tx, parse(json).unwrap()).is_err());
        }
        assert!(repo::list_folders(&conn).unwrap().is_empty());
    }

    #[test]
    fn folder_cycles_are_broken() {
        let json = r#"{"format":"nightprowl-connections","version":1,"exportedAt":0,
            "folders":[{"id":"a","parentId":"b","name":"A"},{"id":"b","parentId":"a","name":"B"}],
            "connections":[]}"#;
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let s = import(&conn, parse(json).unwrap()).unwrap();
        assert_eq!(s.folders, 2);
    }

    #[test]
    fn counts_legacy_connections() {
        let json = r#"{"format":"nightprowl-connections","version":1,"exportedAt":0,"folders":[],
            "connections":[
              {"name":"old","protocol":"ssh","host":"h","port":22,"authMethod":"agent","cryptoProfile":"legacy"},
              {"name":"vnc","protocol":"vnc","host":"h","port":5900,"authMethod":"password","cryptoProfile":"legacy"},
              {"name":"rdp","protocol":"rdp","host":"h","port":3389,"authMethod":"password","cryptoProfile":"legacy"},
              {"name":"new","protocol":"ssh","host":"h","port":22,"authMethod":"agent"}]}"#;
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let s = import(&conn, parse(json).unwrap()).unwrap();
        assert_eq!((s.connections, s.legacy), (4, 2));
    }

    #[test]
    fn the_saved_order_survives_export_and_import() {
        let names = |conn: &SqliteConn, grouped: bool| -> Vec<String> {
            repo::list_connections(conn)
                .unwrap()
                .into_iter()
                .filter(|c| c.folder_id.is_some() == grouped)
                .map(|c| c.name)
                .collect()
        };
        let src = Db::open_in_memory().unwrap();
        let conn = src.lock().unwrap();
        let folder = repo::insert_folder(
            &conn,
            FolderInput {
                name: "Prod".into(),
                parent_id: None,
            },
        )
        .unwrap();
        for (name, grouped) in [("c", false), ("z", true), ("a", false), ("y", true)] {
            let mut input = ssh_input();
            input.name = name.into();
            input.folder_id = grouped.then(|| folder.id.clone());
            repo::insert_connection(&conn, &new_id(), input, None).unwrap();
        }
        let json = serde_json::to_string(&export(&conn).unwrap()).unwrap();

        // Imported connections go after the ones already there.
        let dst = Db::open_in_memory().unwrap();
        let conn = dst.lock().unwrap();
        let mut input = ssh_input();
        input.name = "mine".into();
        repo::insert_connection(&conn, &new_id(), input, None).unwrap();
        import(&conn, parse(&json).unwrap()).unwrap();
        assert_eq!(names(&conn, false), ["mine", "c", "a"]);
        assert_eq!(names(&conn, true), ["z", "y"]);
    }

    #[test]
    fn x11_forwarding_is_turned_off_on_import() {
        let json = r#"{"format":"nightprowl-connections","version":1,"exportedAt":0,"folders":[],
            "connections":[
              {"name":"x","protocol":"ssh","host":"h","port":22,"authMethod":"agent","x11Forwarding":true},
              {"name":"y","protocol":"ssh","host":"h","port":22,"authMethod":"agent"}]}"#;
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let s = import(&conn, parse(json).unwrap()).unwrap();
        assert_eq!((s.connections, s.x11_disabled), (2, 1));
        assert!(
            repo::list_connections(&conn)
                .unwrap()
                .iter()
                .all(|c| !c.x11_forwarding)
        );
    }

    #[test]
    fn port_forwards_are_turned_off_on_import() {
        let json = r#"{"format":"nightprowl-connections","version":1,"exportedAt":0,"folders":[],
            "connections":[
              {"name":"f","protocol":"ssh","host":"h","port":22,"authMethod":"agent","portForwards":[
                {"kind":"local","bindPort":8080,"targetHost":"db","targetPort":5432},
                {"kind":"dynamic","bindAddress":"0.0.0.0","bindPort":1080,"enabled":false}]},
              {"name":"off","protocol":"ssh","host":"h","port":22,"authMethod":"agent","portForwards":[
                {"kind":"remote","bindPort":0,"targetHost":"localhost","targetPort":80,"enabled":false}]}]}"#;
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let s = import(&conn, parse(json).unwrap()).unwrap();
        assert_eq!((s.connections, s.forwards_disabled), (2, 1));
        let all = repo::list_connections(&conn).unwrap();
        let forwards: Vec<_> = all.iter().flat_map(|c| &c.port_forwards).collect();
        assert_eq!(forwards.len(), 3);
        assert!(forwards.iter().all(|f| !f.enabled));
        // A forward with a field nobody knows is refused, like any unknown field.
        let bad = json.replace(r#""bindPort":8080"#, r#""bindPort":8080,"command":"x""#);
        assert!(parse(&bad).is_err());
    }

    #[test]
    fn shared_clipboard_is_turned_off_on_import() {
        let json = r#"{"format":"nightprowl-connections","version":1,"exportedAt":0,"folders":[],
            "connections":[
              {"name":"r","protocol":"rdp","host":"h","port":3389,"authMethod":"password","sharedClipboard":true},
              {"name":"v","protocol":"vnc","host":"h","port":5900,"authMethod":"password","sharedClipboard":true},
              {"name":"s","protocol":"ssh","host":"h","port":22,"authMethod":"agent"}]}"#;
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let s = import(&conn, parse(json).unwrap()).unwrap();
        assert_eq!((s.connections, s.clipboard_disabled), (3, 2));
        assert!(
            repo::list_connections(&conn)
                .unwrap()
                .iter()
                .all(|c| !c.shared_clipboard)
        );
    }

    #[test]
    fn jump_hosts_survive_export_and_import() {
        let src = Db::open_in_memory().unwrap();
        let json = {
            let conn = src.lock().unwrap();
            let mut bastion = ssh_input();
            bastion.name = "bastion".into();
            let bastion = repo::insert_connection(&conn, &new_id(), bastion, None).unwrap();
            let mut target = ssh_input();
            target.name = "target".into();
            target.jump_host_id = Some(bastion.id);
            repo::insert_connection(&conn, &new_id(), target, None).unwrap();
            serde_json::to_string(&export(&conn).unwrap()).unwrap()
        };
        let dst = Db::open_in_memory().unwrap();
        let conn = dst.lock().unwrap();
        import(&conn, parse(&json).unwrap()).unwrap();
        let all = repo::list_connections(&conn).unwrap();
        let bastion = all.iter().find(|c| c.name == "bastion").unwrap();
        let target = all.iter().find(|c| c.name == "target").unwrap();
        assert_eq!(target.jump_host_id.as_deref(), Some(bastion.id.as_str()));
        assert_eq!(bastion.jump_host_id, None);

        // A dangling or looping reference is dropped, not fatal.
        let json = r#"{"format":"nightprowl-connections","version":1,"exportedAt":0,"folders":[],
            "connections":[
              {"id":"a","name":"a","protocol":"ssh","host":"h","port":22,"authMethod":"agent","jumpHostId":"b"},
              {"id":"b","name":"b","protocol":"ssh","host":"h","port":22,"authMethod":"agent","jumpHostId":"a"},
              {"id":"c","name":"c","protocol":"ssh","host":"h","port":22,"authMethod":"agent","jumpHostId":"zz"}]}"#;
        let s = import(&conn, parse(json).unwrap()).unwrap();
        assert_eq!(s.connections, 3);
        let linked = repo::list_connections(&conn)
            .unwrap()
            .iter()
            .filter(|c| ["a", "b", "c"].contains(&c.name.as_str()) && c.jump_host_id.is_some())
            .count();
        assert_eq!(linked, 1);
    }
}
