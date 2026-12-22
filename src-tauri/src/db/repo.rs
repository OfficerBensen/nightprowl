//! Folder and connection queries. Every function takes a plain `rusqlite::Connection`,
//! so callers can run several of them inside one transaction.

use std::collections::HashMap;

use rusqlite::{Connection as SqliteConn, OptionalExtension, Row, params};

use super::models::{
    AuthMethod, Connection, ConnectionInput, CryptoProfile, DesktopScaling, Folder, FolderInput,
    ForwardKind, MAX_JUMP_HOSTS, PortForward, Protocol, SerialFlowControl, SerialParity,
    SerialSettings, normalize_name,
};
use super::{new_id, now};
use crate::error::{AppError, AppResult};

// ---------- folders ----------

fn folder_from_row(row: &Row<'_>) -> rusqlite::Result<Folder> {
    Ok(Folder {
        id: row.get("id")?,
        parent_id: row.get("parent_id")?,
        name: row.get("name")?,
        created_at: row.get("created_at")?,
    })
}

pub fn list_folders(conn: &SqliteConn) -> AppResult<Vec<Folder>> {
    let mut stmt = conn.prepare(
        "SELECT id, parent_id, name, created_at FROM folders ORDER BY name COLLATE NOCASE",
    )?;
    let rows = stmt.query_map([], folder_from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn get_folder(conn: &SqliteConn, id: &str) -> AppResult<Folder> {
    conn.query_row(
        "SELECT id, parent_id, name, created_at FROM folders WHERE id = ?1",
        [id],
        folder_from_row,
    )
    .optional()?
    .ok_or_else(|| AppError::NotFound(format!("folder {id}")))
}

fn normalize_parent(parent_id: Option<String>) -> Option<String> {
    parent_id
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty())
}

pub fn insert_folder(conn: &SqliteConn, input: FolderInput) -> AppResult<Folder> {
    insert_folder_with_id(conn, &new_id(), input)
}

pub(crate) fn insert_folder_with_id(
    conn: &SqliteConn,
    id: &str,
    input: FolderInput,
) -> AppResult<Folder> {
    let name = normalize_name(&input.name, "folder")?;
    let parent_id = normalize_parent(input.parent_id);
    if let Some(parent) = &parent_id {
        get_folder(conn, parent)?;
    }
    conn.execute(
        "INSERT INTO folders (id, parent_id, name, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![id, parent_id, name, now()],
    )?;
    get_folder(conn, id)
}

pub fn update_folder(conn: &SqliteConn, id: &str, input: FolderInput) -> AppResult<Folder> {
    get_folder(conn, id)?;
    let name = normalize_name(&input.name, "folder")?;
    let parent_id = normalize_parent(input.parent_id);

    // Walk up from the new parent; reaching `id` means the move would create a cycle.
    let mut cursor = parent_id.clone();
    while let Some(current) = cursor {
        if current == id {
            return Err(AppError::InvalidInput(
                "a folder cannot be moved into itself or one of its subfolders".into(),
            ));
        }
        cursor = get_folder(conn, &current)?.parent_id;
    }

    conn.execute(
        "UPDATE folders SET name = ?2, parent_id = ?3 WHERE id = ?1",
        params![id, name, parent_id],
    )?;
    get_folder(conn, id)
}

/// Deletes a folder. Its subfolders and connections move up to the folder's parent; the
/// connections go after the ones already there, in the order they had.
pub fn delete_folder(conn: &SqliteConn, id: &str) -> AppResult<()> {
    let folder = get_folder(conn, id)?;
    conn.execute(
        "UPDATE folders SET parent_id = ?2 WHERE parent_id = ?1",
        params![id, folder.parent_id],
    )?;
    conn.execute(
        "UPDATE connections SET folder_id = ?2, position = position + ?3 WHERE folder_id = ?1",
        params![
            id,
            folder.parent_id,
            end_position(conn, folder.parent_id.as_deref())?
        ],
    )?;
    conn.execute("DELETE FROM folders WHERE id = ?1", [id])?;
    Ok(())
}

// ---------- connections ----------

const CONNECTION_COLUMNS: &str = "id, name, protocol, host, port, username, auth_method, \
     key_path, folder_id, notes, crypto_profile, x11_forwarding, shared_clipboard, desktop_scaling, jump_host_id, \
     serial_baud_rate, serial_data_bits, serial_parity, serial_stop_bits, serial_flow_control, \
     secret_ref, created_at, updated_at";

fn connection_from_row(row: &Row<'_>) -> rusqlite::Result<(Connection, Option<String>)> {
    let protocol: String = row.get("protocol")?;
    let auth: String = row.get("auth_method")?;
    let profile: String = row.get("crypto_profile")?;
    let scaling: String = row.get("desktop_scaling")?;
    let parity: String = row.get("serial_parity")?;
    let flow_control: String = row.get("serial_flow_control")?;
    let secret_ref: Option<String> = row.get("secret_ref")?;
    let to_sql_err = |e: AppError| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    };
    Ok((
        Connection {
            id: row.get("id")?,
            name: row.get("name")?,
            protocol: Protocol::parse(&protocol).map_err(to_sql_err)?,
            host: row.get("host")?,
            port: row.get("port")?,
            username: row.get("username")?,
            auth_method: AuthMethod::parse(&auth).map_err(to_sql_err)?,
            key_path: row.get("key_path")?,
            folder_id: row.get("folder_id")?,
            tags: Vec::new(),
            notes: row.get("notes")?,
            crypto_profile: CryptoProfile::parse(&profile).map_err(to_sql_err)?,
            x11_forwarding: row.get("x11_forwarding")?,
            shared_clipboard: row.get("shared_clipboard")?,
            desktop_scaling: DesktopScaling::parse(&scaling).map_err(to_sql_err)?,
            jump_host_id: row.get("jump_host_id")?,
            port_forwards: Vec::new(),
            serial: SerialSettings {
                baud_rate: row.get("serial_baud_rate")?,
                data_bits: row.get("serial_data_bits")?,
                parity: SerialParity::parse(&parity).map_err(to_sql_err)?,
                stop_bits: row.get("serial_stop_bits")?,
                flow_control: SerialFlowControl::parse(&flow_control).map_err(to_sql_err)?,
            },
            has_secret: secret_ref.is_some(),
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        },
        secret_ref,
    ))
}

fn tags_by_connection(conn: &SqliteConn) -> AppResult<HashMap<String, Vec<String>>> {
    let mut stmt =
        conn.prepare("SELECT connection_id, tag FROM connection_tags ORDER BY tag COLLATE NOCASE")?;
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (id, tag) = row?;
        map.entry(id).or_default().push(tag);
    }
    Ok(map)
}

const FORWARD_COLUMNS: &str =
    "connection_id, kind, bind_address, bind_port, target_host, target_port, enabled";

fn forward_from_row(row: &Row<'_>) -> rusqlite::Result<(String, PortForward)> {
    let kind: String = row.get("kind")?;
    let kind = ForwardKind::parse(&kind).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok((
        row.get("connection_id")?,
        PortForward {
            kind,
            bind_address: row.get("bind_address")?,
            bind_port: row.get("bind_port")?,
            target_host: row.get("target_host")?,
            target_port: row.get("target_port")?,
            enabled: row.get("enabled")?,
        },
    ))
}

/// Port forwards, in their saved order, of one connection or (`None`) of all of them.
fn forwards_by_connection(
    conn: &SqliteConn,
    id: Option<&str>,
) -> AppResult<HashMap<String, Vec<PortForward>>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {FORWARD_COLUMNS} FROM port_forwards \
         WHERE ?1 IS NULL OR connection_id = ?1 ORDER BY connection_id, position"
    ))?;
    let mut map: HashMap<String, Vec<PortForward>> = HashMap::new();
    for row in stmt.query_map([id], forward_from_row)? {
        let (id, f) = row?;
        map.entry(id).or_default().push(f);
    }
    Ok(map)
}

fn write_forwards(conn: &SqliteConn, id: &str, forwards: &[PortForward]) -> AppResult<()> {
    conn.execute("DELETE FROM port_forwards WHERE connection_id = ?1", [id])?;
    let mut stmt = conn.prepare(&format!(
        "INSERT INTO port_forwards (position, {FORWARD_COLUMNS}) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"
    ))?;
    for (position, f) in forwards.iter().enumerate() {
        stmt.execute(params![
            i64::try_from(position).unwrap_or(i64::MAX),
            id,
            f.kind.as_str(),
            f.bind_address,
            f.bind_port,
            f.target_host,
            f.target_port,
            f.enabled,
        ])?;
    }
    Ok(())
}

/// The position after the last connection of a folder (`None`: of the ungrouped ones).
fn end_position(conn: &SqliteConn, folder_id: Option<&str>) -> AppResult<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(MAX(position) + 1, 0) FROM connections WHERE folder_id IS ?1",
        [folder_id],
        |r| r.get(0),
    )?)
}

/// Every connection. Those of one folder come in their saved order; the folders themselves
/// are interleaved, so callers group by folder or sort by name.
pub fn list_connections(conn: &SqliteConn) -> AppResult<Vec<Connection>> {
    let mut tags = tags_by_connection(conn)?;
    let mut forwards = forwards_by_connection(conn, None)?;
    let mut stmt = conn.prepare(&format!(
        "SELECT {CONNECTION_COLUMNS} FROM connections ORDER BY position, name COLLATE NOCASE"
    ))?;
    let rows = stmt.query_map([], connection_from_row)?;
    let mut out = Vec::new();
    for row in rows {
        let (mut c, _) = row?;
        c.tags = tags.remove(&c.id).unwrap_or_default();
        c.port_forwards = forwards.remove(&c.id).unwrap_or_default();
        out.push(c);
    }
    Ok(out)
}

/// Returns the connection and its keyring reference (backend-only).
pub fn get_connection_with_ref(
    conn: &SqliteConn,
    id: &str,
) -> AppResult<(Connection, Option<String>)> {
    let (mut c, secret_ref) = conn
        .query_row(
            &format!("SELECT {CONNECTION_COLUMNS} FROM connections WHERE id = ?1"),
            [id],
            connection_from_row,
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("connection {id}")))?;
    let mut stmt = conn.prepare(
        "SELECT tag FROM connection_tags WHERE connection_id = ?1 ORDER BY tag COLLATE NOCASE",
    )?;
    c.tags = stmt
        .query_map([id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    c.port_forwards = forwards_by_connection(conn, Some(id))?
        .remove(id)
        .unwrap_or_default();
    Ok((c, secret_ref))
}

pub fn get_connection(conn: &SqliteConn, id: &str) -> AppResult<Connection> {
    Ok(get_connection_with_ref(conn, id)?.0)
}

fn check_folder(conn: &SqliteConn, folder_id: Option<&str>) -> AppResult<()> {
    if let Some(f) = folder_id {
        get_folder(conn, f)
            .map_err(|_| AppError::InvalidInput(format!("folder {f} does not exist")))?;
    }
    Ok(())
}

/// The jump hosts in front of a connection, outermost (the one dialled directly) first, each
/// with its keyring reference. Fails if one is missing or not SSH, if the chain loops, or if
/// it is longer than `MAX_JUMP_HOSTS`.
pub fn jump_chain(
    conn: &SqliteConn,
    connection: &Connection,
) -> AppResult<Vec<(Connection, Option<String>)>> {
    let mut chain: Vec<(Connection, Option<String>)> = Vec::new();
    let mut next = connection.jump_host_id.clone();
    while let Some(id) = next {
        if id == connection.id || chain.iter().any(|(c, _)| c.id == id) {
            return Err(AppError::InvalidInput(format!(
                "the jump hosts of '{}' go round in a loop",
                connection.name
            )));
        }
        if chain.len() == MAX_JUMP_HOSTS {
            return Err(AppError::InvalidInput(format!(
                "'{}' has more than {MAX_JUMP_HOSTS} jump hosts",
                connection.name
            )));
        }
        let (hop, secret_ref) = get_connection_with_ref(conn, &id)
            .map_err(|_| AppError::InvalidInput("the jump host no longer exists".into()))?;
        if !matches!(hop.protocol, Protocol::Ssh | Protocol::Sftp) {
            return Err(AppError::InvalidInput(format!(
                "jump host '{}' is not an SSH connection",
                hop.name
            )));
        }
        next = hop.jump_host_id.clone();
        chain.push((hop, secret_ref));
    }
    chain.reverse();
    Ok(chain)
}

/// Checks that `input`'s jump host can be used by the connection `id`.
fn check_jump_host(conn: &SqliteConn, id: &str, input: &ConnectionInput) -> AppResult<()> {
    if input.jump_host_id.is_none() {
        return Ok(());
    }
    let probe = Connection {
        id: id.to_owned(),
        name: input.name.clone(),
        protocol: input.protocol,
        host: input.host.clone(),
        port: input.port,
        username: input.username.clone(),
        auth_method: input.auth_method,
        key_path: None,
        folder_id: None,
        tags: Vec::new(),
        notes: String::new(),
        crypto_profile: input.crypto_profile,
        x11_forwarding: false,
        shared_clipboard: false,
        desktop_scaling: input.desktop_scaling,
        jump_host_id: input.jump_host_id.clone(),
        port_forwards: Vec::new(),
        serial: input.serial,
        has_secret: false,
        created_at: 0,
        updated_at: 0,
    };
    jump_chain(conn, &probe).map(|_| ())
}

/// Sets or clears a connection's jump host (import links them after inserting them all).
pub fn set_jump_host(conn: &SqliteConn, id: &str, jump_host_id: Option<&str>) -> AppResult<()> {
    let mut input = ConnectionInput::from(&get_connection(conn, id)?);
    input.jump_host_id = jump_host_id.map(str::to_owned);
    let input = input.normalize()?;
    check_jump_host(conn, id, &input)?;
    conn.execute(
        "UPDATE connections SET jump_host_id = ?2 WHERE id = ?1",
        params![id, input.jump_host_id],
    )?;
    Ok(())
}

fn write_tags(conn: &SqliteConn, id: &str, tags: &[String]) -> AppResult<()> {
    conn.execute("DELETE FROM connection_tags WHERE connection_id = ?1", [id])?;
    let mut stmt =
        conn.prepare("INSERT INTO connection_tags (connection_id, tag) VALUES (?1, ?2)")?;
    for tag in tags {
        stmt.execute(params![id, tag])?;
    }
    Ok(())
}

/// Moves a connection into a folder (`None`: Ungrouped), before the connection `before_id`
/// or, without one, to the end. Touches nothing but folders and positions. Run inside a
/// transaction.
pub fn move_connection(
    conn: &SqliteConn,
    id: &str,
    folder_id: Option<&str>,
    before_id: Option<&str>,
) -> AppResult<()> {
    get_connection(conn, id)?;
    check_folder(conn, folder_id)?;
    let mut order: Vec<String> = conn
        .prepare(
            "SELECT id FROM connections WHERE folder_id IS ?1 AND id <> ?2 \
             ORDER BY position, name COLLATE NOCASE",
        )?
        .query_map(params![folder_id, id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let at = match before_id {
        None => order.len(),
        Some(before) => order.iter().position(|x| x == before).ok_or_else(|| {
            AppError::InvalidInput("the connection to place it before is not in that folder".into())
        })?,
    };
    order.insert(at, id.to_owned());
    let mut stmt =
        conn.prepare("UPDATE connections SET folder_id = ?2, position = ?3 WHERE id = ?1")?;
    for (position, id) in order.iter().enumerate() {
        stmt.execute(params![
            id,
            folder_id,
            i64::try_from(position).unwrap_or(i64::MAX)
        ])?;
    }
    Ok(())
}

/// Puts a connection directly after another one, in that one's folder.
pub fn move_connection_after(conn: &SqliteConn, id: &str, after: &Connection) -> AppResult<()> {
    let folder_id = after.folder_id.as_deref();
    let next: Option<String> = conn
        .prepare(
            "SELECT id FROM connections WHERE folder_id IS ?1 AND id <> ?2 \
             ORDER BY position, name COLLATE NOCASE",
        )?
        .query_map(params![folder_id, id], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .skip_while(|x| *x != after.id)
        .nth(1);
    move_connection(conn, id, folder_id, next.as_deref())
}

/// Inserts a connection at the end of its folder. `input` is normalized here; `secret_ref` is the keyring account
/// if a secret is (about to be) stored for it.
pub fn insert_connection(
    conn: &SqliteConn,
    id: &str,
    input: ConnectionInput,
    secret_ref: Option<&str>,
) -> AppResult<Connection> {
    let input = input.normalize()?;
    check_folder(conn, input.folder_id.as_deref())?;
    check_jump_host(conn, id, &input)?;
    let ts = now();
    conn.execute(
        &format!(
            "INSERT INTO connections ({CONNECTION_COLUMNS}, position) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?22, ?23)"
        ),
        params![
            id,
            input.name,
            input.protocol.as_str(),
            input.host,
            input.port,
            input.username,
            input.auth_method.as_str(),
            input.key_path,
            input.folder_id,
            input.notes,
            input.crypto_profile.as_str(),
            input.x11_forwarding,
            input.shared_clipboard,
            input.desktop_scaling.as_str(),
            input.jump_host_id,
            input.serial.baud_rate,
            input.serial.data_bits,
            input.serial.parity.as_str(),
            input.serial.stop_bits,
            input.serial.flow_control.as_str(),
            secret_ref,
            ts,
            end_position(conn, input.folder_id.as_deref())?,
        ],
    )?;
    write_tags(conn, id, &input.tags)?;
    write_forwards(conn, id, &input.port_forwards)?;
    get_connection(conn, id)
}

/// Saves an edited connection. It keeps its place, or goes to the end of its new folder.
pub fn update_connection(
    conn: &SqliteConn,
    id: &str,
    input: ConnectionInput,
    secret_ref: Option<&str>,
) -> AppResult<Connection> {
    let input = input.normalize()?;
    check_folder(conn, input.folder_id.as_deref())?;
    check_jump_host(conn, id, &input)?;
    let changed = conn.execute(
        "UPDATE connections SET name = ?2, protocol = ?3, host = ?4, port = ?5, username = ?6, \
         auth_method = ?7, key_path = ?8, folder_id = ?9, notes = ?10, crypto_profile = ?11, \
         x11_forwarding = ?12, shared_clipboard = ?13, desktop_scaling = ?14, jump_host_id = ?15, \
         secret_ref = ?16, updated_at = ?17, \
         position = CASE WHEN folder_id IS ?9 THEN position ELSE ?18 END, \
         serial_baud_rate = ?19, serial_data_bits = ?20, serial_parity = ?21, \
         serial_stop_bits = ?22, serial_flow_control = ?23 WHERE id = ?1",
        params![
            id,
            input.name,
            input.protocol.as_str(),
            input.host,
            input.port,
            input.username,
            input.auth_method.as_str(),
            input.key_path,
            input.folder_id,
            input.notes,
            input.crypto_profile.as_str(),
            input.x11_forwarding,
            input.shared_clipboard,
            input.desktop_scaling.as_str(),
            input.jump_host_id,
            secret_ref,
            now(),
            end_position(conn, input.folder_id.as_deref())?,
            input.serial.baud_rate,
            input.serial.data_bits,
            input.serial.parity.as_str(),
            input.serial.stop_bits,
            input.serial.flow_control.as_str(),
        ],
    )?;
    if changed == 0 {
        return Err(AppError::NotFound(format!("connection {id}")));
    }
    // No longer SSH: connections that went through it connect directly.
    if !matches!(input.protocol, Protocol::Ssh | Protocol::Sftp) {
        conn.execute(
            "UPDATE connections SET jump_host_id = NULL WHERE jump_host_id = ?1",
            [id],
        )?;
    }
    write_tags(conn, id, &input.tags)?;
    write_forwards(conn, id, &input.port_forwards)?;
    get_connection(conn, id)
}

pub fn delete_connection(conn: &SqliteConn, id: &str) -> AppResult<()> {
    if conn.execute("DELETE FROM connections WHERE id = ?1", [id])? == 0 {
        return Err(AppError::NotFound(format!("connection {id}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::db::models::tests::ssh_input;

    fn folder(conn: &SqliteConn, name: &str, parent: Option<&str>) -> Folder {
        insert_folder(
            conn,
            FolderInput {
                name: name.into(),
                parent_id: parent.map(Into::into),
            },
        )
        .unwrap()
    }

    #[test]
    fn terminal_protocols_round_trip() {
        use crate::db::models::tests::terminal_input;
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let mut input = terminal_input(Protocol::Serial, "COM3", 0);
        input.serial = SerialSettings {
            baud_rate: 115_200,
            data_bits: 7,
            parity: SerialParity::Odd,
            stop_bits: 2,
            flow_control: SerialFlowControl::XonXoff,
        };
        let c = insert_connection(&conn, &new_id(), input.clone(), None).unwrap();
        assert_eq!(
            (c.host.as_str(), c.port, c.serial),
            ("COM3", 0, input.serial)
        );

        input.serial.baud_rate = 38_400;
        let c = update_connection(&conn, &c.id, input, None).unwrap();
        assert_eq!(c.serial.baud_rate, 38_400);
        assert_eq!(c.serial.flow_control, SerialFlowControl::XonXoff);

        // The same connection turned into another kind drops the line settings.
        let wsl = terminal_input(Protocol::Wsl, "", 0);
        let c = update_connection(&conn, &c.id, wsl, None).unwrap();
        assert_eq!((c.host.as_str(), c.serial), ("", SerialSettings::default()));
        let telnet = terminal_input(Protocol::Telnet, "sw1", 23);
        insert_connection(&conn, &new_id(), telnet, None).unwrap();
        let shell = terminal_input(Protocol::Shell, "pwsh", 0);
        let c = insert_connection(&conn, &new_id(), shell, None).unwrap();
        assert_eq!((c.protocol, c.host.as_str()), (Protocol::Shell, "pwsh"));
        assert_eq!(list_connections(&conn).unwrap().len(), 3);
    }

    fn named(conn: &SqliteConn, name: &str, jump: Option<&str>) -> AppResult<Connection> {
        let mut input = ssh_input();
        input.name = name.into();
        input.jump_host_id = jump.map(Into::into);
        insert_connection(conn, &new_id(), input, None)
    }

    #[test]
    fn jump_chains_are_checked() {
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let bastion = named(&conn, "bastion", None).unwrap();
        let inner = named(&conn, "inner", Some(&bastion.id)).unwrap();
        let target = named(&conn, "target", Some(&inner.id)).unwrap();
        let chain: Vec<String> = jump_chain(&conn, &target)
            .unwrap()
            .into_iter()
            .map(|(c, _)| c.name)
            .collect();
        assert_eq!(chain, ["bastion", "inner"]);

        // A loop is refused, on update and through set_jump_host.
        let mut input = ConnectionInput::from(&bastion);
        input.jump_host_id = Some(target.id.clone());
        assert!(update_connection(&conn, &bastion.id, input, None).is_err());
        assert!(set_jump_host(&conn, &bastion.id, Some(&bastion.id)).is_err());
        assert!(named(&conn, "ghost", Some("missing")).is_err());

        // VNC can be tunnelled through one, but cannot be one.
        let mut vnc = ssh_input();
        vnc.protocol = Protocol::Vnc;
        vnc.port = 5900;
        vnc.jump_host_id = Some(inner.id.clone());
        let vnc = insert_connection(&conn, &new_id(), vnc, None).unwrap();
        let chain: Vec<String> = jump_chain(&conn, &vnc)
            .unwrap()
            .into_iter()
            .map(|(c, _)| c.name)
            .collect();
        assert_eq!(chain, ["bastion", "inner"]);
        assert!(named(&conn, "via-vnc", Some(&vnc.id)).is_err());

        // RDP connections never have one, and cannot be one.
        let mut rdp = ssh_input();
        rdp.protocol = Protocol::Rdp;
        rdp.port = 3389;
        rdp.auth_method = AuthMethod::Password;
        rdp.jump_host_id = Some(bastion.id.clone());
        let rdp = insert_connection(&conn, &new_id(), rdp, None).unwrap();
        assert_eq!(rdp.jump_host_id, None);
        assert!(named(&conn, "via-rdp", Some(&rdp.id)).is_err());

        // A jump host that stops being SSH, or is deleted, is let go.
        let mut input = ConnectionInput::from(&inner);
        input.protocol = Protocol::Vnc;
        input.port = 5900;
        input.auth_method = AuthMethod::Password;
        update_connection(&conn, &inner.id, input, None).unwrap();
        assert_eq!(
            get_connection(&conn, &target.id).unwrap().jump_host_id,
            None
        );
        set_jump_host(&conn, &target.id, Some(&bastion.id)).unwrap();
        delete_connection(&conn, &bastion.id).unwrap();
        assert_eq!(
            get_connection(&conn, &target.id).unwrap().jump_host_id,
            None
        );
    }

    #[test]
    fn connection_crud_round_trip() {
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let f = folder(&conn, "Prod", None);

        let mut input = ssh_input();
        input.folder_id = Some(f.id.clone());
        let id = new_id();
        let c = insert_connection(&conn, &id, input.clone(), Some("ref")).unwrap();
        assert_eq!(c.name, "web-1");
        assert!(c.has_secret);
        assert_eq!(c.tags, vec!["eu".to_string(), "Prod".to_string()]);
        assert_eq!(list_connections(&conn).unwrap(), vec![c.clone()]);

        input.name = "web-2".into();
        input.tags = vec!["staging".into()];
        let u = update_connection(&conn, &id, input, None).unwrap();
        assert_eq!(u.name, "web-2");
        assert_eq!(u.tags, vec!["staging".to_string()]);
        assert!(!u.has_secret);

        delete_connection(&conn, &id).unwrap();
        assert!(matches!(
            get_connection(&conn, &id),
            Err(AppError::NotFound(_))
        ));
        let tag_rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM connection_tags", [], |r| r.get(0))
            .unwrap();
        assert_eq!(tag_rows, 0);
    }

    #[test]
    fn port_forwards_round_trip_in_order() {
        use crate::db::models::tests::forward;
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let mut input = ssh_input();
        input.port_forwards = vec![
            forward(ForwardKind::Remote, "", 0, "localhost:3000"),
            forward(ForwardKind::Local, "", 8080, "db:5432"),
            forward(ForwardKind::Dynamic, "", 1080, ""),
        ];
        input.port_forwards[1].enabled = false;
        let id = new_id();
        let c = insert_connection(&conn, &id, input.clone(), None).unwrap();
        let kinds: Vec<_> = c.port_forwards.iter().map(|f| f.kind).collect();
        assert_eq!(
            kinds,
            [
                ForwardKind::Remote,
                ForwardKind::Local,
                ForwardKind::Dynamic
            ]
        );
        assert!(!c.port_forwards[1].enabled);
        assert_eq!(
            list_connections(&conn).unwrap()[0].port_forwards,
            c.port_forwards
        );

        input.port_forwards.truncate(1);
        let u = update_connection(&conn, &id, input, None).unwrap();
        assert_eq!(u.port_forwards.len(), 1);

        delete_connection(&conn, &id).unwrap();
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM port_forwards", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0);
    }

    /// Adds an SSH connection to a folder and returns its id.
    fn add(conn: &SqliteConn, name: &str, folder: Option<&Folder>) -> String {
        let mut input = ssh_input();
        input.name = name.into();
        input.folder_id = folder.map(|f| f.id.clone());
        insert_connection(conn, &new_id(), input, None).unwrap().id
    }

    /// The names in a folder, in their saved order.
    fn names(conn: &SqliteConn, folder: Option<&Folder>) -> Vec<String> {
        list_connections(conn)
            .unwrap()
            .into_iter()
            .filter(|c| c.folder_id.as_deref() == folder.map(|f| f.id.as_str()))
            .map(|c| c.name)
            .collect()
    }

    #[test]
    fn moves_within_and_between_folders() {
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let f = folder(&conn, "Prod", None);
        let c = add(&conn, "c", None);
        let a = add(&conn, "a", None);
        let b = add(&conn, "b", None);
        let x = add(&conn, "x", Some(&f));
        // New connections go to the end, not to their alphabetical place.
        assert_eq!(names(&conn, None), ["c", "a", "b"]);

        // Within a folder: up, down, to the end.
        move_connection(&conn, &b, None, Some(&c)).unwrap();
        assert_eq!(names(&conn, None), ["b", "c", "a"]);
        move_connection(&conn, &b, None, Some(&a)).unwrap();
        assert_eq!(names(&conn, None), ["c", "b", "a"]);
        move_connection(&conn, &c, None, None).unwrap();
        assert_eq!(names(&conn, None), ["b", "a", "c"]);

        // Into a folder, before one there and at its end.
        move_connection(&conn, &a, Some(&f.id), Some(&x)).unwrap();
        move_connection(&conn, &c, Some(&f.id), None).unwrap();
        assert_eq!(names(&conn, Some(&f)), ["a", "x", "c"]);
        assert_eq!(names(&conn, None), ["b"]);

        // Out to Ungrouped.
        move_connection(&conn, &x, None, Some(&b)).unwrap();
        assert_eq!(names(&conn, None), ["x", "b"]);
        assert_eq!(names(&conn, Some(&f)), ["a", "c"]);
    }

    #[test]
    fn a_move_changes_nothing_else() {
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let f = folder(&conn, "Prod", None);
        let id = new_id();
        let before = insert_connection(&conn, &id, ssh_input(), Some("ref")).unwrap();
        move_connection(&conn, &id, Some(&f.id), None).unwrap();
        let (after, secret_ref) = get_connection_with_ref(&conn, &id).unwrap();
        assert_eq!(secret_ref.as_deref(), Some("ref"));
        let expected = Connection {
            folder_id: Some(f.id),
            ..before
        };
        assert_eq!(after, expected);
    }

    #[test]
    fn invalid_moves_are_refused_and_change_nothing() {
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let f = folder(&conn, "Prod", None);
        let a = add(&conn, "a", None);
        let b = add(&conn, "b", None);
        let x = add(&conn, "x", Some(&f));
        assert!(matches!(
            move_connection(&conn, "nope", None, None),
            Err(AppError::NotFound(_))
        ));
        for (folder, before) in [
            (Some("nope"), None),
            (None, Some("nope")),
            (None, Some(x.as_str())), // in another folder
            (None, Some(b.as_str())), // itself
        ] {
            assert!(matches!(
                move_connection(&conn, &b, folder, before),
                Err(AppError::InvalidInput(_))
            ));
        }
        assert_eq!(names(&conn, None), ["a", "b"]);
        assert_eq!(names(&conn, Some(&f)), ["x"]);
        move_connection(&conn, &b, None, Some(&a)).unwrap();
        assert_eq!(names(&conn, None), ["b", "a"]);
    }

    #[test]
    fn editing_keeps_the_place_unless_the_folder_changes() {
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let f = folder(&conn, "Prod", None);
        add(&conn, "x", Some(&f));
        let a = add(&conn, "a", None);
        add(&conn, "b", None);
        let mut input = ConnectionInput::from(&get_connection(&conn, &a).unwrap());
        input.name = "z".into();
        update_connection(&conn, &a, input.clone(), None).unwrap();
        assert_eq!(names(&conn, None), ["z", "b"]);
        input.folder_id = Some(f.id.clone());
        update_connection(&conn, &a, input, None).unwrap();
        assert_eq!(names(&conn, Some(&f)), ["x", "z"]);
    }

    #[test]
    fn deleting_a_folder_puts_its_connections_last_in_their_order() {
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let f = folder(&conn, "Prod", None);
        add(&conn, "z", Some(&f));
        add(&conn, "y", Some(&f));
        add(&conn, "b", None);
        add(&conn, "a", None);
        delete_folder(&conn, &f.id).unwrap();
        assert_eq!(names(&conn, None), ["b", "a", "z", "y"]);
    }

    #[test]
    fn rejects_unknown_folder() {
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let mut input = ssh_input();
        input.folder_id = Some("nope".into());
        assert!(matches!(
            insert_connection(&conn, &new_id(), input, None),
            Err(AppError::InvalidInput(_))
        ));
    }

    #[test]
    fn folder_move_cycle_is_rejected() {
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let a = folder(&conn, "a", None);
        let b = folder(&conn, "b", Some(&a.id));
        let err = update_folder(
            &conn,
            &a.id,
            FolderInput {
                name: "a".into(),
                parent_id: Some(b.id.clone()),
            },
        );
        assert!(matches!(err, Err(AppError::InvalidInput(_))));
    }

    #[test]
    fn deleting_folder_moves_children_up() {
        let db = Db::open_in_memory().unwrap();
        let conn = db.lock().unwrap();
        let a = folder(&conn, "a", None);
        let b = folder(&conn, "b", Some(&a.id));
        let c = folder(&conn, "c", Some(&b.id));
        let mut input = ssh_input();
        input.folder_id = Some(b.id.clone());
        let id = new_id();
        insert_connection(&conn, &id, input, None).unwrap();

        delete_folder(&conn, &b.id).unwrap();
        assert_eq!(
            get_folder(&conn, &c.id).unwrap().parent_id,
            Some(a.id.clone())
        );
        assert_eq!(get_connection(&conn, &id).unwrap().folder_id, Some(a.id));
    }
}
