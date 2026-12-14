//! SSH connect and user authentication on russh. The server's host key is checked
//! against the known_hosts store inside the handshake; unknown or changed keys are put
//! to the user through `HostKeyGate::ask` and rejected unless the user accepts.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::client::{self, Handle, Session};
use russh::keys::agent::client::{AgentClient, AgentStream};
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{MethodSet, Names};
use serde::Serialize;
use tokio::sync::oneshot;
use zeroize::Zeroizing;

use super::profile;
use crate::db::Db;
use crate::db::known_hosts::{self, HostKeyStatus};
use crate::db::models::{AuthMethod, Connection};

const TCP_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Covers the whole handshake, including the time the user takes to answer a host-key
/// prompt.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(6 * 60);
const HOST_KEY_PROMPT_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// OpenSSH servers default to MaxAuthTries 6; leave room for other methods.
const MAX_AGENT_KEYS: usize = 5;

/// A session failure as shown to the user. `kind` lets the frontend react (prompt for a
/// password, offer reconnect). Messages never contain secrets.
#[derive(Debug, Clone, Serialize)]
pub struct SessionError {
    pub kind: &'static str,
    pub message: String,
}

impl SessionError {
    pub fn new(kind: &'static str, message: impl Into<String>) -> Self {
        SessionError {
            kind,
            message: message.into(),
        }
    }
}

/// Algorithms negotiated in the key exchange, for the tab's info panel and the log.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NegotiatedAlgorithms {
    pub kex: String,
    pub host_key: String,
    pub cipher_client_to_server: String,
    pub cipher_server_to_client: String,
    pub mac_client_to_server: String,
    pub mac_server_to_client: String,
    pub strict_kex: bool,
}

impl From<&Names> for NegotiatedAlgorithms {
    fn from(n: &Names) -> Self {
        NegotiatedAlgorithms {
            kex: n.kex.as_ref().to_owned(),
            host_key: n.key.to_string(),
            cipher_client_to_server: n.client_cipher.as_ref().to_owned(),
            cipher_server_to_client: n.server_cipher.as_ref().to_owned(),
            mac_client_to_server: n.client_mac.as_ref().to_owned(),
            mac_server_to_client: n.server_mac.as_ref().to_owned(),
            strict_kex: n.strict_kex(),
        }
    }
}

/// What the user is asked when a host key is not trusted yet.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyRequest {
    /// "unknown" (first connect) or "changed".
    pub status: &'static str,
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    pub fingerprint: String,
    pub known_fingerprints: Vec<String>,
}

pub type AskFn = dyn Fn(HostKeyRequest) -> oneshot::Receiver<bool> + Send + Sync;

/// Host-key policy for one connection attempt.
pub struct HostKeyGate {
    pub db: Arc<Db>,
    pub host: String,
    pub port: u16,
    /// Shows the prompt; the receiver yields the user's answer. A dropped sender means
    /// "reject".
    pub ask: Box<AskFn>,
    /// Set when the key was rejected, to explain the handshake failure.
    rejection: Mutex<Option<SessionError>>,
}

impl HostKeyGate {
    pub fn new(db: Arc<Db>, host: String, port: u16, ask: Box<AskFn>) -> Self {
        HostKeyGate {
            db,
            host,
            port,
            ask,
            rejection: Mutex::new(None),
        }
    }

    fn reject(&self, err: SessionError) -> bool {
        tracing::warn!(host = %self.host, port = self.port, reason = %err.message, "host key rejected");
        if let Ok(mut slot) = self.rejection.lock() {
            *slot = Some(err);
        }
        false
    }

    fn take_rejection(&self) -> Option<SessionError> {
        self.rejection.lock().ok().and_then(|mut s| s.take())
    }

    async fn verify(&self, key: &PublicKey) -> bool {
        let Ok(line) = key.to_openssh() else {
            return self.reject(SessionError::new(
                "host_key_rejected",
                "the server's host key could not be encoded",
            ));
        };
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        let status = match known_hosts::check(&self.db, &self.host, self.port, &line) {
            Ok(s) => s,
            Err(e) => {
                return self.reject(SessionError::new(
                    "host_key_rejected",
                    format!("could not read known hosts: {e}"),
                ));
            }
        };
        let (status_name, known_fingerprints) = match status {
            HostKeyStatus::Trusted => return true,
            HostKeyStatus::Unknown => ("unknown", Vec::new()),
            HostKeyStatus::Changed { known_fingerprints } => ("changed", known_fingerprints),
        };
        let changed = status_name == "changed";
        let rx = (self.ask)(HostKeyRequest {
            status: status_name,
            host: self.host.clone(),
            port: self.port,
            algorithm: key.algorithm().to_string(),
            fingerprint: fingerprint.clone(),
            known_fingerprints,
        });
        let accepted = matches!(
            tokio::time::timeout(HOST_KEY_PROMPT_TIMEOUT, rx).await,
            Ok(Ok(true))
        );
        if !accepted {
            let message = if changed {
                "the server's host key has changed and was not accepted"
            } else {
                "the server's host key was not accepted"
            };
            return self.reject(SessionError::new("host_key_rejected", message));
        }
        if let Err(e) = known_hosts::trust(
            &self.db,
            &self.host,
            self.port,
            &line,
            &fingerprint,
            changed,
        ) {
            return self.reject(SessionError::new(
                "host_key_rejected",
                format!("could not save the host key: {e}"),
            ));
        }
        tracing::info!(host = %self.host, port = self.port, %fingerprint, replaced = changed, "host key trusted");
        true
    }
}

/// russh callbacks for one connection.
pub struct ClientHandler {
    gate: Arc<HostKeyGate>,
    algorithms: Arc<Mutex<Option<NegotiatedAlgorithms>>>,
}

impl client::Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        match server_public_key {
            PublicKeyOrCertificate::PublicKey { key, .. } => Ok(self.gate.verify(key).await),
            // No host certificate algorithms are offered, so this is unexpected.
            PublicKeyOrCertificate::Certificate(_) => Ok(self.gate.reject(SessionError::new(
                "host_key_rejected",
                "host certificates are not supported",
            ))),
        }
    }

    async fn kex_done(
        &mut self,
        _shared_secret: Option<&[u8]>,
        names: &Names,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Ok(mut slot) = self.algorithms.lock() {
            *slot = Some(NegotiatedAlgorithms::from(names));
        }
        Ok(())
    }
}

pub struct Connected {
    pub handle: Handle<ClientHandler>,
    pub algorithms: Option<NegotiatedAlgorithms>,
}

fn network_error(e: impl std::fmt::Display) -> SessionError {
    SessionError::new("network", e.to_string())
}

/// Opens TCP, runs the key exchange (with host-key verification) and returns the
/// unauthenticated handle.
pub async fn connect(conn: &Connection, gate: Arc<HostKeyGate>) -> Result<Connected, SessionError> {
    let preferred = profile::preferred(conn.crypto_profile)
        .map_err(|e| SessionError::new("unsupported", e.to_string()))?;
    let config = Arc::new(client::Config {
        preferred,
        keepalive_interval: Some(Duration::from_secs(30)),
        keepalive_max: 3,
        nodelay: true,
        ..Default::default()
    });

    let socket = tokio::time::timeout(
        TCP_CONNECT_TIMEOUT,
        tokio::net::TcpStream::connect((conn.host.as_str(), conn.port)),
    )
    .await
    .map_err(|_| {
        network_error(format!(
            "timed out connecting to {}:{}",
            conn.host, conn.port
        ))
    })?
    .map_err(|e| {
        network_error(format!(
            "could not connect to {}:{}: {e}",
            conn.host, conn.port
        ))
    })?;
    let _ = socket.set_nodelay(true);

    let algorithms = Arc::new(Mutex::new(None));
    let handler = ClientHandler {
        gate: gate.clone(),
        algorithms: algorithms.clone(),
    };
    let handle = match tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        client::connect_stream(config, socket, handler),
    )
    .await
    {
        Ok(Ok(h)) => h,
        Ok(Err(e)) => {
            return Err(gate.take_rejection().unwrap_or_else(|| match e {
                russh::Error::NoCommonAlgo { .. } => SessionError::new(
                    "negotiation",
                    format!(
                        "no algorithm in common with the server ({e}); the server may need the Legacy profile"
                    ),
                ),
                other => SessionError::new("protocol", format!("SSH handshake failed: {other}")),
            }));
        }
        Err(_) => return Err(network_error("timed out during the SSH handshake")),
    };
    let algorithms = algorithms.lock().ok().and_then(|a| a.clone());
    Ok(Connected { handle, algorithms })
}

fn auth_failed(what: &str, remaining: &MethodSet) -> SessionError {
    let methods: Vec<&str> = remaining.iter().map(<&str>::from).collect();
    let hint = if methods.is_empty() {
        String::new()
    } else {
        format!(" (server accepts: {})", methods.join(", "))
    };
    SessionError::new("auth_failed", format!("{what} was rejected{hint}"))
}

fn check(result: russh::client::AuthResult, what: &str) -> Result<(), SessionError> {
    match result {
        russh::client::AuthResult::Success => Ok(()),
        russh::client::AuthResult::Failure {
            remaining_methods, ..
        } => Err(auth_failed(what, &remaining_methods)),
    }
}

/// RSA signatures always use SHA-2: SHA-1 (`ssh-rsa`) is not in any modern profile.
async fn rsa_hash(handle: &Handle<ClientHandler>) -> Result<Option<HashAlg>, SessionError> {
    match handle.best_supported_rsa_hash().await {
        Ok(Some(Some(h))) => Ok(Some(h)),
        Ok(Some(None)) => Err(SessionError::new(
            "negotiation",
            "the server only accepts SHA-1 RSA signatures (ssh-rsa); use the Legacy profile",
        )),
        // No server-sig-algs extension: try SHA-256, which every OpenSSH >= 7.2 accepts.
        Ok(None) | Err(_) => Ok(Some(HashAlg::Sha256)),
    }
}

/// Authenticates with the connection's auth method. `secret` is the password or key
/// passphrase (from the keyring or a prompt), if any.
pub async fn authenticate(
    handle: &mut Handle<ClientHandler>,
    conn: &Connection,
    secret: Option<Zeroizing<String>>,
) -> Result<(), SessionError> {
    let user = conn.username.as_str();
    if user.is_empty() {
        return Err(SessionError::new(
            "invalid",
            "a username is required for SSH",
        ));
    }
    match conn.auth_method {
        AuthMethod::Password => {
            let Some(password) = secret else {
                return Err(SessionError::new("secret_required", "enter the password"));
            };
            // russh copies the password into its own (non-zeroized) String for the
            // request; our copy is zeroized when `password` drops.
            let result = handle
                .authenticate_password(user, password.as_str())
                .await
                .map_err(network_error)?;
            check(result, "the password")
        }
        AuthMethod::Key => {
            let path = conn
                .key_path
                .as_deref()
                .ok_or_else(|| SessionError::new("invalid", "no private key path is set"))?;
            let passphrase = secret.as_ref().map(|s| s.as_str());
            let key = match russh::keys::load_secret_key(path, passphrase) {
                Ok(k) => k,
                Err(russh::keys::Error::KeyIsEncrypted) => {
                    return Err(SessionError::new(
                        "passphrase_required",
                        "the private key is encrypted; enter its passphrase",
                    ));
                }
                Err(russh::keys::Error::IO(e)) => {
                    return Err(SessionError::new(
                        "key_error",
                        format!("could not read the private key file: {e}"),
                    ));
                }
                Err(_) if passphrase.is_some() => {
                    return Err(SessionError::new(
                        "passphrase_required",
                        "could not decrypt the private key; check the passphrase",
                    ));
                }
                Err(e) => {
                    return Err(SessionError::new(
                        "key_error",
                        format!("could not load the private key: {e}"),
                    ));
                }
            };
            let hash = if key.algorithm().is_rsa() {
                rsa_hash(handle).await?
            } else {
                None
            };
            let result = handle
                .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
                .await
                .map_err(network_error)?;
            check(result, "the private key")
        }
        AuthMethod::Agent => authenticate_agent(handle, user).await,
        AuthMethod::SmartCard => Err(SessionError::new(
            "unsupported",
            "smart-card login is not supported yet",
        )),
        AuthMethod::None => Err(SessionError::new(
            "invalid",
            "SSH connections need an auth method",
        )),
    }
}

#[cfg(unix)]
async fn authenticate_agent(
    handle: &mut Handle<ClientHandler>,
    user: &str,
) -> Result<(), SessionError> {
    let agent = AgentClient::connect_env().await.map_err(|e| {
        SessionError::new(
            "agent_unavailable",
            format!("no SSH agent is reachable (SSH_AUTH_SOCK): {e}"),
        )
    })?;
    with_agent(handle, user, agent).await
}

#[cfg(windows)]
async fn authenticate_agent(
    handle: &mut Handle<ClientHandler>,
    user: &str,
) -> Result<(), SessionError> {
    // The Windows OpenSSH agent service first, then Pageant.
    if let Ok(agent) = AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent").await {
        return with_agent(handle, user, agent).await;
    }
    match AgentClient::connect_pageant().await {
        Ok(agent) => with_agent(handle, user, agent).await,
        Err(_) => Err(SessionError::new(
            "agent_unavailable",
            "no SSH agent is running (Windows OpenSSH agent or Pageant)",
        )),
    }
}

async fn with_agent<S>(
    handle: &mut Handle<ClientHandler>,
    user: &str,
    mut agent: AgentClient<S>,
) -> Result<(), SessionError>
where
    S: AgentStream + Unpin + Send + 'static,
{
    let identities = agent.request_identities().await.map_err(|e| {
        SessionError::new("agent_unavailable", format!("the SSH agent failed: {e}"))
    })?;
    let keys: Vec<PublicKey> = identities
        .into_iter()
        .filter_map(|id| match id {
            russh::keys::agent::AgentIdentity::PublicKey { key, .. } => Some(key),
            russh::keys::agent::AgentIdentity::Certificate { .. } => None,
        })
        .collect();
    if keys.is_empty() {
        return Err(SessionError::new(
            "auth_failed",
            "the SSH agent holds no keys",
        ));
    }
    let mut last = None;
    for key in keys.into_iter().take(MAX_AGENT_KEYS) {
        let hash = if key.algorithm().is_rsa() {
            rsa_hash(handle).await?
        } else {
            None
        };
        match handle
            .authenticate_publickey_with(user, key, hash, &mut agent)
            .await
        {
            Ok(russh::client::AuthResult::Success) => return Ok(()),
            Ok(russh::client::AuthResult::Failure {
                remaining_methods, ..
            }) => {
                last = Some(auth_failed(
                    "every key in the SSH agent",
                    &remaining_methods,
                ))
            }
            Err(e) => {
                last = Some(SessionError::new(
                    "auth_failed",
                    format!("the SSH agent could not sign: {e}"),
                ));
            }
        }
    }
    Err(last.unwrap_or_else(|| SessionError::new("auth_failed", "agent authentication failed")))
}
