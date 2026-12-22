//! WSL sessions: a shell of a Linux distribution on this computer (Windows only). wsl.exe
//! runs in a Windows pseudoconsole, so full-screen programs, colours and resizing work.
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
    use std::io::{Read, Write};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
    use tokio::sync::{mpsc, oneshot};

    use crate::db::models::Connection;
    use crate::session::utf8::Utf8Decoder;
    use crate::session::{Emitter, OpenParams, SessionCmd, SessionStatus};
    use crate::ssh::client::SessionError;

    /// How long listing the distributions may take (the WSL service may have to start).
    const LIST_TIMEOUT: Duration = Duration::from_secs(10);
    /// How long the shell gets to end, and its last output to arrive, when a session closes.
    const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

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

    fn size(cols: u32, rows: u32) -> PtySize {
        let cells = |n: u32| u16::try_from(n).unwrap_or(1000);
        PtySize {
            rows: cells(rows),
            cols: cells(cols),
            pixel_width: 0,
            pixel_height: 0,
        }
    }

    struct Shell {
        console: Box<dyn MasterPty + Send>,
        killer: Box<dyn ChildKiller + Send + Sync>,
        output: mpsc::Receiver<Vec<u8>>,
        input: mpsc::UnboundedSender<Vec<u8>>,
        exit: oneshot::Receiver<Option<u32>>,
    }

    /// Starts wsl.exe and the threads that wait on it: console pipes and processes only
    /// have blocking calls here.
    fn start(conn: &Connection, cols: u32, rows: u32) -> Result<Shell, String> {
        let pair = native_pty_system()
            .openpty(size(cols, rows))
            .map_err(|e| format!("could not create a console: {e}"))?;
        let mut cmd = CommandBuilder::new(wsl_exe());
        cmd.args(arguments(conn));
        let mut child = pair.slave.spawn_command(cmd).map_err(|e| {
            format!("could not start wsl.exe; is WSL installed? (wsl --install): {e}")
        })?;
        drop(pair.slave);
        let killer = child.clone_killer();
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("could not read from the console: {e}"))?;
        let mut writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("could not write to the console: {e}"))?;

        let (out_tx, output) = mpsc::channel::<Vec<u8>>(64);
        let (input, mut in_rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let (exit_tx, exit) = oneshot::channel();
        let spawn = |name: &str, f: Box<dyn FnOnce() + Send>| {
            std::thread::Builder::new()
                .name(name.to_owned())
                .spawn(f)
                .map(|_| ())
                .map_err(|e| format!("could not start a thread: {e}"))
        };
        spawn(
            "wsl-output",
            Box::new(move || {
                let mut buf = [0; 16 * 1024];
                // Reads to the end even when nobody listens any more: older Windows
                // versions wait for that when the console is closed.
                while let Ok(n @ 1..) = reader.read(&mut buf) {
                    let _ = out_tx.blocking_send(buf.get(..n).unwrap_or_default().to_vec());
                }
            }),
        )?;
        spawn(
            "wsl-input",
            Box::new(move || {
                while let Some(bytes) = in_rx.blocking_recv() {
                    if writer.write_all(&bytes).is_err() {
                        break;
                    }
                }
            }),
        )?;
        spawn(
            "wsl-exit",
            Box::new(move || {
                let _ = exit_tx.send(child.wait().ok().map(|s| s.exit_code()));
            }),
        )?;
        Ok(Shell {
            console: pair.master,
            killer,
            output,
            input,
            exit,
        })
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
        let started = tokio::task::spawn_blocking(move || start(&connection, cols, rows))
            .await
            .unwrap_or_else(|e| Err(format!("could not start WSL: {e}")));
        let Shell {
            console,
            mut killer,
            mut output,
            input,
            mut exit,
        } = match started {
            Ok(s) => s,
            Err(e) => {
                emit.fail(SessionError::new("wsl", e));
                return;
            }
        };
        emit.status(&SessionStatus::terminal_connected(Vec::new()));

        let mut decoder = Utf8Decoder::default();
        // The shell's exit code; None if the user closed the session.
        let exited = loop {
            tokio::select! {
                Some(bytes) = output.recv() => emit.data(decoder.decode(&bytes)),
                code = &mut exit => break Some(code.ok().flatten()),
                cmd = rx.recv() => match cmd {
                    Some(SessionCmd::Input(bytes)) => {
                        let _ = input.send(bytes);
                    }
                    Some(SessionCmd::Resize { cols, rows }) => {
                        if let Err(e) = console.resize(size(cols, rows)) {
                            tracing::warn!(session = %id, error = %e, "wsl resize failed");
                        }
                    }
                    Some(SessionCmd::Break) => {}
                    Some(SessionCmd::Close) | None => break None,
                },
            }
        };

        // Closing the console hangs up the shell and ends its output, but may wait for that
        // output to be read, so it happens beside reading the rest.
        drop(input);
        let closing = tokio::task::spawn_blocking(move || drop(console));
        let rest = async {
            while let Some(bytes) = output.recv().await {
                emit.data(decoder.decode(&bytes));
            }
            let _ = closing.await;
        };
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, rest).await;
        if exited.is_none()
            && tokio::time::timeout(CLOSE_TIMEOUT, &mut exit)
                .await
                .is_err()
        {
            let _ = killer.kill();
        }
        // Drops a receiver the output thread may still be sending to; it goes on reading.
        drop(output);

        match exited {
            // A shell's own exit code is a byte. wsl.exe ends with -1 when it could not
            // start one, after printing why.
            Some(Some(code)) if code > 255 => emit.fail(SessionError::new(
                "wsl",
                "WSL could not run the shell; the terminal shows its message",
            )),
            Some(code) => {
                tracing::info!(session = %id, exit_status = ?code, "wsl ended");
                emit.status(&SessionStatus::Closed { exit_status: code });
            }
            None => {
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
