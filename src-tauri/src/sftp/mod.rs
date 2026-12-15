//! SFTP over a separate channel of the session's SSH connection, so browsing and
//! transfers never block the terminal. The channel itself is opened by
//! `SessionManager::sftp`; this module lists remote directories and runs transfers.
//!
//! Local paths only ever come from native dialogs opened by the backend (see
//! commands/sftp.rs); the frontend sends remote paths only.

#[cfg(test)]
mod integration;
pub mod paths;
pub mod transfer;

use russh_sftp::client::SftpSession;
use russh_sftp::client::fs::Metadata;
use serde::Serialize;

use crate::error::{AppError, AppResult};

/// Guards against a server returning an endless listing.
const MAX_LIST_ENTRIES: usize = 50_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EntryKind {
    Dir,
    File,
    Symlink,
    Other,
}

/// One row of a remote directory listing.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteEntry {
    pub name: String,
    pub path: String,
    pub kind: EntryKind,
    /// For symlinks: whether the target is a directory (so the UI can open it).
    pub target_is_dir: bool,
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub modified: Option<u32>,
    /// `rwxr-xr-x` style, when the server reports permissions.
    pub permissions: Option<String>,
}

pub(crate) fn sftp_err(what: &str, e: impl std::fmt::Display) -> AppError {
    AppError::Sftp(format!("{what}: {e}"))
}

fn kind_of(meta: &Metadata) -> EntryKind {
    let t = meta.file_type();
    if t.is_dir() {
        EntryKind::Dir
    } else if t.is_symlink() {
        EntryKind::Symlink
    } else if t.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    }
}

/// `rwxr-xr-x` for the low nine permission bits.
pub fn mode_string(mode: u32) -> String {
    const BITS: [(u32, char); 9] = [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ];
    BITS.iter()
        .map(|&(bit, c)| if mode & bit != 0 { c } else { '-' })
        .collect()
}

/// The absolute path of the login directory.
pub async fn home(sftp: &SftpSession) -> AppResult<String> {
    sftp.canonicalize(".")
        .await
        .map_err(|e| sftp_err("could not find the home folder", e))
}

/// Lists a remote directory: folders first, then by name. `.` and `..` are left out.
pub async fn list(sftp: &SftpSession, dir: &str) -> AppResult<Vec<RemoteEntry>> {
    paths::check_remote_path(dir)?;
    let read = sftp
        .read_dir(dir)
        .await
        .map_err(|e| sftp_err("could not list the folder", e))?;
    let mut out = Vec::new();
    for entry in read.take(MAX_LIST_ENTRIES) {
        let name = entry.file_name();
        let meta = entry.metadata();
        let kind = kind_of(&meta);
        let path = paths::join_remote(dir, &name);
        let target_is_dir = if kind == EntryKind::Symlink {
            // Follows the link; a dangling link is just not a folder.
            sftp.metadata(path.as_str())
                .await
                .map(|m| m.file_type().is_dir())
                .unwrap_or(false)
        } else {
            false
        };
        out.push(RemoteEntry {
            name,
            path,
            kind,
            target_is_dir,
            size: meta.size.unwrap_or(0),
            modified: meta.mtime,
            permissions: meta.permissions.map(mode_string),
        });
    }
    sort_entries(&mut out);
    Ok(out)
}

fn sort_entries(entries: &mut [RemoteEntry]) {
    let is_dir = |e: &RemoteEntry| e.kind == EntryKind::Dir || e.target_is_dir;
    entries.sort_by(|a, b| {
        is_dir(b)
            .cmp(&is_dir(a))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// Creates one remote folder inside `parent`.
pub async fn mkdir(sftp: &SftpSession, parent: &str, name: &str) -> AppResult<String> {
    paths::check_remote_path(parent)?;
    if !paths::remote_name_ok(name) {
        return Err(AppError::InvalidInput(
            "that folder name is not allowed".into(),
        ));
    }
    let path = paths::join_remote(parent, name);
    sftp.create_dir(path.as_str())
        .await
        .map_err(|e| sftp_err("could not create the folder", e))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: EntryKind, target_is_dir: bool) -> RemoteEntry {
        RemoteEntry {
            name: name.into(),
            path: format!("/{name}"),
            kind,
            target_is_dir,
            size: 0,
            modified: None,
            permissions: None,
        }
    }

    #[test]
    fn mode_strings() {
        assert_eq!(mode_string(0o755), "rwxr-xr-x");
        assert_eq!(mode_string(0o100_640), "rw-r-----");
        assert_eq!(mode_string(0), "---------");
    }

    #[test]
    fn folders_sort_first_then_by_name() {
        let mut v = vec![
            entry("b.txt", EntryKind::File, false),
            entry("Zeta", EntryKind::Dir, false),
            entry("a.txt", EntryKind::File, false),
            entry("link", EntryKind::Symlink, true),
            entry("alpha", EntryKind::Dir, false),
        ];
        sort_entries(&mut v);
        let names: Vec<_> = v.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["alpha", "link", "Zeta", "a.txt", "b.txt"]);
    }

    #[test]
    fn entries_serialize_camel_case() {
        let v = serde_json::to_value(entry("x", EntryKind::Symlink, true)).unwrap();
        assert_eq!(v["kind"], "symlink");
        assert_eq!(v["targetIsDir"], true);
    }
}
