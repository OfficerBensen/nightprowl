//! Telnet sessions, for network gear and other devices that offer nothing better. One tokio
//! task per session, started by `SessionManager::open_terminal`.
//!
//! Telnet has no encryption and does not identify the server: whatever is typed, passwords
//! included, can be read and changed on the way. The editor and the tab say so. As for VNC,
//! a connection whose `jump_host_id` names a saved SSH connection goes through it, which
//! leaves only the stretch from the SSH server to the device in the clear.

mod protocol;

use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt, WriteHalf};
use tokio::sync::mpsc;

use crate::db::Db;
use crate::net::{self, BoxStream};
use crate::session::utf8::Utf8Decoder;
use crate::session::{
    Emitter, OpenParams, Replies, SessionCmd, SessionStatus, Tunnel, closed_early,
};
use crate::ssh::client::{CardAuth, SessionError};
use protocol::Telnet;

pub(crate) async fn run(
    emit: Arc<Emitter>,
    db: Arc<Db>,
    params: OpenParams,
    mut rx: mpsc::UnboundedReceiver<SessionCmd>,
    replies: Replies,
    cards: CardAuth,
) {
    let OpenParams {
        id,
        connection: conn,
        cols,
        rows,
        jump_hosts,
        ..
    } = params;
    emit.status(&SessionStatus::Connecting);
    tracing::info!(
        session = %id,
        connection = %conn.id,
        host = %conn.host,
        port = conn.port,
        jump_hosts = jump_hosts.len(),
        "telnet connecting"
    );

    let mut tunnel = Tunnel::default();
    let connect = async {
        tunnel
            .open(&emit, &db, &replies, &cards, jump_hosts)
            .await?;
        emit.status(&SessionStatus::Connecting);
        net::open_stream(&conn.host, conn.port, tunnel.via().as_ref()).await
    };
    let stream = tokio::select! {
        r = connect => match r {
            Ok(s) => s,
            Err(e) => {
                emit.fail(e);
                tunnel.close().await;
                return;
            }
        },
        () = closed_early(&mut rx) => {
            tracing::info!(session = %id, "telnet connect cancelled");
            emit.status(&SessionStatus::Closed { exit_status: None });
            tunnel.close().await;
            return;
        }
    };
    tracing::info!(session = %id, "telnet connected");
    emit.status(&SessionStatus::terminal_connected(tunnel.info.clone()));

    let telnet = Telnet::new(cell_count(cols), cell_count(rows));
    let ended = active_session(&emit, stream, telnet, &mut rx).await;

    // Through SSH, a lost hop shows up only as an end of stream.
    let tunnel_lost = tunnel.is_lost();
    tunnel.close().await;
    match ended {
        Ok(EndReason::Server) if tunnel_lost => {
            emit.fail(SessionError::connection_lost("the SSH tunnel was lost"));
        }
        Ok(reason) => {
            tracing::info!(session = %id, ?reason, "telnet disconnected");
            emit.status(&SessionStatus::Closed { exit_status: None });
        }
        Err(e) => emit.fail(SessionError::connection_lost(format!(
            "the connection was lost: {e}"
        ))),
    }
}

/// A terminal dimension; the session manager has already clamped it.
fn cell_count(n: u32) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

#[derive(Debug)]
enum EndReason {
    User,
    Server,
}

async fn active_session(
    emit: &Emitter,
    stream: BoxStream,
    mut telnet: Telnet,
    rx: &mut mpsc::UnboundedReceiver<SessionCmd>,
) -> std::io::Result<EndReason> {
    let (mut read, write) = tokio::io::split(stream);
    // Writes have their own task: a server that stops reading during a big paste must not
    // stop us from reading what it sends.
    let (out, out_rx) = mpsc::unbounded_channel();
    let writer = write_all(write, out_rx);
    tokio::pin!(writer);
    let send = |bytes: Vec<u8>| {
        if !bytes.is_empty() {
            let _ = out.send(bytes);
        }
    };
    let mut decoder = Utf8Decoder::default();
    let mut buf = vec![0; 16 * 1024];
    loop {
        tokio::select! {
            n = read.read(&mut buf) => {
                let n = n?;
                if n == 0 {
                    return Ok(EndReason::Server);
                }
                let got = telnet.receive(buf.get(..n).unwrap_or_default());
                send(got.reply);
                emit.data(decoder.decode(&got.show));
            }
            r = &mut writer => return Err(r),
            cmd = rx.recv() => match cmd {
                Some(SessionCmd::Input(bytes)) => {
                    let typed = telnet.typed(&bytes);
                    send(typed.send);
                    emit.data(String::from_utf8_lossy(&typed.echo).into_owned());
                }
                Some(SessionCmd::Resize { cols, rows }) => {
                    send(telnet.resize(cell_count(cols), cell_count(rows)));
                }
                Some(SessionCmd::Break) => send(telnet.send_break()),
                Some(SessionCmd::Close) | None => return Ok(EndReason::User),
            },
        }
    }
}

/// Writes what the session queues, in order; returns only when a write fails.
async fn write_all(
    mut write: WriteHalf<BoxStream>,
    mut queue: mpsc::UnboundedReceiver<Vec<u8>>,
) -> std::io::Error {
    while let Some(bytes) = queue.recv().await {
        if let Err(e) = write.write_all(&bytes).await {
            return e;
        }
    }
    // The session dropped its sender, so nobody is waiting for this.
    std::future::pending().await
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::net::{TcpListener, TcpStream};
    use uuid::Uuid;

    use super::*;
    use crate::db::models::Protocol;
    use crate::session::SessionManager;
    use crate::session::integration::{Capture, connection, wait_for};

    async fn open(manager: &Arc<SessionManager>, capture: &Arc<Capture>) -> (Uuid, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut conn = connection(crate::db::models::CryptoProfile::Modern);
        conn.protocol = Protocol::Telnet;
        conn.port = listener.local_addr().unwrap().port();
        let id = Uuid::new_v4();
        let params = OpenParams {
            id,
            connection: conn,
            secret: None,
            cols: 80,
            rows: 24,
            jump_hosts: Vec::new(),
        };
        let db = Arc::new(Db::open_in_memory().unwrap());
        manager.open_terminal(capture.clone(), db, params).unwrap();
        let (server, _) = listener.accept().await.unwrap();
        (id, server)
    }

    async fn expect(server: &mut TcpStream, want: &[u8]) {
        let mut got = vec![0; want.len()];
        tokio::time::timeout(Duration::from_secs(5), server.read_exact(&mut got))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(got, want);
    }

    #[tokio::test]
    async fn session_negotiates_types_resizes_and_ends() {
        let manager = Arc::new(SessionManager::default());
        let capture = Arc::new(Capture::default());
        let (id, mut server) = open(&manager, &capture).await;

        // DO NAWS, WILL ECHO, then a prompt.
        server
            .write_all(b"\xff\xfd\x1f\xff\xfb\x01login: ")
            .await
            .unwrap();
        expect(
            &mut server,
            b"\xff\xfb\x1f\xff\xfa\x1f\x00\x50\x00\x18\xff\xf0\xff\xfd\x01",
        )
        .await;
        assert!(wait_for(&capture, |c| c.output() == "login: ").await);

        manager.input(id, b"admin\r".to_vec()).unwrap();
        expect(&mut server, b"admin\r\0").await;
        manager.resize(id, 100, 40).unwrap();
        expect(&mut server, b"\xff\xfa\x1f\x00\x64\x00\x28\xff\xf0").await;
        manager.send_break(id).unwrap();
        expect(&mut server, b"\xff\xf3").await;
        assert_eq!(capture.output(), "login: ", "nothing is echoed here");

        drop(server);
        assert!(wait_for(&capture, |c| c.last_status()["state"] == "closed").await);
        assert_eq!(
            capture.states(),
            ["connecting", "connecting", "connected", "closed"]
        );
    }

    #[tokio::test]
    async fn a_big_paste_does_not_block_reading() {
        let manager = Arc::new(SessionManager::default());
        let capture = Arc::new(Capture::default());
        let (id, mut server) = open(&manager, &capture).await;
        server.write_all(b"\xff\xfb\x01").await.unwrap();
        expect(&mut server, b"\xff\xfd\x01").await;
        // Far more than the socket buffers hold, and the server does not read it.
        for _ in 0..32 {
            manager.input(id, vec![b'x'; 1 << 20]).unwrap();
        }
        server.write_all(b"still here").await.unwrap();
        assert!(wait_for(&capture, |c| c.output() == "still here").await);
        manager.close(id).unwrap();
        assert!(wait_for(&capture, |c| c.last_status()["state"] == "closed").await);
    }

    #[tokio::test]
    async fn a_refused_connection_is_a_network_error() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let e = net::open_stream("127.0.0.1", port, None)
            .await
            .err()
            .unwrap();
        assert_eq!(e.kind, "network");
    }
}
