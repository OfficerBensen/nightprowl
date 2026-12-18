//! SFTP end-to-end test against the local OpenSSH container (see tests/sshd/Dockerfile).
//! Ignored by default: `cargo test -- --ignored integration`.

use std::sync::Arc;

use uuid::Uuid;
use zeroize::Zeroizing;

use super::transfer::{ConflictDecision, Request, TransferManager};
use crate::db::Db;
use crate::db::models::CryptoProfile;
use crate::session::integration::{Capture, connection, wait_for};
use crate::session::{OpenParams, SessionManager};

fn transfer_state(c: &Capture, id: Uuid) -> Option<String> {
    let name = format!("transfer:{id}:status");
    c.events
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|(n, _)| *n == name)
        .and_then(|(_, v)| v["state"].as_str().map(str::to_owned))
}

fn finished(c: &Capture, id: Uuid) -> bool {
    matches!(
        transfer_state(c, id).as_deref(),
        Some("done" | "cancelled" | "error")
    )
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local OpenSSH container"]
async fn integration_sftp_round_trip() {
    let sessions = Arc::new(SessionManager::default());
    let transfers = Arc::new(TransferManager::default());
    let capture = Arc::new(Capture::default());
    let id = Uuid::new_v4();
    sessions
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
    sessions.answer_host_key(id, true).unwrap();
    assert!(wait_for(&capture, |c| c.states().iter().any(|s| s == "connected")).await);

    let sftp = sessions.sftp(id).await.unwrap();
    let home = super::home(&sftp).await.unwrap();
    assert_eq!(home, "/home/nightprowl");
    let work = format!("np-{}", Uuid::new_v4().simple());
    let remote_dir = super::mkdir(&sftp, &home, &work).await.unwrap();

    // Upload a folder with a nested file.
    let local = std::env::temp_dir().join(format!("nightprowl-sftp-{}", Uuid::new_v4()));
    std::fs::create_dir_all(local.join("up/sub")).unwrap();
    let payload: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(local.join("up/sub/data.bin"), &payload).unwrap();
    let t1 = Uuid::new_v4();
    transfers
        .start(
            capture.clone(),
            sftp.clone(),
            t1,
            Request::Upload {
                sources: vec![local.join("up")],
                remote_dir: remote_dir.clone(),
            },
        )
        .unwrap();
    assert!(wait_for(&capture, |c| finished(c, t1)).await);
    assert_eq!(transfer_state(&capture, t1).as_deref(), Some("done"));
    let listed = super::list(&sftp, &format!("{remote_dir}/up/sub"))
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].size, payload.len() as u64);

    // Download it back into a folder that already has the file: expect a question.
    let down = local.join("down");
    std::fs::create_dir_all(down.join("up/sub")).unwrap();
    std::fs::write(down.join("up/sub/data.bin"), b"old").unwrap();
    let t2 = Uuid::new_v4();
    transfers
        .start(
            capture.clone(),
            sftp.clone(),
            t2,
            Request::Download {
                sources: vec![format!("{remote_dir}/up")],
                local_dir: down.clone(),
            },
        )
        .unwrap();
    let conflict = format!("transfer:{t2}:conflict");
    assert!(wait_for(&capture, |c| c.has(&conflict)).await);
    transfers
        .answer_conflict(t2, ConflictDecision::Overwrite)
        .unwrap();
    assert!(wait_for(&capture, |c| finished(c, t2)).await);
    assert_eq!(transfer_state(&capture, t2).as_deref(), Some("done"));
    assert_eq!(
        std::fs::read(down.join("up/sub/data.bin")).unwrap(),
        payload
    );

    let _ = std::fs::remove_dir_all(&local);
    let _ = sftp
        .remove_file(format!("{remote_dir}/up/sub/data.bin"))
        .await;
    let _ = sftp.remove_dir(format!("{remote_dir}/up/sub")).await;
    let _ = sftp.remove_dir(format!("{remote_dir}/up")).await;
    let _ = sftp.remove_dir(remote_dir).await;
    sessions.close(id).unwrap();
}
