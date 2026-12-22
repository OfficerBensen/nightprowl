//! Local shells: PowerShell, Command Prompt or the user's own shell on this computer, in a
//! terminal (console.rs), with the rights Nightprowl itself has.
//!
//! A connection saves only which kind of shell it opens (`LocalShell`), never a path or a
//! command. PowerShell 7 is looked for in the places its installers use, not in PATH.

use std::path::PathBuf;
use std::sync::Arc;

use portable_pty::CommandBuilder;
use tokio::sync::mpsc;

use crate::console::{self, Ended};
use crate::db::models::LocalShell;
use crate::session::{Emitter, OpenParams, SessionCmd, SessionStatus};
use crate::ssh::client::SessionError;

/// The shells that can be opened on this computer, for the editor.
pub fn available() -> Vec<LocalShell> {
    LocalShell::ALL
        .into_iter()
        .filter(|s| command(*s).is_ok())
        .collect()
}

pub(crate) async fn run(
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
    tracing::info!(session = %id, connection = %connection.id, shell = %connection.host, "local shell starting");
    let cmd = LocalShell::parse(&connection.host)
        .map_err(|_| "this connection has no valid shell; edit it and choose one".to_owned())
        .and_then(command);
    let cmd = match cmd {
        Ok(cmd) => cmd,
        Err(e) => {
            emit.fail(SessionError::new("unsupported", e));
            return;
        }
    };
    match console::run(&emit, cmd, (cols, rows), &mut rx).await {
        Err(e) => emit.fail(SessionError::new("local_shell", e)),
        Ok(Ended::Exited(code)) => {
            tracing::info!(session = %id, exit_status = ?code, "local shell ended");
            emit.status(&SessionStatus::Closed { exit_status: code });
        }
        Ok(Ended::Closed) => {
            tracing::info!(session = %id, "local shell closed");
            emit.status(&SessionStatus::Closed { exit_status: None });
        }
    }
}

#[cfg(windows)]
fn command(shell: LocalShell) -> Result<CommandBuilder, String> {
    let system32 = || {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        PathBuf::from(root).join("System32")
    };
    let program = match shell {
        // A connection made on macOS or Linux opens what Windows has out of the box.
        LocalShell::Default | LocalShell::PowerShell => {
            system32().join(r"WindowsPowerShell\v1.0\powershell.exe")
        }
        LocalShell::Cmd => system32().join("cmd.exe"),
        LocalShell::Pwsh => find_pwsh()?,
    };
    // Starts in the user's home folder, as portable-pty does by itself.
    Ok(CommandBuilder::new(program))
}

#[cfg(unix)]
fn command(shell: LocalShell) -> Result<CommandBuilder, String> {
    let mut cmd = match shell {
        // $SHELL or the account's shell, as a login shell: an app started from the desktop
        // does not have the user's full PATH, and a login shell sets it up.
        LocalShell::Default => CommandBuilder::new_default_prog(),
        LocalShell::Pwsh => {
            let mut cmd = CommandBuilder::new(find_pwsh()?);
            cmd.arg("-Login");
            cmd
        }
        LocalShell::PowerShell => return Err("Windows PowerShell exists only on Windows".into()),
        LocalShell::Cmd => return Err("Command Prompt exists only on Windows".into()),
    };
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    // Apps started from the Dock have no locale, and shells then garble non-ASCII text.
    #[cfg(target_os = "macos")]
    if ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .all(|k| cmd.get_env(k).is_none())
    {
        cmd.env("LC_CTYPE", "UTF-8");
    }
    if let Some(appdir) = std::env::var_os("APPDIR") {
        leave_appimage(&mut cmd, &appdir, std::env::vars_os());
    }
    Ok(cmd)
}

/// Takes the AppImage's own settings out of the shell's environment. With them, programs
/// started in the shell would load the libraries packed with Nightprowl.
#[cfg(unix)]
fn leave_appimage(
    cmd: &mut CommandBuilder,
    appdir: &std::ffi::OsStr,
    vars: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
) {
    if appdir.is_empty() {
        return;
    }
    // Set by the AppImage's start script without naming its folder.
    for key in [
        "APPDIR",
        "APPIMAGE",
        "ARGV0",
        "OWD",
        "GDK_BACKEND",
        "GTK_THEME",
    ] {
        cmd.env_remove(key);
    }
    for (key, value) in vars {
        let parts: Vec<PathBuf> = std::env::split_paths(&value).collect();
        if key == "APPDIR" || !parts.iter().any(|p| p.starts_with(appdir)) {
            continue;
        }
        // An empty entry can mean the current folder; the start script leaves some behind.
        let kept = parts
            .into_iter()
            .filter(|p| !p.as_os_str().is_empty() && !p.starts_with(appdir));
        match std::env::join_paths(kept) {
            Ok(rest) if !rest.is_empty() => cmd.env(key, rest),
            _ => cmd.env_remove(key),
        }
    }
}

fn find_pwsh() -> Result<PathBuf, String> {
    pwsh_places()
        .into_iter()
        // Not `exists`: the Microsoft Store's link cannot be followed that way.
        .find(|p| p.symlink_metadata().is_ok())
        .ok_or_else(|| "PowerShell 7 was not found on this computer".to_owned())
}

#[cfg(windows)]
fn pwsh_places() -> Vec<PathBuf> {
    [
        ("ProgramFiles", r"PowerShell\7\pwsh.exe"),
        // The Microsoft Store version.
        ("LOCALAPPDATA", r"Microsoft\WindowsApps\pwsh.exe"),
    ]
    .into_iter()
    .filter_map(|(var, rest)| Some(PathBuf::from(std::env::var_os(var)?).join(rest)))
    .collect()
}

#[cfg(unix)]
fn pwsh_places() -> Vec<PathBuf> {
    [
        "/usr/bin/pwsh",
        "/usr/local/bin/pwsh",
        "/opt/homebrew/bin/pwsh",
        "/opt/microsoft/powershell/7/pwsh",
        "/usr/local/microsoft/powershell/7/pwsh",
        "/snap/bin/pwsh",
    ]
    .map(PathBuf::from)
    .to_vec()
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::db::Db;
    use crate::db::models::{Connection, CryptoProfile, Protocol};
    use crate::session::SessionManager;
    use crate::session::integration::{Capture, connection, wait_for};

    fn shell(kind: &str) -> Connection {
        let mut c = connection(CryptoProfile::Modern);
        c.protocol = Protocol::Shell;
        c.host = kind.into();
        c.port = 0;
        c.username = String::new();
        c
    }

    async fn open(manager: &Arc<SessionManager>, kind: &str) -> (Arc<Capture>, Uuid) {
        let capture = Arc::new(Capture::default());
        let id = Uuid::new_v4();
        let params = OpenParams {
            id,
            connection: shell(kind),
            secret: None,
            cols: 80,
            rows: 24,
            jump_hosts: Vec::new(),
        };
        let db = Arc::new(Db::open_in_memory().unwrap());
        manager.open_terminal(capture.clone(), db, params).unwrap();
        // A Windows console, and PowerShell 7 before every prompt, ask where the cursor is
        // and wait; xterm.js answers.
        let (terminal, screen) = (manager.clone(), capture.clone());
        tokio::spawn(async move {
            let mut answered = 0;
            loop {
                let asked = screen.output().matches("\x1b[6n").count();
                while answered < asked {
                    if terminal.input(id, b"\x1b[1;1R".to_vec()).is_err() {
                        return;
                    }
                    answered += 1;
                }
                if ["closed", "error"]
                    .iter()
                    .any(|s| screen.last_status()["state"] == *s)
                {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        });
        // The first prompt: an Enter typed before PowerShell's line editor starts is lost.
        let prompt = match kind {
            "powershell" | "pwsh" => "PS ",
            "cmd" => ">",
            _ => "",
        };
        assert!(
            wait_for(&capture, |c| !c.output().is_empty()
                && c.output().contains(prompt))
            .await,
            "{kind}: {:?}",
            capture.output()
        );
        (capture, id)
    }

    /// Types a line and presses Enter, again each second until `done`: PowerShell 7 on Unix
    /// loses an Enter that comes before its line editor reads keys, even after the prompt.
    async fn enter(
        manager: &SessionManager,
        capture: &Capture,
        id: Uuid,
        line: &str,
        done: impl Fn(&Capture) -> bool,
    ) -> bool {
        manager.input(id, line.as_bytes().to_vec()).unwrap();
        for _ in 0..15 {
            // Fails once the shell has ended, which `done` then sees.
            let _ = manager.input(id, b"\r".to_vec());
            for _ in 0..20 {
                if done(capture) {
                    return true;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        }
        false
    }

    /// Types a sum, so its answer cannot be the echo of what was typed, then exits with 3.
    async fn round_trip(kind: &str, sum: &str) {
        let manager = Arc::new(SessionManager::default());
        let (capture, id) = open(&manager, kind).await;
        assert!(
            enter(&manager, &capture, id, sum, |c| c
                .output()
                .contains("=8642="))
            .await,
            "{kind}: {:?}",
            capture.output()
        );
        assert!(
            enter(
                &manager,
                &capture,
                id,
                "exit 3",
                |c| c.last_status()["state"] == "closed"
            )
            .await,
            "{kind}: {:?}",
            capture.output()
        );
        assert_eq!(capture.last_status()["exitStatus"], 3, "{kind}");

        // Closing the tab ends a shell that is still running.
        let (capture, id) = open(&manager, kind).await;
        manager.close(id).unwrap();
        assert!(wait_for(&capture, |c| c.last_status()["state"] == "closed").await);
        assert!(capture.last_status()["exitStatus"].is_null());
    }

    const POWERSHELL_SUM: &str = "\"=$(4321*2)=\"";

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread")]
    async fn windows_powershell_round_trip() {
        round_trip("powershell", POWERSHELL_SUM).await;
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread")]
    async fn command_prompt_round_trip() {
        round_trip("cmd", "set /a n=4321*2 >nul & call echo =%^n%=").await;
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn default_shell_round_trip() {
        round_trip("default", "echo \"=$((4321*2))=\"").await;
    }

    /// Runs where PowerShell 7 is installed.
    #[tokio::test(flavor = "multi_thread")]
    async fn powershell_7_round_trip() {
        if find_pwsh().is_ok() {
            round_trip("pwsh", POWERSHELL_SUM).await;
        }
    }

    /// Closing a tab must not press Enter on a command that was typed but not sent.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn closing_does_not_run_a_half_typed_command() {
        let mark = std::env::temp_dir().join(format!("nightprowl-{}", Uuid::new_v4()));
        let manager = Arc::new(SessionManager::default());
        let (capture, id) = open(&manager, "default").await;
        manager
            .input(id, b"echo \"=$((4321*2))=\"\r".to_vec())
            .unwrap();
        assert!(wait_for(&capture, |c| c.output().contains("=8642=")).await);
        manager
            .input(id, format!("touch {}", mark.display()).into_bytes())
            .unwrap();
        assert!(wait_for(&capture, |c| c.output().contains("touch ")).await);
        manager.close(id).unwrap();
        assert!(wait_for(&capture, |c| c.last_status()["state"] == "closed").await);
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(!mark.exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_shell_of_another_system_is_an_error() {
        let kind = if cfg!(windows) { "bash" } else { "cmd" };
        let manager = Arc::new(SessionManager::default());
        let capture = Arc::new(Capture::default());
        let params = OpenParams {
            id: Uuid::new_v4(),
            connection: shell(kind),
            secret: None,
            cols: 80,
            rows: 24,
            jump_hosts: Vec::new(),
        };
        let db = Arc::new(Db::open_in_memory().unwrap());
        manager.open_terminal(capture.clone(), db, params).unwrap();
        assert!(wait_for(&capture, |c| c.last_status()["state"] == "error").await);
        assert_eq!(capture.last_status()["error"]["kind"], "unsupported");
    }

    #[cfg(unix)]
    #[test]
    fn the_appimage_is_left_out_of_the_environment() {
        let vars = [
            ("LD_LIBRARY_PATH", "/tmp/.mount_x/usr/lib:"),
            ("PATH", "/tmp/.mount_x/usr/bin:/usr/bin:/bin"),
            ("EDITOR", "vim"),
            ("GDK_BACKEND", "x11"),
            ("APPDIR", "/tmp/.mount_x"),
        ];
        let mut cmd = CommandBuilder::new_default_prog();
        for (k, v) in vars {
            cmd.env(k, v);
        }
        let vars = vars.map(|(k, v)| (k.into(), v.into()));
        leave_appimage(&mut cmd, "/tmp/.mount_x".as_ref(), vars.into_iter());
        let get = |k: &str| cmd.get_env(k).and_then(|v| v.to_str());
        assert_eq!(get("LD_LIBRARY_PATH"), None);
        assert_eq!(get("PATH"), Some("/usr/bin:/bin"));
        assert_eq!(get("EDITOR"), Some("vim"));
        assert_eq!((get("GDK_BACKEND"), get("APPDIR")), (None, None));
    }
}
