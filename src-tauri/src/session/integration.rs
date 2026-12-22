//! End-to-end tests against a local OpenSSH server (see tests/sshd/Dockerfile).
//! Ignored by default: `cargo test -- --ignored integration`.
//! Override the target with NIGHTPROWL_TEST_SSH_PORT (default 2222 on 127.0.0.1).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use uuid::Uuid;
use zeroize::Zeroizing;

use super::{EventSink, OpenParams, SessionManager};
use crate::db::Db;
use crate::db::models::{AuthMethod, Connection, CryptoProfile, Protocol};

#[derive(Default)]
pub(crate) struct Capture {
    pub(crate) events: Mutex<Vec<(String, serde_json::Value)>>,
}

impl EventSink for Capture {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        if let Ok(mut e) = self.events.lock() {
            e.push((event.to_owned(), payload));
        }
    }
}

impl Capture {
    pub(crate) fn states(&self) -> Vec<String> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter(|(n, _)| n.ends_with(":status"))
            .map(|(_, v)| v["state"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    pub(crate) fn output(&self) -> String {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter(|(n, _)| n.ends_with(":data"))
            .filter_map(|(_, v)| v.as_str().map(str::to_owned))
            .collect()
    }

    pub(crate) fn last_status(&self) -> serde_json::Value {
        self.events
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(n, _)| n.ends_with(":status"))
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }

    pub(crate) fn has(&self, event_suffix: &str) -> bool {
        self.events
            .lock()
            .unwrap()
            .iter()
            .any(|(n, _)| n.ends_with(event_suffix))
    }
}

pub(crate) fn connection(profile: CryptoProfile) -> Connection {
    let port = std::env::var("NIGHTPROWL_TEST_SSH_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(2222);
    Connection {
        id: "test".into(),
        name: "test".into(),
        protocol: Protocol::Ssh,
        host: "127.0.0.1".into(),
        port,
        username: "nightprowl".into(),
        auth_method: AuthMethod::Password,
        key_path: None,
        folder_id: None,
        tags: vec![],
        notes: String::new(),
        crypto_profile: profile,
        x11_forwarding: false,
        shared_clipboard: false,
        desktop_scaling: crate::db::models::DesktopScaling::Fit,
        jump_host_id: None,
        port_forwards: Vec::new(),
        serial: crate::db::models::SerialSettings::default(),
        has_secret: true,
        created_at: 0,
        updated_at: 0,
    }
}

pub(crate) async fn wait_for(capture: &Capture, what: impl Fn(&Capture) -> bool) -> bool {
    for _ in 0..200 {
        if what(capture) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

async fn shell_round_trip(profile: CryptoProfile) {
    let manager = Arc::new(SessionManager::default());
    let capture = Arc::new(Capture::default());
    let db = Arc::new(Db::open_in_memory().unwrap());
    let id = Uuid::new_v4();
    manager
        .open_ssh(
            capture.clone(),
            db.clone(),
            OpenParams {
                id,
                connection: connection(profile),
                secret: Some(Zeroizing::new("nightprowl".into())),
                cols: 80,
                rows: 24,
                jump_hosts: Vec::new(),
            },
        )
        .unwrap();

    // First connect: the host key is unknown and must be confirmed.
    assert!(
        wait_for(&capture, |c| c.has(":hostkey")).await,
        "no host key prompt: {:?}",
        capture.states()
    );
    manager.answer_host_key(id, true).unwrap();
    assert!(
        wait_for(&capture, |c| c.states().iter().any(|s| s == "connected")).await,
        "not connected: {:?}",
        capture.events.lock().unwrap()
    );

    manager.input(id, b"echo np-$((40+2))\n".to_vec()).unwrap();
    assert!(
        wait_for(&capture, |c| c.output().contains("np-42")).await,
        "no echo"
    );
    manager.resize(id, 120, 40).unwrap();

    manager.input(id, b"exit 3\n".to_vec()).unwrap();
    assert!(wait_for(&capture, |c| c.states().iter().any(|s| s == "closed")).await);
    assert_eq!(capture.last_status()["exitStatus"], 3);

    // The key is now trusted: a second connect asks nothing.
    let capture2 = Arc::new(Capture::default());
    let id2 = Uuid::new_v4();
    manager
        .open_ssh(
            capture2.clone(),
            db,
            OpenParams {
                id: id2,
                connection: connection(profile),
                secret: Some(Zeroizing::new("nightprowl".into())),
                cols: 80,
                rows: 24,
                jump_hosts: Vec::new(),
            },
        )
        .unwrap();
    assert!(wait_for(&capture2, |c| c.states().iter().any(|s| s == "connected")).await);
    assert!(!capture2.has(":hostkey"));
    manager.close(id2).unwrap();
    assert!(wait_for(&capture2, |c| c.states().iter().any(|s| s == "closed")).await);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local OpenSSH container"]
async fn integration_modern_profile() {
    shell_round_trip(CryptoProfile::Modern).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local OpenSSH container"]
async fn integration_fips_profile() {
    shell_round_trip(CryptoProfile::Fips).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local OpenSSH container"]
async fn integration_rejected_host_key_fails() {
    let manager = Arc::new(SessionManager::default());
    let capture = Arc::new(Capture::default());
    let id = Uuid::new_v4();
    manager
        .open_ssh(
            capture.clone(),
            Arc::new(Db::open_in_memory().unwrap()),
            OpenParams {
                id,
                connection: connection(CryptoProfile::Modern),
                secret: Some(Zeroizing::new("nightprowl".into())),
                cols: 80,
                rows: 24,
                jump_hosts: Vec::new(),
            },
        )
        .unwrap();
    assert!(wait_for(&capture, |c| c.has(":hostkey")).await);
    manager.answer_host_key(id, false).unwrap();
    assert!(wait_for(&capture, |c| c.states().iter().any(|s| s == "error")).await);
    assert_eq!(capture.last_status()["error"]["kind"], "host_key_rejected");
}

/// A session whose network goes away is reported as `connection_lost` (the frontend then
/// reconnects on its own), not as an ordinary disconnect. The connection runs through a
/// local TCP relay that the test cuts.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local OpenSSH container"]
async fn integration_dropped_connection_is_reported_as_lost() {
    let server = connection(CryptoProfile::Modern);
    let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay_port = relay.local_addr().unwrap().port();
    let target = format!("{}:{}", server.host, server.port);
    let relay_task = tokio::spawn(async move {
        let (mut inbound, _) = relay.accept().await.unwrap();
        let mut outbound = tokio::net::TcpStream::connect(target).await.unwrap();
        let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
    });

    let manager = Arc::new(SessionManager::default());
    let capture = Arc::new(Capture::default());
    let id = Uuid::new_v4();
    manager
        .open_ssh(
            capture.clone(),
            Arc::new(Db::open_in_memory().unwrap()),
            OpenParams {
                id,
                connection: Connection {
                    port: relay_port,
                    ..server
                },
                secret: Some(Zeroizing::new("nightprowl".into())),
                cols: 80,
                rows: 24,
                jump_hosts: Vec::new(),
            },
        )
        .unwrap();
    assert!(wait_for(&capture, |c| c.has(":hostkey")).await);
    manager.answer_host_key(id, true).unwrap();
    assert!(
        wait_for(&capture, |c| c.states().iter().any(|s| s == "connected")).await,
        "not connected: {:?}",
        capture.states()
    );

    // Cutting the relay closes both of its sockets, as a dropped network would.
    relay_task.abort();
    assert!(
        wait_for(&capture, |c| c.states().iter().any(|s| s == "error")).await,
        "the drop was not noticed: {:?}",
        capture.states()
    );
    assert_eq!(capture.last_status()["error"]["kind"], "connection_lost");
}

/// Opens a session and answers any host-key prompt with `accept`. Returns the capture
/// once the session is connected, failed or closed.
async fn open_once(
    manager: &Arc<SessionManager>,
    db: &Arc<Db>,
    profile: CryptoProfile,
    accept: bool,
) -> (Uuid, Arc<Capture>) {
    let capture = Arc::new(Capture::default());
    let id = Uuid::new_v4();
    manager
        .open_ssh(
            capture.clone(),
            db.clone(),
            OpenParams {
                id,
                connection: connection(profile),
                secret: Some(Zeroizing::new("nightprowl".into())),
                cols: 80,
                rows: 24,
                jump_hosts: Vec::new(),
            },
        )
        .unwrap();
    let done = |c: &Capture| {
        c.has(":hostkey")
            || c.states()
                .iter()
                .any(|s| s == "connected" || s == "error" || s == "closed")
    };
    assert!(wait_for(&capture, done).await, "{:?}", capture.states());
    if capture.has(":hostkey") {
        manager.answer_host_key(id, accept).unwrap();
        let settled = |c: &Capture| {
            c.states()
                .iter()
                .any(|s| s == "connected" || s == "error" || s == "closed")
        };
        assert!(wait_for(&capture, settled).await, "{:?}", capture.states());
    }
    (id, capture)
}

fn connected_algorithms(capture: &Capture) -> serde_json::Value {
    capture
        .events
        .lock()
        .unwrap()
        .iter()
        .find(|(n, v)| n.ends_with(":status") && v["state"] == "connected")
        .map(|(_, v)| v["algorithms"].clone())
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local OpenSSH container"]
async fn integration_legacy_profile_still_negotiates_modern() {
    let manager = Arc::new(SessionManager::default());
    let db = Arc::new(Db::open_in_memory().unwrap());
    let (id, capture) = open_once(&manager, &db, CryptoProfile::Legacy, true).await;
    let a = connected_algorithms(&capture);
    assert_eq!(a["profile"], "legacy", "{a}");
    // A current OpenSSH picks from the Modern part of the Legacy lists.
    assert_eq!(a["legacy"], serde_json::json!([]), "{a}");
    assert_eq!(a["strictKex"], true);
    assert!(
        a["hostKeyFingerprint"]
            .as_str()
            .unwrap_or_default()
            .starts_with("SHA256:")
    );
    manager.close(id).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local OpenSSH container"]
async fn integration_trusted_key_type_is_preferred_across_profiles() {
    let manager = Arc::new(SessionManager::default());
    let db = Arc::new(Db::open_in_memory().unwrap());
    // FIPS trusts the server's ECDSA key.
    let (id, capture) = open_once(&manager, &db, CryptoProfile::Fips, true).await;
    let fips_key = connected_algorithms(&capture)["hostKey"].clone();
    assert!(fips_key.as_str().unwrap_or_default().starts_with("ecdsa-"));
    manager.close(id).unwrap();

    // Modern would normally get ssh-ed25519 (a different key, which looks changed);
    // with ECDSA already trusted it is offered first and no prompt appears.
    let (id, capture) = open_once(&manager, &db, CryptoProfile::Modern, false).await;
    assert!(!capture.has(":hostkey"), "unexpected host key prompt");
    assert_eq!(connected_algorithms(&capture)["hostKey"], fips_key);
    manager.close(id).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local OpenSSH container"]
async fn integration_changed_key_is_refused_unless_confirmed() {
    let manager = Arc::new(SessionManager::default());
    let db = Arc::new(Db::open_in_memory().unwrap());
    let port = connection(CryptoProfile::Modern).port;
    // Pretend another ed25519 key was trusted earlier.
    crate::db::known_hosts::trust(
        &db,
        "127.0.0.1",
        port,
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOldOldOldOldOldOldOldOldOldOldOldOldOldOldO",
        "SHA256:old",
        false,
    )
    .unwrap();

    let (_, capture) = open_once(&manager, &db, CryptoProfile::Modern, false).await;
    let req = capture
        .events
        .lock()
        .unwrap()
        .iter()
        .find(|(n, _)| n.ends_with(":hostkey"))
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    assert_eq!(req["status"], "changed", "{req}");
    assert_eq!(req["knownFingerprints"], serde_json::json!(["SHA256:old"]));
    assert_eq!(capture.last_status()["error"]["kind"], "host_key_rejected");
    // The old key is still the trusted one.
    assert_eq!(
        crate::db::known_hosts::list(&db).unwrap()[0].fingerprint,
        "SHA256:old"
    );

    // Confirming replaces it.
    let (id, capture) = open_once(&manager, &db, CryptoProfile::Modern, true).await;
    assert!(capture.states().iter().any(|s| s == "connected"));
    let all = crate::db::known_hosts::list(&db).unwrap();
    assert_eq!(all.len(), 1);
    assert_ne!(all[0].fingerprint, "SHA256:old");
    manager.close(id).unwrap();
}

/// A second container restricted to old algorithms (see tests/sshd/Dockerfile).
fn legacy_server(profile: CryptoProfile) -> Connection {
    let port = std::env::var("NIGHTPROWL_TEST_LEGACY_SSH_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(2223);
    Connection {
        port,
        ..connection(profile)
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the legacy OpenSSH container"]
async fn integration_legacy_server_needs_legacy_profile() {
    let manager = Arc::new(SessionManager::default());
    for profile in [CryptoProfile::Modern, CryptoProfile::Fips] {
        let capture = Arc::new(Capture::default());
        manager
            .open_ssh(
                capture.clone(),
                Arc::new(Db::open_in_memory().unwrap()),
                OpenParams {
                    id: Uuid::new_v4(),
                    connection: legacy_server(profile),
                    secret: Some(Zeroizing::new("nightprowl".into())),
                    cols: 80,
                    rows: 24,
                    jump_hosts: Vec::new(),
                },
            )
            .unwrap();
        assert!(wait_for(&capture, |c| c.states().iter().any(|s| s == "error")).await);
        assert!(!capture.has(":hostkey"));
        assert_eq!(
            capture.last_status()["error"]["kind"],
            "negotiation",
            "{profile:?}: {}",
            capture.last_status()
        );
    }

    let capture = Arc::new(Capture::default());
    let id = Uuid::new_v4();
    manager
        .open_ssh(
            capture.clone(),
            Arc::new(Db::open_in_memory().unwrap()),
            OpenParams {
                id,
                connection: legacy_server(CryptoProfile::Legacy),
                secret: Some(Zeroizing::new("nightprowl".into())),
                cols: 80,
                rows: 24,
                jump_hosts: Vec::new(),
            },
        )
        .unwrap();
    assert!(
        wait_for(&capture, |c| c.has(":hostkey")).await,
        "{}",
        capture.last_status()
    );
    manager.answer_host_key(id, true).unwrap();
    assert!(
        wait_for(&capture, |c| c.states().iter().any(|s| s == "connected")).await,
        "{}",
        capture.last_status()
    );
    let a = connected_algorithms(&capture);
    assert_eq!(a["profile"], "legacy");
    assert_eq!(
        a["legacy"],
        serde_json::json!([
            "diffie-hellman-group14-sha1",
            "ssh-rsa",
            "aes128-cbc",
            "hmac-sha1"
        ]),
        "{a}"
    );
    manager.input(id, b"echo np-$((40+2))\n".to_vec()).unwrap();
    assert!(wait_for(&capture, |c| c.output().contains("np-42")).await);
    manager.close(id).unwrap();
}

/// X11 forwarding to the bundled VcXsrv (Windows only; needs `scripts/fetch-vcxsrv.ps1`
/// and DISPLAY unset): an X client on the server reaches the local display.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local OpenSSH container and the bundled VcXsrv"]
async fn integration_x11_to_bundled_xserver() {
    use crate::ssh::xserver::BundledXServer;

    let vendor = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor");
    let auth_dir = std::env::temp_dir().join(format!("np-x11-{}", Uuid::new_v4()));
    let xserver = BundledXServer::new(Some(&vendor), Some(auth_dir.clone()));
    assert!(xserver.available(), "run scripts/fetch-vcxsrv.ps1 first");
    let manager = Arc::new(SessionManager::new(xserver));
    let capture = Arc::new(Capture::default());
    let id = Uuid::new_v4();
    let mut conn = connection(CryptoProfile::Modern);
    conn.x11_forwarding = true;
    manager
        .open_ssh(
            capture.clone(),
            Arc::new(Db::open_in_memory().unwrap()),
            OpenParams {
                id,
                connection: conn,
                secret: Some(Zeroizing::new("nightprowl".into())),
                cols: 80,
                rows: 24,
                jump_hosts: Vec::new(),
            },
        )
        .unwrap();
    assert!(wait_for(&capture, |c| c.has(":hostkey")).await);
    manager.answer_host_key(id, true).unwrap();
    assert!(
        wait_for(&capture, |c| c.states().iter().any(|s| s == "connected")).await,
        "not connected: {:?}",
        capture.events.lock().unwrap()
    );
    manager
        .input(
            id,
            b"xwininfo -root | grep -c Width: | sed s/^/np-x11-/\n".to_vec(),
        )
        .unwrap();
    let ok = wait_for(&capture, |c| c.output().contains("np-x11-1")).await;
    manager.close(id).unwrap();
    manager.xserver().stop();
    let _ = std::fs::remove_dir_all(&auth_dir);
    assert!(
        ok,
        "the X client did not reach the display: {}",
        capture.output()
    );
}

/// Through a jump host: the container is the jump host (no saved password, so it is asked
/// for), and the target is its own sshd as seen from inside it. Each hop has its own host-key
/// prompt, named for the jump host.
#[tokio::test]
#[ignore = "needs the local OpenSSH container (tests/sshd)"]
async fn integration_jump_host() {
    let manager = Arc::new(SessionManager::default());
    let capture = Arc::new(Capture::default());
    let db = Arc::new(Db::open_in_memory().unwrap());
    let id = Uuid::new_v4();
    let mut jump = connection(CryptoProfile::Modern);
    jump.id = "jump".into();
    jump.name = "bastion".into();
    let mut target = connection(CryptoProfile::Modern);
    target.port = 22;
    manager
        .open_ssh(
            capture.clone(),
            db.clone(),
            OpenParams {
                id,
                connection: target,
                secret: Some(Zeroizing::new("nightprowl".into())),
                cols: 80,
                rows: 24,
                jump_hosts: vec![super::JumpHop {
                    connection: jump,
                    secret: None,
                }],
            },
        )
        .unwrap();

    let prompts = |c: &Capture| -> Vec<serde_json::Value> {
        c.events
            .lock()
            .unwrap()
            .iter()
            .filter(|(n, _)| n.ends_with(":hostkey") || n.ends_with(":secret"))
            .map(|(_, v)| v.clone())
            .collect()
    };
    assert!(wait_for(&capture, |c| prompts(c).len() == 1).await);
    assert_eq!(prompts(&capture)[0]["jumpHost"], "bastion");
    assert_eq!(prompts(&capture)[0]["port"], 2222);
    manager.answer_host_key(id, true).unwrap();

    assert!(
        wait_for(&capture, |c| prompts(c).len() == 2).await,
        "{:?}",
        capture.events.lock().unwrap()
    );
    assert_eq!(prompts(&capture)[1]["kind"], "password");
    assert_eq!(prompts(&capture)[1]["connectionName"], "bastion");
    // A wrong password is asked for again, with the reason.
    manager
        .answer_secret(id, Some(Zeroizing::new("wrong".into())))
        .unwrap();
    assert!(
        wait_for(&capture, |c| prompts(c).len() == 3).await,
        "{:?}",
        capture.events.lock().unwrap()
    );
    assert!(prompts(&capture)[2]["message"].is_string());
    manager
        .answer_secret(id, Some(Zeroizing::new("nightprowl".into())))
        .unwrap();

    assert!(
        wait_for(&capture, |c| prompts(c).len() == 4).await,
        "{:?}",
        capture.events.lock().unwrap()
    );
    let target_prompt = &prompts(&capture)[3];
    assert_eq!(target_prompt["port"], 22);
    assert!(target_prompt["jumpHost"].is_null());
    manager.answer_host_key(id, true).unwrap();

    assert!(
        wait_for(&capture, |c| c.states().iter().any(|s| s == "connected")).await,
        "not connected: {:?}",
        capture.events.lock().unwrap()
    );
    let status = capture.last_status();
    assert_eq!(status["jumpHosts"][0]["name"], "bastion");
    assert!(status["jumpHosts"][0]["algorithms"]["kex"].is_string());

    manager.input(id, b"echo np-$((40+2))\n".to_vec()).unwrap();
    assert!(wait_for(&capture, |c| c.output().contains("np-42")).await);
    manager.close(id).unwrap();
    assert!(wait_for(&capture, |c| c.states().iter().any(|s| s == "closed")).await);

    // Each hop's key is pinned under its own host and port.
    for port in [2222, 22] {
        assert_eq!(
            crate::db::known_hosts::known_key_types(&db, "127.0.0.1", port)
                .unwrap()
                .len(),
            1,
            "port {port}"
        );
    }
}

/// Reads from `s` until `want` shows up (or a few seconds pass).
async fn read_until(s: &mut tokio::net::TcpStream, want: &str) -> String {
    use tokio::io::AsyncReadExt;
    let mut got = Vec::new();
    let mut buf = [0u8; 512];
    for _ in 0..50 {
        if String::from_utf8_lossy(&got).contains(want) {
            break;
        }
        match tokio::time::timeout(Duration::from_millis(100), s.read(&mut buf)).await {
            Ok(Ok(0)) => break,
            Ok(Ok(n)) => got.extend_from_slice(&buf[..n]),
            Ok(Err(_)) => break,
            Err(_) => {}
        }
    }
    String::from_utf8_lossy(&got).into_owned()
}

/// Local, SOCKS and remote forwards on one session. The local and SOCKS forwards reach the
/// container's own sshd (its banner proves the bytes went through); the remote forward is
/// reached from a shell on the server with busybox nc.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local OpenSSH container"]
async fn integration_port_forwards() {
    use crate::db::models::{ForwardKind, PortForward};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let free = || {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    };
    let (local_port, socks_port) = (free(), free());
    // The service here that the remote forward leads to.
    let service = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let service_port = service.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = service.accept().await {
            let _ = s.write_all(b"np-from-here\n").await;
        }
    });
    let forward = |kind, bind_port, target_host: &str, target_port, enabled| PortForward {
        kind,
        bind_address: if kind == ForwardKind::Remote {
            "localhost"
        } else {
            "127.0.0.1"
        }
        .into(),
        bind_port,
        target_host: target_host.into(),
        target_port,
        enabled,
    };
    let mut conn = connection(CryptoProfile::Modern);
    conn.port_forwards = vec![
        forward(ForwardKind::Local, local_port, "127.0.0.1", 22, true),
        forward(ForwardKind::Dynamic, socks_port, "", 0, true),
        forward(ForwardKind::Remote, 0, "127.0.0.1", service_port, true),
        forward(ForwardKind::Local, free(), "127.0.0.1", 22, false),
    ];

    let manager = Arc::new(SessionManager::default());
    let capture = Arc::new(Capture::default());
    let id = Uuid::new_v4();
    manager
        .open_ssh(
            capture.clone(),
            Arc::new(Db::open_in_memory().unwrap()),
            OpenParams {
                id,
                connection: conn,
                secret: Some(Zeroizing::new("nightprowl".into())),
                cols: 80,
                rows: 24,
                jump_hosts: Vec::new(),
            },
        )
        .unwrap();
    assert!(wait_for(&capture, |c| c.has(":hostkey")).await);
    manager.answer_host_key(id, true).unwrap();
    assert!(
        wait_for(&capture, |c| c.states().iter().any(|s| s == "connected")).await,
        "not connected: {:?}",
        capture.events.lock().unwrap()
    );

    // The disabled forward is not started; the others all are.
    let status = capture.last_status();
    let forwards = status["forwards"].as_array().unwrap().clone();
    assert_eq!(forwards.len(), 3, "{forwards:?}");
    assert!(
        forwards.iter().all(|f| f["error"].is_null()),
        "{forwards:?}"
    );
    let remote_listen = forwards[2]["listen"].as_str().unwrap();
    let remote_port: u16 = remote_listen.rsplit_once(':').unwrap().1.parse().unwrap();
    assert_ne!(remote_port, 0);

    // Local forward.
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", local_port))
        .await
        .unwrap();
    assert!(
        read_until(&mut s, "SSH-2.0-")
            .await
            .contains("SSH-2.0-OpenSSH")
    );

    // SOCKS5, by name.
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", socks_port))
        .await
        .unwrap();
    s.write_all(&[5, 1, 0]).await.unwrap();
    let mut greeting = [0u8; 2];
    s.read_exact(&mut greeting).await.unwrap();
    assert_eq!(greeting, [5, 0]);
    let mut req = vec![5, 1, 0, 3, 9];
    req.extend_from_slice(b"localhost");
    req.extend_from_slice(&22u16.to_be_bytes());
    s.write_all(&req).await.unwrap();
    let mut answer = [0u8; 10];
    s.read_exact(&mut answer).await.unwrap();
    assert_eq!(answer[..2], [5, 0]);
    assert!(
        read_until(&mut s, "SSH-2.0-")
            .await
            .contains("SSH-2.0-OpenSSH")
    );

    // SOCKS5 to a closed port: refused, not hung.
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", socks_port))
        .await
        .unwrap();
    s.write_all(&[5, 1, 0]).await.unwrap();
    s.read_exact(&mut greeting).await.unwrap();
    s.write_all(&[5, 1, 0, 1, 127, 0, 0, 1, 0, 1])
        .await
        .unwrap();
    s.read_exact(&mut answer).await.unwrap();
    assert_eq!(answer[..2], [5, 5]);

    // Remote forward, from the server's side.
    manager
        .input(id, format!("nc 127.0.0.1 {remote_port}\n").into_bytes())
        .unwrap();
    assert!(
        wait_for(&capture, |c| c.output().contains("np-from-here")).await,
        "remote forward did not reach here: {}",
        capture.output()
    );
    assert!(capture.output().contains("Remote forward localhost:"));

    // Closing the session stops the listeners.
    manager.close(id).unwrap();
    assert!(wait_for(&capture, |c| c.states().iter().any(|s| s == "closed")).await);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", local_port))
            .await
            .is_err()
    );
}

/// Telnet inside an SSH tunnel. The container has no Telnet server, but its SSH server on
/// port 22 greets with a banner, which only the far end of the tunnel can reach.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the OpenSSH test container (tests/sshd/Dockerfile)"]
async fn integration_telnet_through_ssh_tunnel() {
    let manager = Arc::new(SessionManager::default());
    let capture = Arc::new(Capture::default());
    let db = Arc::new(Db::open_in_memory().unwrap());
    let id = Uuid::new_v4();
    let mut tunnel = connection(CryptoProfile::Modern);
    tunnel.name = "tunnel".into();
    let mut target = connection(CryptoProfile::Modern);
    target.protocol = crate::db::models::Protocol::Telnet;
    target.port = 22;
    manager
        .open_terminal(
            capture.clone(),
            db,
            OpenParams {
                id,
                connection: target,
                secret: None,
                cols: 80,
                rows: 24,
                jump_hosts: vec![super::JumpHop {
                    connection: tunnel,
                    secret: Some(Zeroizing::new("nightprowl".into())),
                }],
            },
        )
        .unwrap();
    assert!(wait_for(&capture, |c| c.states().contains(&"hostKey".to_owned())).await);
    manager.answer_host_key(id, true).unwrap();
    assert!(
        wait_for(&capture, |c| c.output().starts_with("SSH-2.0-")).await,
        "{:?} {:?}",
        capture.states(),
        capture.output()
    );
    assert_eq!(capture.last_status()["jumpHosts"][0]["name"], "tunnel");
    manager.close(id).unwrap();
    assert!(wait_for(&capture, |c| c.last_status()["state"] == "closed").await);
}
