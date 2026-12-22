//! End-to-end test against a local xrdp server (see tests/xrdp/Dockerfile).
//! Ignored by default: `cargo test -- --ignored rdp::integration`.
//! Override the target with NIGHTPROWL_TEST_RDP_PORT (default 3390 on 127.0.0.1).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use uuid::Uuid;
use zeroize::Zeroizing;

use super::RdpParams;
use super::input::InputEvent;
use crate::db::Db;
use crate::db::models::{AuthMethod, Connection, CryptoProfile, Protocol};
use crate::session::SessionManager;
use crate::session::integration::{Capture, wait_for};

type Frames = Arc<Mutex<Vec<Vec<u8>>>>;

fn connection() -> Connection {
    let port = std::env::var("NIGHTPROWL_TEST_RDP_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(3390);
    Connection {
        id: "rdp-test".into(),
        name: "rdp-test".into(),
        protocol: Protocol::Rdp,
        host: "127.0.0.1".into(),
        port,
        username: "nightprowl".into(),
        auth_method: AuthMethod::Password,
        key_path: None,
        folder_id: None,
        tags: vec![],
        notes: String::new(),
        crypto_profile: CryptoProfile::Modern,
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

fn open(manager: &Arc<SessionManager>, db: &Arc<Db>) -> (Uuid, Arc<Capture>, Frames) {
    let capture = Arc::new(Capture::default());
    let frames: Frames = Arc::default();
    let sink = frames.clone();
    let id = Uuid::new_v4();
    manager
        .open_rdp(
            capture.clone(),
            db.clone(),
            RdpParams {
                id,
                connection: connection(),
                secret: Some(Zeroizing::new("nightprowl".into())),
                width: 1024,
                height: 768,
                frames: Box::new(move |msg| {
                    sink.lock().unwrap().push(msg);
                    true
                }),
            },
        )
        .unwrap();
    (id, capture, frames)
}

fn has_message(frames: &Frames, pred: impl Fn(&[u8]) -> bool) -> bool {
    frames.lock().unwrap().iter().any(|m| pred(m))
}

async fn wait_frames(frames: &Frames, pred: impl Fn(&[u8]) -> bool) -> bool {
    for _ in 0..300 {
        if has_message(frames, &pred) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local xrdp container"]
async fn desktop_frames_input_and_certificate_pinning() {
    let manager = Arc::new(SessionManager::default());
    let db = Arc::new(Db::open_in_memory().unwrap());
    let (id, capture, frames) = open(&manager, &db);

    // xrdp's certificate is self-signed: the first connect asks.
    assert!(
        wait_for(&capture, |c| c.has(":hostkey")).await,
        "no certificate prompt: {:?}",
        capture.events.lock().unwrap()
    );
    manager.answer_host_key(id, true).unwrap();
    assert!(
        wait_for(&capture, |c| c.states().iter().any(|s| s == "connected")).await,
        "not connected: {:?}",
        capture.events.lock().unwrap()
    );
    let status = capture.last_status();
    assert_eq!(status["rdp"]["security"], "TLS", "{status}");
    assert_eq!(status["rdp"]["certificateTrust"], "pinned");

    // A size message first, then desktop pixels.
    assert!(wait_frames(&frames, |m| m[0] == 2).await, "no size message");
    assert!(
        wait_frames(&frames, |m| m[0] == 1 && m.len() > 12).await,
        "no frame data"
    );

    manager
        .rdp_input(
            id,
            vec![
                InputEvent::MouseMove { x: 100, y: 100 },
                InputEvent::Key {
                    scancode: 0x1e,
                    down: true,
                },
                InputEvent::Key {
                    scancode: 0x1e,
                    down: false,
                },
                InputEvent::ReleaseAll,
            ],
        )
        .unwrap();
    manager.rdp_resize(id, 1280, 800).unwrap();
    // Resizing needs Display Control on the server; xrdp 0.10 has it.
    assert!(
        wait_frames(&frames, |m| m[0] == 2
            && m[2..6] == [0x00, 0x05, 0x20, 0x03])
        .await,
        "desktop was not resized"
    );
    assert!(
        capture.states().iter().all(|s| s != "error"),
        "{:?}",
        capture.last_status()
    );

    manager.close(id).unwrap();
    assert!(wait_for(&capture, |c| c.states().iter().any(|s| s == "closed")).await);

    // The certificate is now pinned: no prompt the second time.
    let (id2, capture2, _) = open(&manager, &db);
    assert!(wait_for(&capture2, |c| c.states().iter().any(|s| s == "connected")).await);
    assert!(!capture2.has(":hostkey"));
    manager.close(id2).unwrap();
    assert!(wait_for(&capture2, |c| c.states().iter().any(|s| s == "closed")).await);
}
