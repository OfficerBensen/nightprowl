//! WSL sessions: a shell of a Linux distribution on this computer (Windows only). wsl.exe
//! runs in a Windows pseudoconsole (console.rs).
//!
//! wsl.exe is started by its full path, and its arguments (the distribution and user) were
//! limited to safe characters when the connection was saved (db/models.rs). There is no way
//! to save a command to run.

use std::sync::Arc;

use tokio::sync::mpsc;

use crate::session::{Emitter, OpenParams, SessionCmd};

/// The installed distributions, for the editor's suggestions; empty without WSL.
pub async fn list_distributions() -> Vec<String> {
    #[cfg(windows)]
    return windows::list_distributions().await;
    #[cfg(not(windows))]
    Vec::new()
}

pub(crate) async fn run(
    emit: Arc<Emitter>,
    params: OpenParams,
    rx: mpsc::UnboundedReceiver<SessionCmd>,
) {
    #[cfg(windows)]
    windows::run(emit, params, rx).await;
    #[cfg(not(windows))]
    {
        drop((params, rx));
        emit.fail(crate::ssh::client::SessionError::new(
            "unsupported",
            "WSL connections only work on Windows",
        ));
    }
}

#[cfg(windows)]
mod windows {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use portable_pty::CommandBuilder;
    use tokio::sync::mpsc;

    use crate::console::{self, Ended};
    use crate::db::models::Connection;
    use crate::session::{Emitter, OpenParams, SessionCmd, SessionStatus};
    use crate::ssh::client::SessionError;

    /// How long listing the distributions may take (the WSL service may have to start).
    const LIST_TIMEOUT: Duration = Duration::from_secs(10);

    fn wsl_exe() -> PathBuf {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        PathBuf::from(root).join("System32").join("wsl.exe")
    }

    pub async fn list_distributions() -> Vec<String> {
        let listing = tokio::task::spawn_blocking(|| {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            std::process::Command::new(wsl_exe())
                .args(["--list", "--quiet"])
                .env("WSL_UTF8", "1")
                .stdin(std::process::Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .output()
        });
        match tokio::time::timeout(LIST_TIMEOUT, listing).await {
            Ok(Ok(Ok(out))) if out.status.success() => parse_list(&out.stdout),
            // WSL or its first distribution is not installed.
            _ => Vec::new(),
        }
    }

    /// One name per line, in UTF-8, or UTF-16 from a wsl.exe too old for WSL_UTF8. Leaves
    /// out Docker Desktop's internal distributions, as Windows Terminal does.
    pub(super) fn parse_list(out: &[u8]) -> Vec<String> {
        let text = if out.contains(&0) {
            let units: Vec<u16> = out
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            String::from_utf16_lossy(&units)
        } else {
            String::from_utf8_lossy(out).into_owned()
        };
        text.lines()
            .map(|l| l.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}'))
            .filter(|l| !l.is_empty() && !l.starts_with("docker-desktop"))
            .map(str::to_owned)
            .collect()
    }

    pub(super) fn arguments(conn: &Connection) -> Vec<&str> {
        let mut args = Vec::new();
        if !conn.host.is_empty() {
            args.extend(["--distribution", &conn.host]);
        }
        if !conn.username.is_empty() {
            args.extend(["--user", &conn.username]);
        }
        // The Linux home folder rather than this program's own.
        args.extend(["--cd", "~"]);
        args
    }

    pub async fn run(
        emit: Arc<Emitter>,
        params: OpenParams,
        mut rx: mpsc::UnboundedReceiver<SessionCmd>,
    ) {
        let OpenParams {
            id,
            connection,
            cols,
            rows,
            ..
        } = params;
        emit.status(&SessionStatus::Connecting);
        tracing::info!(session = %id, connection = %connection.id, distribution = %connection.host, "wsl starting");
        let mut cmd = CommandBuilder::new(wsl_exe());
        cmd.args(arguments(&connection));
        match console::run(&emit, cmd, (cols, rows), &mut rx).await {
            Err(e) => emit.fail(SessionError::new(
                "wsl",
                format!("WSL did not start; is it installed? (wsl --install): {e}"),
            )),
            // A shell's own exit code is a byte. wsl.exe ends with -1 when it could not
            // start one, after printing why.
            Ok(Ended::Exited(Some(code))) if code > 255 => emit.fail(SessionError::new(
                "wsl",
                "WSL could not run the shell; the terminal shows its message",
            )),
            Ok(Ended::Exited(code)) => {
                tracing::info!(session = %id, exit_status = ?code, "wsl ended");
                emit.status(&SessionStatus::Closed { exit_status: code });
            }
            Ok(Ended::Closed) => {
                tracing::info!(session = %id, "wsl closed");
                emit.status(&SessionStatus::Closed { exit_status: None });
            }
        }
    }
}

#[cfg(windows)]
#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::windows::{arguments, parse_list};
    use super::*;
    use crate::db::Db;
    use crate::db::models::{Connection, CryptoProfile, Protocol};
    use crate::session::SessionManager;
    use crate::session::integration::{Capture, connection, wait_for};

    fn wsl(distribution: &str) -> Connection {
        let mut c = connection(CryptoProfile::Modern);
        c.protocol = Protocol::Wsl;
        c.host = distribution.into();
        c.port = 0;
        c.username = String::new();
        c
    }

    #[test]
    fn lists_are_read_in_both_encodings() {
        let text = "Ubuntu-24.04\r\ndocker-desktop\r\nDebian\r\n";
        let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        for out in [text.as_bytes(), &utf16] {
            assert_eq!(parse_list(out), ["Ubuntu-24.04", "Debian"]);
        }
        assert!(parse_list(b"").is_empty());
    }

    #[test]
    fn defaults_are_left_to_wsl() {
        assert_eq!(arguments(&wsl("")), ["--cd", "~"]);
        let mut c = wsl("Debian");
        c.username = "root".into();
        assert_eq!(
            arguments(&c),
            ["--distribution", "Debian", "--user", "root", "--cd", "~"]
        );
    }

    fn open(manager: &Arc<SessionManager>, capture: &Arc<Capture>, distribution: &str) -> Uuid {
        let id = Uuid::new_v4();
        let params = OpenParams {
            id,
            connection: wsl(distribution),
            secret: None,
            cols: 80,
            rows: 24,
            jump_hosts: Vec::new(),
        };
        let db = Arc::new(Db::open_in_memory().unwrap());
        manager.open_terminal(capture.clone(), db, params).unwrap();
        id
    }

    /// The console asks where the cursor is before it shows anything; xterm.js answers.
    async fn answer_cursor_query(manager: &SessionManager, capture: &Capture, id: Uuid) {
        assert!(wait_for(capture, |c| c.output().contains("\x1b[6n")).await);
        manager.input(id, b"\x1b[1;1R".to_vec()).unwrap();
    }

    /// Needs WSL with a distribution: NIGHTPROWL_TEST_WSL names it (default docker-desktop).
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs WSL"]
    async fn wsl_shell_round_trip() {
        let name = std::env::var("NIGHTPROWL_TEST_WSL").unwrap_or("docker-desktop".into());
        let manager = Arc::new(SessionManager::default());
        let capture = Arc::new(Capture::default());
        let id = open(&manager, &capture, &name);
        answer_cursor_query(&manager, &capture, id).await;
        manager.resize(id, 101, 33).unwrap();
        manager
            .input(id, b"echo $((40+2))-$(stty size)-$(uname)\r".to_vec())
            .unwrap();
        assert!(
            wait_for(&capture, |c| c.output().contains("42-33 101-Linux")).await,
            "{:?}",
            capture.output()
        );
        manager.input(id, b"exit 3\r".to_vec()).unwrap();
        assert!(wait_for(&capture, |c| c.last_status()["state"] == "closed").await);
        assert_eq!(capture.last_status()["exitStatus"], 3);

        // Closing the tab ends a shell that is still running.
        let capture = Arc::new(Capture::default());
        let id = open(&manager, &capture, &name);
        answer_cursor_query(&manager, &capture, id).await;
        manager.close(id).unwrap();
        assert!(wait_for(&capture, |c| c.last_status()["state"] == "closed").await);
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs WSL"]
    async fn wsl_unknown_distribution_is_an_error() {
        let manager = Arc::new(SessionManager::default());
        let capture = Arc::new(Capture::default());
        let id = open(&manager, &capture, "no-such-distribution");
        answer_cursor_query(&manager, &capture, id).await;
        assert!(
            wait_for(&capture, |c| c.last_status()["state"] == "error").await,
            "{:?} {:?}",
            capture.states(),
            capture.output()
        );
        assert!(!capture.output().is_empty());
    }
}
