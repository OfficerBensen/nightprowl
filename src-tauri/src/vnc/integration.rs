//! End-to-end test against local TigerVNC servers (see tests/vnc/Dockerfile).
//! Ignored by default: `cargo test -- --ignored vnc::integration`.
//! Override the ports with NIGHTPROWL_TEST_VNC_TLS_PORT (default 5901, VeNCrypt X509Vnc)
//! NIGHTPROWL_TEST_VNC_PLAIN_PORT (default 5902, plain VncAuth) and
//! NIGHTPROWL_TEST_VNC_ANON_PORT (default 5903, anonymous-TLS VeNCrypt + VncAuth) on 127.0.0.1.
//! The SSH tunnel test also needs the OpenSSH container (see tests/sshd/Dockerfile) on the
//! same Docker network as this one, where it reaches the VNC server as
//! NIGHTPROWL_TEST_VNC_TUNNEL_HOST (default "nightprowl-vnc", the container's name).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use uuid::Uuid;
use zeroize::Zeroizing;

use super::VncParams;
use super::input::InputEvent;
use crate::db::Db;
use crate::db::models::{AuthMethod, Connection, CryptoProfile, Protocol};
use crate::session::integration::{Capture, wait_for};
use crate::session::{JumpHop, SessionManager};

type Frames = Arc<Mutex<Vec<Vec<u8>>>>;

fn port(var: &str, default: u16) -> u16 {
    std::env::var(var)
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(default)
}

fn connection(port: u16, profile: CryptoProfile) -> Connection {
    Connection {
        id: "vnc-test".into(),
        name: "vnc-test".into(),
        protocol: Protocol::Vnc,
        host: "127.0.0.1".into(),
        port,
        username: String::new(),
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

fn open(
    manager: &Arc<SessionManager>,
    db: &Arc<Db>,
    conn: Connection,
) -> (Uuid, Arc<Capture>, Frames) {
    open_via(manager, db, conn, Vec::new())
}

fn open_via(
    manager: &Arc<SessionManager>,
    db: &Arc<Db>,
    conn: Connection,
    jump_hosts: Vec<JumpHop>,
) -> (Uuid, Arc<Capture>, Frames) {
    let capture = Arc::new(Capture::default());
    let frames: Frames = Arc::default();
    let sink = frames.clone();
    let id = Uuid::new_v4();
    manager
        .open_vnc(
            capture.clone(),
            db.clone(),
            VncParams {
                id,
                connection: conn,
                secret: Some(Zeroizing::new("nightprowl".into())),
                width: 1280,
                height: 800,
                frames: Box::new(move |msg| {
                    sink.lock().unwrap().push(msg);
                    true
                }),
                jump_hosts,
            },
        )
        .unwrap();
    (id, capture, frames)
}

async fn wait_frames(frames: &Frames, pred: impl Fn(&[u8]) -> bool) -> bool {
    for _ in 0..300 {
        if frames.lock().unwrap().iter().any(|m| pred(m)) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

async fn connected(capture: &Arc<Capture>) -> bool {
    wait_for(capture, |c| c.states().iter().any(|s| s == "connected")).await
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local TigerVNC container"]
async fn vencrypt_frames_input_resize_and_pinning() {
    let manager = Arc::new(SessionManager::default());
    let db = Arc::new(Db::open_in_memory().unwrap());
    let conn = connection(
        port("NIGHTPROWL_TEST_VNC_TLS_PORT", 5901),
        CryptoProfile::Modern,
    );
    let (id, capture, frames) = open(&manager, &db, conn.clone());

    assert!(
        wait_for(&capture, |c| c.has(":hostkey")).await,
        "no certificate prompt: {:?}",
        capture.events.lock().unwrap()
    );
    manager.answer_host_key(id, true).unwrap();
    assert!(
        connected(&capture).await,
        "{:?}",
        capture.events.lock().unwrap()
    );
    let status = capture.last_status();
    assert_eq!(status["vnc"]["security"], "VeNCrypt X509Vnc", "{status}");
    assert_eq!(status["vnc"]["encrypted"], true);
    assert_eq!(status["vnc"]["certificateTrust"], "pinned");

    assert!(
        wait_frames(&frames, |m| m[0] == 1 && m.len() > 12).await,
        "no frame data"
    );
    // The desktop follows the tab: 1280x800 was asked for at connect.
    assert!(
        wait_frames(&frames, |m| m[0] == 2
            && m[2..6] == [0x00, 0x05, 0x20, 0x03])
        .await,
        "desktop was not resized"
    );
    manager
        .vnc_input(
            id,
            vec![
                InputEvent::MouseMove { x: 100, y: 100 },
                InputEvent::Key {
                    keysym: 0x61,
                    down: true,
                },
                InputEvent::Key {
                    keysym: 0x61,
                    down: false,
                },
                InputEvent::Wheel {
                    vertical: true,
                    delta: -120,
                },
                InputEvent::ReleaseAll,
            ],
        )
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        capture.states().iter().all(|s| s != "error"),
        "{}",
        capture.last_status()
    );
    manager.close(id).unwrap();
    assert!(wait_for(&capture, |c| c.states().iter().any(|s| s == "closed")).await);

    // Pinned now: no prompt.
    let (id2, capture2, _) = open(&manager, &db, conn);
    assert!(connected(&capture2).await);
    assert!(!capture2.has(":hostkey"));
    manager.close(id2).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local TigerVNC container"]
async fn unencrypted_vnc_needs_legacy() {
    let manager = Arc::new(SessionManager::default());
    let db = Arc::new(Db::open_in_memory().unwrap());
    let port = port("NIGHTPROWL_TEST_VNC_PLAIN_PORT", 5902);

    let (_, capture, _) = open(&manager, &db, connection(port, CryptoProfile::Modern));
    assert!(wait_for(&capture, |c| c.states().iter().any(|s| s == "error")).await);
    assert_eq!(capture.last_status()["error"]["kind"], "insecure");

    let (id, capture, frames) = open(&manager, &db, connection(port, CryptoProfile::Legacy));
    assert!(connected(&capture).await, "{}", capture.last_status());
    assert_eq!(capture.last_status()["vnc"]["encrypted"], false);
    assert!(wait_frames(&frames, |m| m[0] == 1).await);
    manager.close(id).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local TigerVNC container"]
async fn anonymous_tls_is_refused_and_legacy_falls_back() {
    let manager = Arc::new(SessionManager::default());
    let db = Arc::new(Db::open_in_memory().unwrap());
    let port = port("NIGHTPROWL_TEST_VNC_ANON_PORT", 5903);

    let (_, capture, _) = open(&manager, &db, connection(port, CryptoProfile::Modern));
    assert!(wait_for(&capture, |c| c.states().iter().any(|s| s == "error")).await);
    let status = capture.last_status();
    assert_eq!(status["error"]["kind"], "insecure", "{status}");
    assert!(
        status["error"]["message"]
            .as_str()
            .unwrap()
            .contains("TLSVnc")
    );

    let (id, capture, _) = open(&manager, &db, connection(port, CryptoProfile::Legacy));
    assert!(connected(&capture).await, "{}", capture.last_status());
    assert_eq!(
        capture.last_status()["vnc"]["security"],
        "VNC authentication"
    );
    assert!(!capture.has(":hostkey"));
    manager.close(id).unwrap();
}

/// Plain VNC through an SSH tunnel: the SSH server's host key is asked about (naming it as
/// the jump host), then the VNC server is reached from there.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local TigerVNC and OpenSSH containers on one network"]
async fn integration_vnc_through_ssh_tunnel() {
    let manager = Arc::new(SessionManager::default());
    let db = Arc::new(Db::open_in_memory().unwrap());
    let mut conn = connection(5902, CryptoProfile::Legacy);
    conn.host = std::env::var("NIGHTPROWL_TEST_VNC_TUNNEL_HOST")
        .unwrap_or_else(|_| "nightprowl-vnc".into());
    let mut ssh = crate::session::integration::connection(CryptoProfile::Modern);
    ssh.name = "tunnel".into();
    let hop = JumpHop {
        connection: ssh,
        secret: Some(Zeroizing::new("nightprowl".into())),
    };
    let (id, capture, frames) = open_via(&manager, &db, conn, vec![hop]);

    assert!(
        wait_for(&capture, |c| c.has(":hostkey")).await,
        "no host key prompt: {:?}",
        capture.events.lock().unwrap()
    );
    let prompt = capture
        .events
        .lock()
        .unwrap()
        .iter()
        .find(|(n, _)| n.ends_with(":hostkey"))
        .map(|(_, v)| v.clone())
        .unwrap();
    assert_eq!(prompt["jumpHost"], "tunnel", "{prompt}");
    manager.answer_host_key(id, true).unwrap();
    assert!(
        connected(&capture).await,
        "{:?}",
        capture.events.lock().unwrap()
    );
    let vnc = capture.last_status()["vnc"].clone();
    assert_eq!(vnc["security"], "VNC authentication", "{vnc}");
    assert_eq!(vnc["encrypted"], false);
    assert_eq!(vnc["tunnel"][0]["name"], "tunnel", "{vnc}");
    assert!(wait_frames(&frames, |m| m[0] == 1).await, "no frame data");
    manager.close(id).unwrap();
    assert!(wait_for(&capture, |c| c.states().iter().any(|s| s == "closed")).await);
}
