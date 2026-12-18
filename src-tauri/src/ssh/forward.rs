//! SSH port forwarding for a connected session (the connection's saved `PortForward`s).
//!
//! - Local: a listener here; each connection becomes a `direct-tcpip` channel to the
//!   target, which the server connects to.
//! - Dynamic: like local, but the target comes from a SOCKS5 handshake (see socks.rs).
//! - Remote: `tcpip-forward` asks the server to listen; each connection it gets comes
//!   back as a `forwarded-tcpip` channel, which we connect to the target from here. Only
//!   channels for a forward we asked for are accepted (`RemoteRoutes`); anything else the
//!   server opens is refused.
//!
//! Traffic is only relayed, never logged: the log records forwards starting and failing,
//! and connections being refused.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::client::{ChannelOpenHandle, Handle, Msg};
use russh::{Channel, ChannelOpenFailure};
use serde::Serialize;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

use super::client::ClientHandler;
use super::socks;
use crate::db::models::{ForwardKind, PortForward, host_port, is_loopback};

/// Most connections open at once through one forward (or all remote forwards together).
const MAX_CONNECTIONS: usize = 256;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const SOCKS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the server gets to answer a `tcpip-forward` request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// How one forward came up, for the info panel and the terminal.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForwardStatus {
    pub kind: ForwardKind,
    /// Where it listens; for a remote forward with port 0, the port the server chose.
    pub listen: String,
    /// "host:port", or "SOCKS" for a dynamic forward.
    pub target: String,
    /// Why it is not running.
    pub error: Option<String>,
}

impl ForwardStatus {
    /// The line shown in the terminal when the session starts.
    pub fn describe(&self) -> String {
        let (here, there) = match self.kind {
            ForwardKind::Local | ForwardKind::Dynamic => ("", " (on the server)"),
            ForwardKind::Remote => (" (on the server)", ""),
        };
        let what = match self.kind {
            ForwardKind::Local => "Local forward",
            ForwardKind::Remote => "Remote forward",
            ForwardKind::Dynamic => "SOCKS proxy",
        };
        let route = if self.kind == ForwardKind::Dynamic {
            format!("{}{here}", self.listen)
        } else {
            format!("{}{here} \u{2192} {}{there}", self.listen, self.target)
        };
        match &self.error {
            None => format!("{what} {route}"),
            Some(e) => format!("{what} {route} is off: {e}"),
        }
    }
}

/// A remote forward the server was asked for, and where its connections go.
struct Route {
    address: String,
    port: u32,
    target_host: String,
    target_port: u16,
}

/// The remote forwards of one SSH connection. Empty (everything refused) unless the
/// session asked for some.
#[derive(Default)]
pub struct RemoteRoutes {
    routes: Mutex<Vec<Route>>,
    open: Arc<AtomicUsize>,
}

impl RemoteRoutes {
    fn add(&self, address: &str, port: u32, f: &PortForward) {
        if let Ok(mut r) = self.routes.lock() {
            r.push(Route {
                address: address.to_owned(),
                port,
                target_host: f.target_host.clone(),
                target_port: f.target_port,
            });
        }
    }

    fn remove(&self, address: &str, port: u32) {
        if let Ok(mut r) = self.routes.lock() {
            r.retain(|x| !(x.port == port && x.address == address));
        }
    }

    /// Where a `forwarded-tcpip` channel for `address:port` goes. The port must match a
    /// forward we asked for; the address too, unless only one forward has that port
    /// (servers report the address as they understood it).
    fn find(&self, address: &str, port: u32) -> Option<(String, u16)> {
        let routes = self.routes.lock().ok()?;
        let mut same_port = routes.iter().filter(|r| r.port == port);
        let first = same_port.next()?;
        let pick = if same_port.next().is_none() {
            first
        } else {
            routes
                .iter()
                .find(|r| r.port == port && r.address.eq_ignore_ascii_case(address))?
        };
        Some((pick.target_host.clone(), pick.target_port))
    }

    /// Handles a `forwarded-tcpip` channel the server opened (from the russh handler).
    pub(crate) async fn accept(
        &self,
        channel: Channel<Msg>,
        connected_address: &str,
        connected_port: u32,
        reply: ChannelOpenHandle,
    ) {
        let Some((host, port)) = self.find(connected_address, connected_port) else {
            tracing::warn!(
                port = connected_port,
                "server opened a forwarded connection that was not requested"
            );
            reply
                .reject(ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return;
        };
        let Some(slot) = Slot::take(&self.open) else {
            tracing::warn!("too many remote-forwarded connections; refusing one");
            reply.reject(ChannelOpenFailure::ResourceShortage).await;
            return;
        };
        tokio::spawn(async move {
            let _slot = slot;
            match connect_target(&host, port).await {
                Ok(mut local) => {
                    reply.accept().await;
                    let mut remote = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut local, &mut remote).await;
                }
                Err(e) => {
                    tracing::debug!(target = %host_port(&host, port), error = %e, "remote forward could not connect here");
                    reply.reject(ChannelOpenFailure::ConnectFailed).await;
                }
            }
        });
    }
}

/// One of `MAX_CONNECTIONS`; given back when dropped.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn take(count: &Arc<AtomicUsize>) -> Option<Self> {
        if count.fetch_add(1, Ordering::AcqRel) < MAX_CONNECTIONS {
            Some(Slot(count.clone()))
        } else {
            count.fetch_sub(1, Ordering::AcqRel);
            None
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

async fn connect_target(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let s = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host, port)))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out"))??;
    let _ = s.set_nodelay(true);
    Ok(s)
}

/// The running forwards of a session; dropping it stops the listeners and the
/// connections going through them.
#[derive(Default)]
pub struct Forwards {
    tasks: Vec<JoinHandle<()>>,
}

impl Drop for Forwards {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

/// The address to bind for a listen address typed by the user ("*" means every one).
fn bind_host(address: &str) -> &str {
    match address {
        "*" => "0.0.0.0",
        a => a.trim_start_matches('[').trim_end_matches(']'),
    }
}

/// Starts the enabled forwards on an authenticated connection. A forward that cannot
/// start is reported in its status; the others still run.
pub async fn start(
    handle: &Arc<Handle<ClientHandler>>,
    routes: &Arc<RemoteRoutes>,
    forwards: &[PortForward],
) -> (Forwards, Vec<ForwardStatus>) {
    let mut running = Forwards::default();
    let mut statuses = Vec::new();
    for f in forwards.iter().filter(|f| f.enabled) {
        let mut status = ForwardStatus {
            kind: f.kind,
            listen: f.listen_label(),
            target: f.target_label(),
            error: None,
        };
        match f.kind {
            ForwardKind::Local | ForwardKind::Dynamic => {
                match TcpListener::bind((bind_host(&f.bind_address), f.bind_port)).await {
                    Ok(listener) => {
                        if !is_loopback(&f.bind_address) {
                            tracing::warn!(listen = %status.listen, "port forward listens beyond this computer");
                        }
                        let target = (f.kind == ForwardKind::Local)
                            .then(|| (f.target_host.clone(), f.target_port));
                        running
                            .tasks
                            .push(tokio::spawn(serve(listener, handle.clone(), target)));
                    }
                    Err(e) => status.error = Some(format!("could not listen here: {e}")),
                }
            }
            ForwardKind::Remote => {
                status.error = request_remote(handle, routes, f, &mut status.listen)
                    .await
                    .err();
            }
        }
        match &status.error {
            None => {
                tracing::info!(kind = f.kind.as_str(), listen = %status.listen, target = %status.target, "port forward on")
            }
            Some(e) => {
                tracing::warn!(kind = f.kind.as_str(), listen = %status.listen, error = %e, "port forward failed")
            }
        }
        statuses.push(status);
    }
    (running, statuses)
}

/// Asks the server to listen for a remote forward; `listen` gets the port it chose.
async fn request_remote(
    handle: &Handle<ClientHandler>,
    routes: &RemoteRoutes,
    f: &PortForward,
    listen: &mut String,
) -> Result<(), String> {
    let fixed = u32::from(f.bind_port);
    // A fixed port is routed before the request, so no early connection is refused.
    if fixed != 0 {
        routes.add(&f.bind_address, fixed, f);
    }
    let answer = tokio::time::timeout(
        REQUEST_TIMEOUT,
        handle.tcpip_forward(f.bind_address.clone(), fixed),
    )
    .await;
    let port = match answer {
        Ok(Ok(chosen)) if fixed == 0 => {
            if chosen == 0 {
                return Err("the server did not say which port it chose".into());
            }
            routes.add(&f.bind_address, chosen, f);
            chosen
        }
        Ok(Ok(_)) => fixed,
        Ok(Err(e)) => {
            routes.remove(&f.bind_address, fixed);
            return Err(match e {
                russh::Error::RequestDenied => {
                    "the server refused it (AllowTcpForwarding is off, or the port is in use)"
                        .into()
                }
                other => format!("the request failed: {other}"),
            });
        }
        Err(_) => {
            routes.remove(&f.bind_address, fixed);
            return Err("the server did not answer".into());
        }
    };
    if let Ok(p) = u16::try_from(port) {
        *listen = host_port(&f.bind_address, p);
    }
    Ok(())
}

/// Accepts connections on a local or dynamic forward's listener. `target` is set for a
/// local forward; a dynamic one reads it from the SOCKS handshake.
async fn serve(
    listener: TcpListener,
    handle: Arc<Handle<ClientHandler>>,
    target: Option<(String, u16)>,
) {
    let mut conns = JoinSet::new();
    loop {
        let (stream, peer) = match listener.accept().await {
            Ok(x) => x,
            Err(e) => {
                tracing::debug!(error = %e, "port forward accept failed");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        while conns.try_join_next().is_some() {}
        if handle.is_closed() {
            break;
        }
        if conns.len() >= MAX_CONNECTIONS {
            tracing::warn!("too many connections through a port forward; refusing one");
            continue;
        }
        let handle = handle.clone();
        let target = target.clone();
        conns.spawn(async move {
            let _ = stream.set_nodelay(true);
            match target {
                Some((host, port)) => relay_local(stream, peer, &handle, &host, port).await,
                None => relay_socks(stream, peer, &handle).await,
            }
        });
    }
}

async fn open_channel(
    handle: &Handle<ClientHandler>,
    host: &str,
    port: u16,
    peer: SocketAddr,
) -> Result<Channel<Msg>, russh::Error> {
    tokio::time::timeout(
        CONNECT_TIMEOUT,
        handle.channel_open_direct_tcpip(
            host,
            u32::from(port),
            peer.ip().to_string(),
            u32::from(peer.port()),
        ),
    )
    .await
    .unwrap_or(Err(russh::Error::ConnectionTimeout))
}

async fn relay_local(
    mut stream: TcpStream,
    peer: SocketAddr,
    handle: &Handle<ClientHandler>,
    host: &str,
    port: u16,
) {
    match open_channel(handle, host, port, peer).await {
        Ok(channel) => {
            let mut remote = channel.into_stream();
            let _ = tokio::io::copy_bidirectional(&mut stream, &mut remote).await;
        }
        Err(e) => {
            tracing::debug!(target = %host_port(host, port), error = %e, "the server could not open a forwarded connection");
        }
    }
}

async fn relay_socks(mut stream: TcpStream, peer: SocketAddr, handle: &Handle<ClientHandler>) {
    let (host, port) =
        match tokio::time::timeout(SOCKS_HANDSHAKE_TIMEOUT, socks::accept(&mut stream)).await {
            Ok(Ok(dest)) => dest,
            Ok(Err(e)) => {
                tracing::debug!(error = %e, "SOCKS handshake refused");
                return;
            }
            Err(_) => return,
        };
    match open_channel(handle, &host, port, peer).await {
        Ok(channel) => {
            if socks::reply(&mut stream, socks::Reply::Succeeded)
                .await
                .is_err()
            {
                return;
            }
            let mut remote = channel.into_stream();
            let _ = tokio::io::copy_bidirectional(&mut stream, &mut remote).await;
        }
        Err(e) => {
            let code = match e {
                russh::Error::ChannelOpenFailure(_) => socks::Reply::ConnectionRefused,
                _ => socks::Reply::GeneralFailure,
            };
            let _ = socks::reply(&mut stream, code).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::models::tests::forward;

    #[test]
    fn remote_routes_match_requested_forwards_only() {
        let routes = RemoteRoutes::default();
        assert_eq!(routes.find("localhost", 8080), None);
        routes.add(
            "localhost",
            8080,
            &forward(ForwardKind::Remote, "", 8080, "web:80"),
        );
        // One forward on the port: the address the server reports does not matter.
        assert_eq!(routes.find("127.0.0.1", 8080), Some(("web".into(), 80)));
        assert_eq!(routes.find("localhost", 8081), None);
        // Two on the same port: the address decides.
        routes.add(
            "0.0.0.0",
            8080,
            &forward(ForwardKind::Remote, "", 8080, "api:81"),
        );
        assert_eq!(routes.find("0.0.0.0", 8080), Some(("api".into(), 81)));
        assert_eq!(routes.find("LOCALHOST", 8080), Some(("web".into(), 80)));
        assert_eq!(routes.find("10.0.0.1", 8080), None);
        routes.remove("0.0.0.0", 8080);
        assert_eq!(routes.find("10.0.0.1", 8080), Some(("web".into(), 80)));
    }

    #[test]
    fn slots_are_limited_and_given_back() {
        let count = Arc::new(AtomicUsize::new(MAX_CONNECTIONS - 1));
        let slot = Slot::take(&count).unwrap();
        assert!(Slot::take(&count).is_none());
        drop(slot);
        assert!(Slot::take(&count).is_some());
    }

    #[test]
    fn status_lines() {
        let s = |kind, listen: &str, target: &str, error: Option<&str>| ForwardStatus {
            kind,
            listen: listen.into(),
            target: target.into(),
            error: error.map(Into::into),
        };
        assert_eq!(
            s(ForwardKind::Local, "127.0.0.1:8080", "db:5432", None).describe(),
            "Local forward 127.0.0.1:8080 \u{2192} db:5432 (on the server)"
        );
        assert_eq!(
            s(
                ForwardKind::Remote,
                "localhost:40001",
                "localhost:3000",
                None
            )
            .describe(),
            "Remote forward localhost:40001 (on the server) \u{2192} localhost:3000"
        );
        assert_eq!(
            s(
                ForwardKind::Dynamic,
                "127.0.0.1:1080",
                "SOCKS",
                Some("in use")
            )
            .describe(),
            "SOCKS proxy 127.0.0.1:1080 is off: in use"
        );
        assert_eq!(bind_host("*"), "0.0.0.0");
        assert_eq!(bind_host("[::1]"), "::1");
    }
}
