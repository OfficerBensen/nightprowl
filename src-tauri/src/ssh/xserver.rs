//! The X server bundled with the Windows build (VcXsrv), for SSH X11 forwarding.
//!
//! Windows has no X server of its own. The installers ship VcXsrv in the app's
//! resources (`vcxsrv/`, fetched by `scripts/fetch-vcxsrv.ps1`). The first X11 session
//! that finds no `DISPLAY` starts it on a free display with a random
//! MIT-MAGIC-COOKIE-1 (`-auth`), so only clients holding that cookie may connect,
//! never with `-ac`. The cookie goes to the X11 relay directly, never to the server
//! or a log. VcXsrv runs until the app exits.
//!
//! Without the bundled files (a dev build, or Linux and macOS) nothing is started and
//! forwarding uses `DISPLAY` or `localhost:0` as before.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use super::x11::{AUTH_PROTOCOL, FAMILY_WILD, X_TCP_BASE};

/// Display numbers tried for the bundled server; low ones are left to X servers the
/// user starts.
const DISPLAYS: std::ops::Range<u16> = 10..64;
const START_TIMEOUT: Duration = Duration::from_secs(10);

/// A running bundled X server.
pub struct Running {
    pub display_name: String,
    pub cookie: Zeroizing<Vec<u8>>,
}

struct Started {
    child: Child,
    display: u16,
    cookie: Zeroizing<Vec<u8>>,
}

#[derive(Default)]
pub struct BundledXServer {
    /// `vcxsrv/vcxsrv.exe` in the resource dir, when it was bundled.
    exe: Option<PathBuf>,
    /// Where the `-auth` file is written (app local data dir).
    auth_dir: Option<PathBuf>,
    state: Mutex<Option<Started>>,
}

impl BundledXServer {
    pub fn new(resource_dir: Option<&Path>, auth_dir: Option<PathBuf>) -> Self {
        let exe = resource_dir
            .map(|d| d.join("vcxsrv").join("vcxsrv.exe"))
            .filter(|p| cfg!(windows) && p.is_file());
        BundledXServer {
            exe,
            auth_dir,
            state: Mutex::new(None),
        }
    }

    pub fn available(&self) -> bool {
        self.exe.is_some()
    }

    /// Returns the bundled server, starting it first if it is not running.
    /// Blocking: call from `spawn_blocking`.
    pub fn ensure_running(&self) -> Result<Running, String> {
        let (Some(exe), Some(auth_dir)) = (&self.exe, &self.auth_dir) else {
            return Err("no X server is bundled with this build".into());
        };
        let mut state = self
            .state
            .lock()
            .map_err(|_| "X server lock poisoned".to_owned())?;
        if let Some(s) = state.as_mut() {
            match s.child.try_wait() {
                Ok(None) => return Ok(running(s)),
                _ => {
                    tracing::warn!(x_display = s.display, "bundled X server exited; restarting");
                    *state = None;
                }
            }
        }

        let number = DISPLAYS
            .clone()
            .find(|n| port_free(X_TCP_BASE + n))
            .ok_or_else(|| "no free X display number".to_owned())?;
        let cookie = random_cookie();
        std::fs::create_dir_all(auth_dir)
            .map_err(|e| format!("could not create {}: {e}", auth_dir.display()))?;
        let auth_file = auth_dir.join("vcxsrv.Xauthority");
        write_auth_file(&auth_file, number, &cookie)
            .map_err(|e| format!("could not write the X server's cookie file: {e}"))?;

        let mut cmd = Command::new(exe);
        cmd.arg(format!(":{number}"))
            .args(["-multiwindow", "-clipboard", "-wgl", "-nolisten", "inet6"])
            .arg("-auth")
            .arg(&auth_file)
            // VcXsrv's built-in window manager connects to its own display as an X
            // client and finds the cookie through XAUTHORITY; without it the server
            // refuses it, and the server exits when its window manager does.
            .env("XAUTHORITY", &auth_file);
        if let Some(dir) = exe.parent() {
            cmd.current_dir(dir);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("could not start the bundled X server: {e}"))?;

        // Wait until it accepts connections.
        let deadline = Instant::now() + START_TIMEOUT;
        loop {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(format!("the bundled X server exited at startup ({status})"));
            }
            if std::net::TcpStream::connect_timeout(
                &(std::net::Ipv4Addr::LOCALHOST, X_TCP_BASE + number).into(),
                Duration::from_millis(200),
            )
            .is_ok()
            {
                break;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err("the bundled X server did not start in time".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        tracing::info!(x_display = number, "bundled X server started");
        let started = state.insert(Started {
            child,
            display: number,
            cookie,
        });
        Ok(running(started))
    }

    /// Stops the bundled server, if it was started. Called when the app exits.
    pub fn stop(&self) {
        if let Ok(mut state) = self.state.lock()
            && let Some(mut s) = state.take()
        {
            let _ = s.child.kill();
            let _ = s.child.wait();
            tracing::info!(x_display = s.display, "bundled X server stopped");
        }
        if let Some(dir) = &self.auth_dir {
            let _ = std::fs::remove_file(dir.join("vcxsrv.Xauthority"));
        }
    }
}

fn running(s: &Started) -> Running {
    Running {
        display_name: format!("localhost:{}.0", s.display),
        cookie: s.cookie.clone(),
    }
}

/// Nothing listens on the port (on any address): binding it on all interfaces works.
fn port_free(port: u16) -> bool {
    std::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, port)).is_ok()
}

/// 16 random bytes from the OS generator, through uuid (as for the fake cookie).
fn random_cookie() -> Zeroizing<Vec<u8>> {
    let (a, b) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    Zeroizing::new(
        (0..16)
            .map(|i| a.as_bytes()[i] ^ b.as_bytes()[(i + 7) % 16])
            .collect(),
    )
}

/// One Xauthority entry: wildcard family (the server ignores the address), the display
/// number and the cookie.
fn auth_entry(display: u16, cookie: &[u8]) -> Zeroizing<Vec<u8>> {
    fn field(out: &mut Vec<u8>, v: &[u8]) {
        out.extend_from_slice(&u16::try_from(v.len()).unwrap_or(0).to_be_bytes());
        out.extend_from_slice(v);
    }
    let mut out = Zeroizing::new(Vec::new());
    out.extend_from_slice(&FAMILY_WILD.to_be_bytes());
    field(&mut out, b"");
    field(&mut out, display.to_string().as_bytes());
    field(&mut out, AUTH_PROTOCOL.as_bytes());
    field(&mut out, cookie);
    out
}

fn write_auth_file(path: &Path, display: u16, cookie: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, auth_entry(display, cookie).as_slice())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_entry_is_found_by_the_relay() {
        let cookie = [7u8; 16];
        let entry = auth_entry(12, &cookie);
        let found = super::super::x11::find_cookie_data(&entry, 12).expect("cookie");
        assert_eq!(found.as_slice(), &cookie);
        assert!(super::super::x11::find_cookie_data(&entry, 13).is_none());
    }

    #[test]
    fn cookies_are_random() {
        assert_ne!(random_cookie().as_slice(), random_cookie().as_slice());
        assert_eq!(random_cookie().len(), 16);
    }

    #[test]
    fn missing_bundle_is_not_available() {
        let x = BundledXServer::new(Some(Path::new("does-not-exist")), None);
        assert!(!x.available());
        assert!(x.ensure_running().is_err());
    }
}
