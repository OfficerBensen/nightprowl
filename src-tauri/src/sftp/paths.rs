//! Path rules for transfers. Names that come from the server become local file names on
//! download, so they are checked to keep a hostile server from writing outside the
//! folder the user picked (`..`, separators, drive letters, device names).

use crate::error::{AppError, AppResult};

const MAX_PATH_LEN: usize = 4096;

/// Remote paths from the frontend: non-empty, bounded, no NUL.
pub fn check_remote_path(path: &str) -> AppResult<()> {
    if path.is_empty() || path.len() > MAX_PATH_LEN || path.contains('\0') {
        return Err(AppError::InvalidInput("invalid remote path".into()));
    }
    Ok(())
}

/// Joins a remote (POSIX) directory and a name.
pub fn join_remote(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

/// The last component of a remote path (`/a/b/` → `b`).
pub fn remote_file_name(path: &str) -> Option<&str> {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|n| !n.is_empty())
}

/// A single remote path component: not empty, `.` or `..`, no `/` or NUL.
pub fn remote_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.len() <= 255
        && !name.contains(['/', '\0'])
}

/// Whether a remote name can be used as a local file name on this platform.
pub fn local_name_ok(name: &str) -> bool {
    local_name_ok_for(name, cfg!(windows))
}

fn local_name_ok_for(name: &str, windows: bool) -> bool {
    if !remote_name_ok(name) || name.contains('\\') {
        return false;
    }
    if !windows {
        return true;
    }
    if name
        .chars()
        .any(|c| c.is_control() || "<>:\"|?*".contains(c))
        || name.ends_with('.')
        || name.ends_with(' ')
    {
        return false;
    }
    // CON, NUL, COM1, … are devices on Windows, with or without an extension.
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|p| {
            stem.strip_prefix(p).is_some_and(|rest| {
                let mut chars = rest.chars();
                matches!((chars.next(), chars.next()), (Some(c), None) if c.is_ascii_digit() || "¹²³".contains(c))
            })
        });
    !reserved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_remote_paths() {
        assert_eq!(join_remote("/", "etc"), "/etc");
        assert_eq!(join_remote("/home/u", "a.txt"), "/home/u/a.txt");
        assert_eq!(join_remote("/home/u/", "a.txt"), "/home/u/a.txt");
        assert_eq!(join_remote("", "a"), "a");
    }

    #[test]
    fn remote_file_names() {
        assert_eq!(remote_file_name("/a/b"), Some("b"));
        assert_eq!(remote_file_name("/a/b/"), Some("b"));
        assert_eq!(remote_file_name("b"), Some("b"));
        assert_eq!(remote_file_name("/"), None);
    }

    #[test]
    fn rejects_traversal_names() {
        for bad in ["", ".", "..", "a/b", "../x", "a\0b"] {
            assert!(!remote_name_ok(bad), "{bad:?}");
            assert!(!local_name_ok_for(bad, false), "{bad:?}");
            assert!(!local_name_ok_for(bad, true), "{bad:?}");
        }
        assert!(remote_name_ok("a\\b"));
        assert!(!local_name_ok_for("..\\evil", false));
        assert!(!local_name_ok_for("a\\b", true));
    }

    #[test]
    fn windows_names() {
        for bad in [
            "C:x", "a:b", "x?", "con", "CON.txt", "nul", "com1.log", "LPT9", "com0", "COM¹",
            "dot.", "sp ",
        ] {
            assert!(!local_name_ok_for(bad, true), "{bad:?}");
        }
        for good in ["console", "COM10", "file.txt", ".bashrc", "a b"] {
            assert!(local_name_ok_for(good, true), "{good:?}");
        }
        assert!(local_name_ok_for("con", false));
        assert!(local_name_ok_for("a:b", false));
    }

    #[test]
    fn remote_paths_are_checked() {
        assert!(check_remote_path("/home").is_ok());
        assert!(check_remote_path("").is_err());
        assert!(check_remote_path("/a\0").is_err());
        assert!(check_remote_path(&"a".repeat(5000)).is_err());
    }
}
