//! Opens the TCP connection of a VNC or Telnet session: directly, or as a `direct-tcpip`
//! channel from the last hop of an SSH tunnel.

use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;

use crate::ssh::client::{SessionError, Via};

const TCP_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

pub trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}
pub type BoxStream = Box<dyn Stream>;

pub async fn open_stream(
    host: &str,
    port: u16,
    via: Option<&Via<'_>>,
) -> Result<BoxStream, SessionError> {
    let Some(via) = via else {
        let tcp = tokio::time::timeout(TCP_CONNECT_TIMEOUT, TcpStream::connect((host, port)))
            .await
            .map_err(|_| SessionError::new("network", "the connection timed out"))?
            .map_err(|e| SessionError::new("network", format!("could not connect: {e}")))?;
        let _ = tcp.set_nodelay(true);
        return Ok(Box::new(tcp));
    };
    let channel = tokio::time::timeout(
        TCP_CONNECT_TIMEOUT,
        via.handle
            .channel_open_direct_tcpip(host, u32::from(port), "0.0.0.0", 0),
    )
    .await
    .map_err(|_| {
        SessionError::new(
            "network",
            format!(
                "timed out connecting to {host}:{port} through SSH tunnel '{}'",
                via.name
            ),
        )
    })?
    .map_err(|e| {
        SessionError::new(
            "network",
            format!(
                "SSH tunnel '{}' could not connect to {host}:{port}: {e}",
                via.name
            ),
        )
    })?;
    Ok(Box::new(channel.into_stream()))
}
