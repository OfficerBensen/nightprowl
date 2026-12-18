//! The server side of a SOCKS5 handshake (RFC 1928), for dynamic port forwards: no
//! authentication and CONNECT only. The destination the client names is opened as a
//! `direct-tcpip` channel through the SSH server; the proxy never connects anywhere itself.
//!
//! SOCKS4 and the BIND / UDP ASSOCIATE commands are refused. A dynamic forward listens on
//! loopback unless the user chose another address, because SOCKS5 without authentication
//! lets anyone who can reach the port use the SSH server.

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const VERSION: u8 = 5;
const NO_AUTH: u8 = 0x00;
const NO_ACCEPTABLE_METHOD: u8 = 0xFF;
const CMD_CONNECT: u8 = 0x01;
const ATYP_IPV4: u8 = 0x01;
const ATYP_DOMAIN: u8 = 0x03;
const ATYP_IPV6: u8 = 0x04;

/// SOCKS5 reply codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Reply {
    Succeeded = 0x00,
    GeneralFailure = 0x01,
    ConnectionRefused = 0x05,
    CommandNotSupported = 0x07,
    AddressTypeNotSupported = 0x08,
}

fn protocol_error(msg: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, msg.to_owned())
}

/// Reads the client's greeting and CONNECT request. Returns the destination host (an
/// address or a name) and port. On a request we refuse, the refusal is sent before the
/// error is returned.
pub async fn accept<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut S,
) -> std::io::Result<(String, u16)> {
    let mut head = [0u8; 2];
    s.read_exact(&mut head).await?;
    if head[0] != VERSION {
        return Err(protocol_error("not a SOCKS5 client"));
    }
    let mut methods = vec![0u8; usize::from(head[1])];
    s.read_exact(&mut methods).await?;
    if !methods.contains(&NO_AUTH) {
        s.write_all(&[VERSION, NO_ACCEPTABLE_METHOD]).await?;
        return Err(protocol_error(
            "the SOCKS client wants authentication, which is not offered",
        ));
    }
    s.write_all(&[VERSION, NO_AUTH]).await?;

    let mut req = [0u8; 4];
    s.read_exact(&mut req).await?;
    if req[0] != VERSION {
        return Err(protocol_error("bad SOCKS5 request"));
    }
    if req[1] != CMD_CONNECT {
        reply(s, Reply::CommandNotSupported).await?;
        return Err(protocol_error("only SOCKS5 CONNECT is supported"));
    }
    let host = match req[3] {
        ATYP_IPV4 => {
            let mut a = [0u8; 4];
            s.read_exact(&mut a).await?;
            std::net::Ipv4Addr::from(a).to_string()
        }
        ATYP_IPV6 => {
            let mut a = [0u8; 16];
            s.read_exact(&mut a).await?;
            std::net::Ipv6Addr::from(a).to_string()
        }
        ATYP_DOMAIN => {
            let mut len = [0u8; 1];
            s.read_exact(&mut len).await?;
            let mut name = vec![0u8; usize::from(len[0])];
            s.read_exact(&mut name).await?;
            match String::from_utf8(name) {
                Ok(n) if !n.is_empty() && !n.chars().any(|c| c.is_control()) => n,
                _ => {
                    reply(s, Reply::GeneralFailure).await?;
                    return Err(protocol_error("bad SOCKS5 host name"));
                }
            }
        }
        _ => {
            reply(s, Reply::AddressTypeNotSupported).await?;
            return Err(protocol_error("unknown SOCKS5 address type"));
        }
    };
    let mut port = [0u8; 2];
    s.read_exact(&mut port).await?;
    Ok((host, u16::from_be_bytes(port)))
}

/// Sends the answer to a CONNECT request. The bound address is not meaningful through
/// SSH, so it is always 0.0.0.0:0.
pub async fn reply<S: AsyncWrite + Unpin>(s: &mut S, code: Reply) -> std::io::Result<()> {
    s.write_all(&[VERSION, code as u8, 0, ATYP_IPV4, 0, 0, 0, 0, 0, 0])
        .await?;
    s.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn run(client_bytes: &[u8]) -> (std::io::Result<(String, u16)>, Vec<u8>) {
        let (mut client, mut server) = tokio::io::duplex(1024);
        client.write_all(client_bytes).await.unwrap();
        let result = accept(&mut server).await;
        drop(server);
        let mut answer = Vec::new();
        client.read_to_end(&mut answer).await.unwrap();
        (result, answer)
    }

    #[tokio::test]
    async fn connect_by_name_ipv4_and_ipv6() {
        let mut by_name = vec![5, 1, 0, 5, 1, 0, 3, 6];
        by_name.extend_from_slice(b"ex.com");
        by_name.extend_from_slice(&[0, 80]);
        let (r, answer) = run(&by_name).await;
        assert_eq!(r.unwrap(), ("ex.com".to_owned(), 80));
        assert_eq!(answer, [5, 0]);

        let (r, _) = run(&[5, 1, 0, 5, 1, 0, 1, 10, 0, 0, 1, 0x1F, 0x90]).await;
        assert_eq!(r.unwrap(), ("10.0.0.1".to_owned(), 8080));

        let mut v6 = vec![5, 2, 2, 0, 5, 1, 0, 4];
        v6.extend_from_slice(&std::net::Ipv6Addr::LOCALHOST.octets());
        v6.extend_from_slice(&[0, 22]);
        let (r, _) = run(&v6).await;
        assert_eq!(r.unwrap(), ("::1".to_owned(), 22));
    }

    #[tokio::test]
    async fn refusals_are_answered() {
        // Wants username/password only.
        let (r, answer) = run(&[5, 1, 2]).await;
        assert!(r.is_err());
        assert_eq!(answer, [5, 0xFF]);

        // BIND.
        let (r, answer) = run(&[5, 1, 0, 5, 2, 0, 1, 1, 2, 3, 4, 0, 1]).await;
        assert!(r.is_err());
        assert_eq!(answer[2..4], [5, 7]);

        // Unknown address type.
        let (r, answer) = run(&[5, 1, 0, 5, 1, 0, 9]).await;
        assert!(r.is_err());
        assert_eq!(answer[2..4], [5, 8]);

        // A control character in the name.
        let (r, answer) = run(&[5, 1, 0, 5, 1, 0, 3, 2, b'a', b'\n', 0, 80]).await;
        assert!(r.is_err());
        assert_eq!(answer[2..4], [5, 1]);

        // SOCKS4 gets nothing back.
        let (r, answer) = run(&[4, 1, 0, 80, 1, 2, 3, 4, 0]).await;
        assert!(r.is_err());
        assert!(answer.is_empty());
    }

    #[tokio::test]
    async fn reply_layout() {
        let mut out = Vec::new();
        reply(&mut out, Reply::ConnectionRefused).await.unwrap();
        assert_eq!(out, [5, 5, 0, 1, 0, 0, 0, 0, 0, 0]);
    }
}
