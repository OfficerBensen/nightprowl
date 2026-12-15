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

    fn output(&self) -> String {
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
            },
        )
        .unwrap();
    assert!(wait_for(&capture, |c| c.has(":hostkey")).await);
    manager.answer_host_key(id, false).unwrap();
    assert!(wait_for(&capture, |c| c.states().iter().any(|s| s == "error")).await);
    assert_eq!(capture.last_status()["error"]["kind"], "host_key_rejected");
}
