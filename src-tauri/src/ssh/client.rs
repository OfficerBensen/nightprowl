//! SSH connect and user authentication on russh. The server's host key is checked
//! against the known_hosts store inside the handshake; unknown or changed keys are put
//! to the user through `HostKeyGate::ask` and rejected unless the user accepts.
//!
//! Through jump hosts (ProxyJump), each hop is a full SSH connection of its own, opened
//! inside a `direct-tcpip` channel of the hop before it, with its own host-key check and
//! authentication; a hop only ever carries the next hop's encrypted stream.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::client::{self, Handle, Session};
use russh::keys::agent::client::{AgentClient, AgentStream};
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{MethodSet, Names};
use serde::Serialize;
use tokio::sync::oneshot;
use zeroize::Zeroizing;

use super::forward::RemoteRoutes;
use super::profile;
use super::x11::X11Forward;
use crate::db::Db;
use crate::db::known_hosts::{self, HostKeyStatus};
use crate::db::models::{AuthMethod, Connection, CryptoProfile};
use crate::smartcard::{CardError, CardKey, CardManager, encoding};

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

    /// The kind for a session that was connected and then lost the network: the frontend
    /// reconnects on its own after a countdown. A logout, exit or server-ended session never
    /// has this kind, and neither does a failure to connect.
    pub const CONNECTION_LOST: &'static str = "connection_lost";

    /// A connected session that lost its connection.
    pub fn connection_lost(message: impl Into<String>) -> Self {
        SessionError::new(Self::CONNECTION_LOST, message)
    }

    /// Turns a network failure in a connected session into `connection_lost`; other
    /// failures (protocol errors, for example) keep their kind.
    pub fn after_connect(self) -> Self {
        if self.kind == "network" {
            SessionError {
                kind: Self::CONNECTION_LOST,
                ..self
            }
        } else {
            self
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
    /// The profile the connection offered.
    pub profile: CryptoProfile,
    /// SHA-256 fingerprint of the host key the server presented.
    pub host_key_fingerprint: Option<String>,
    /// Negotiated algorithms outside the Modern and FIPS profiles (Legacy only).
    pub legacy: Vec<String>,
}

impl NegotiatedAlgorithms {
    fn from_names(n: &Names, profile: CryptoProfile) -> Self {
        let mut a = NegotiatedAlgorithms {
            kex: n.kex.as_ref().to_owned(),
            host_key: n.key.to_string(),
            cipher_client_to_server: n.client_cipher.as_ref().to_owned(),
            cipher_server_to_client: n.server_cipher.as_ref().to_owned(),
            mac_client_to_server: n.client_mac.as_ref().to_owned(),
            mac_server_to_client: n.server_mac.as_ref().to_owned(),
            strict_kex: n.strict_kex(),
            profile,
            host_key_fingerprint: None,
            legacy: Vec::new(),
        };
        a.legacy = a.legacy_names();
        a
    }

    /// Every negotiated name that only the Legacy profile offers. MACs count only
    /// when a non-AEAD cipher uses them.
    fn legacy_names(&self) -> Vec<String> {
        let mut names = vec![self.kex.as_str(), self.host_key.as_str()];
        for (cipher, mac) in [
            (&self.cipher_client_to_server, &self.mac_client_to_server),
            (&self.cipher_server_to_client, &self.mac_server_to_client),
        ] {
            names.push(cipher);
            if !profile::is_aead(cipher) {
                names.push(mac);
            }
        }
        let mut out: Vec<String> = Vec::new();
        for n in names {
            if !profile::is_modern_or_fips(n) && !out.iter().any(|o| o == n) {
                out.push(n.to_owned());
            }
        }
        out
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
    /// Set when this server is a jump host on the way: its saved connection's name.
    pub jump_host: Option<String>,
}

pub type AskFn = dyn Fn(HostKeyRequest) -> oneshot::Receiver<bool> + Send + Sync;

/// Host-key policy for one connection attempt.
pub struct HostKeyGate {
    pub db: Arc<Db>,
    pub host: String,
    pub port: u16,
    pub profile: CryptoProfile,
    /// Shows the prompt; the receiver yields the user's answer. A dropped sender means
    /// "reject".
    pub ask: Box<AskFn>,
    /// The connection name, when this server is a jump host on the way.
    jump_host: Option<String>,
    /// Set when the key was rejected, to explain the handshake failure.
    rejection: Mutex<Option<SessionError>>,
    /// Fingerprint of the key the server presented, for the info panel.
    presented: Mutex<Option<String>>,
}

impl HostKeyGate {
    pub fn new(
        db: Arc<Db>,
        host: String,
        port: u16,
        profile: CryptoProfile,
        ask: Box<AskFn>,
    ) -> Self {
        HostKeyGate {
            db,
            host,
            port,
            profile,
            ask,
            jump_host: None,
            rejection: Mutex::new(None),
            presented: Mutex::new(None),
        }
    }

    /// Marks this server as the jump host `name`, for the prompt.
    pub fn for_jump_host(mut self, name: &str) -> Self {
        self.jump_host = Some(name.to_owned());
        self
    }

    fn presented_fingerprint(&self) -> Option<String> {
        self.presented.lock().ok().and_then(|s| s.clone())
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
        if let Ok(mut slot) = self.presented.lock() {
            *slot = Some(fingerprint.clone());
        }
        // Checked before the trust store so a weak key is never offered for trust.
        if let Some(rsa) = key.key_data().rsa() {
            let bits = rsa.key_size();
            let min = profile::min_rsa_bits(self.profile);
            if bits < min {
                return self.reject(SessionError::new(
                    "host_key_rejected",
                    format!(
                        "the server's RSA host key is {bits} bits; at least {min} bits are required"
                    ),
                ));
            }
        }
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
            jump_host: self.jump_host.clone(),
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
    profile: CryptoProfile,
    algorithms: Arc<Mutex<Option<NegotiatedAlgorithms>>>,
    /// Set when the connection forwards X11; X11 channels are refused otherwise.
    x11: Option<Arc<X11Forward>>,
    /// The remote port forwards asked for; other `forwarded-tcpip` channels are refused.
    remote: Arc<RemoteRoutes>,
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
            *slot = Some(NegotiatedAlgorithms::from_names(names, self.profile));
        }
        Ok(())
    }

    async fn server_channel_open_x11(
        &mut self,
        channel: russh::Channel<client::Msg>,
        _originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        match &self.x11 {
            Some(x11) => x11.accept(channel, reply),
            None => {
                tracing::warn!("server opened an X11 channel that was not requested");
                reply
                    .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
                    .await;
            }
        }
        Ok(())
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<client::Msg>,
        connected_address: &str,
        connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.remote
            .accept(channel, connected_address, connected_port, reply)
            .await;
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

/// An authenticated jump host the next connection goes through.
pub struct Via<'a> {
    pub handle: &'a Handle<ClientHandler>,
    /// The jump host's connection name, for messages.
    pub name: &'a str,
}

/// Opens TCP (or a `direct-tcpip` channel through `via`), runs the key exchange (with
/// host-key verification) and returns the unauthenticated handle. `x11` is set when the
/// session will request X11 forwarding; `remote` routes the remote port forwards it will
/// ask for (empty for a jump host).
pub async fn connect(
    conn: &Connection,
    gate: Arc<HostKeyGate>,
    x11: Option<Arc<X11Forward>>,
    remote: Arc<RemoteRoutes>,
    via: Option<Via<'_>>,
) -> Result<Connected, SessionError> {
    let known_types =
        known_hosts::known_key_types(&gate.db, &conn.host, conn.port).map_err(|e| {
            SessionError::new(
                "host_key_rejected",
                format!("could not read known hosts: {e}"),
            )
        })?;
    let preferred = profile::preferred(conn.crypto_profile, &known_types);
    let config = Arc::new(client::Config {
        preferred,
        keepalive_interval: Some(Duration::from_secs(30)),
        keepalive_max: 3,
        nodelay: true,
        ..Default::default()
    });

    let algorithms = Arc::new(Mutex::new(None));
    let handler = ClientHandler {
        gate: gate.clone(),
        profile: conn.crypto_profile,
        algorithms: algorithms.clone(),
        x11,
        remote,
    };
    let handshake = match via {
        None => {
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
            tokio::time::timeout(
                HANDSHAKE_TIMEOUT,
                client::connect_stream(config, socket, handler),
            )
            .await
        }
        Some(via) => {
            // The jump host makes the TCP connection; the originator address is not
            // meaningful for a client and is sent as the unspecified address.
            let channel = tokio::time::timeout(
                TCP_CONNECT_TIMEOUT,
                via.handle.channel_open_direct_tcpip(
                    conn.host.as_str(),
                    u32::from(conn.port),
                    "0.0.0.0",
                    0,
                ),
            )
            .await
            .map_err(|_| {
                network_error(format!(
                    "timed out connecting to {}:{} through jump host '{}'",
                    conn.host, conn.port, via.name
                ))
            })?
            .map_err(|e| {
                network_error(format!(
                    "jump host '{}' could not connect to {}:{}: {e}",
                    via.name, conn.host, conn.port
                ))
            })?;
            tokio::time::timeout(
                HANDSHAKE_TIMEOUT,
                client::connect_stream(config, channel.into_stream(), handler),
            )
            .await
        }
    };
    let handle = match handshake {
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
    let algorithms = algorithms.lock().ok().and_then(|a| a.clone()).map(|mut a| {
        a.host_key_fingerprint = gate.presented_fingerprint();
        a
    });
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

/// The hash for RSA user-key signatures. SHA-2 always, except that the Legacy profile
/// falls back to SHA-1 (`ssh-rsa`) for servers that accept nothing else.
async fn rsa_hash(
    handle: &Handle<ClientHandler>,
    profile: CryptoProfile,
) -> Result<Option<HashAlg>, SessionError> {
    rsa_hash_for(
        handle.best_supported_rsa_hash().await.ok().flatten(),
        profile,
    )
}

/// `server` is what the server's `server-sig-algs` allows: `None` when it sent no such
/// extension, `Some(None)` when it accepts only SHA-1.
fn rsa_hash_for(
    server: Option<Option<HashAlg>>,
    profile: CryptoProfile,
) -> Result<Option<HashAlg>, SessionError> {
    let legacy = profile == CryptoProfile::Legacy;
    match server {
        Some(Some(h)) => Ok(Some(h)),
        Some(None) if legacy => Ok(None),
        Some(None) => Err(SessionError::new(
            "negotiation",
            "the server only accepts SHA-1 RSA signatures (ssh-rsa); use the Legacy profile",
        )),
        // No server-sig-algs: servers that old (OpenSSH < 7.2) only know ssh-rsa.
        None if legacy => Ok(None),
        // Otherwise try SHA-256, which every OpenSSH >= 7.2 accepts.
        None => Ok(Some(HashAlg::Sha256)),
    }
}

/// What smart-card login needs: the shared card state and the PKCS#11 module to load.
#[derive(Clone)]
pub struct CardAuth {
    pub manager: Arc<CardManager>,
    pub module: Option<PathBuf>,
}

/// Authenticates with the connection's auth method. `secret` is the password, key
/// passphrase or smart-card PIN (from the keyring or a prompt), if any.
pub async fn authenticate(
    handle: &mut Handle<ClientHandler>,
    conn: &Connection,
    secret: Option<Zeroizing<String>>,
    cards: &CardAuth,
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
                rsa_hash(handle, conn.crypto_profile).await?
            } else {
                None
            };
            let result = handle
                .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
                .await
                .map_err(network_error)?;
            check(result, "the private key")
        }
        AuthMethod::Agent => authenticate_agent(handle, user, conn.crypto_profile).await,
        AuthMethod::SmartCard => {
            authenticate_card(handle, user, conn.crypto_profile, cards, secret).await
        }
        AuthMethod::None => Err(SessionError::new(
            "invalid",
            "SSH connections need an auth method",
        )),
    }
}

/// Session error kinds the frontend reacts to: it asks for the PIN on `pin_required` and
/// `pin_incorrect`.
fn card_error(e: CardError) -> SessionError {
    let kind = match &e {
        CardError::PinRequired { .. } => "pin_required",
        CardError::PinIncorrect { .. } => "pin_incorrect",
        CardError::PinLocked(_) => "pin_locked",
        CardError::NoModule(_) | CardError::NoCard => "card_unavailable",
        CardError::Other(_) => "card_error",
    };
    SessionError::new(kind, e.to_string())
}

/// Runs a blocking card call off the async runtime.
async fn on_card<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, CardError> + Send + 'static,
) -> Result<T, CardError> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| CardError::Other(format!("the smart-card task failed: {e}")))?
}

async fn authenticate_card(
    handle: &mut Handle<ClientHandler>,
    user: &str,
    profile: CryptoProfile,
    cards: &CardAuth,
    pin: Option<Zeroizing<String>>,
) -> Result<(), SessionError> {
    let module = cards.module.clone().ok_or_else(|| {
        card_error(CardError::NoModule(
            "no PKCS#11 module was found; install OpenSC or choose your card's module under Settings > Smart cards"
                .into(),
        ))
    })?;
    let manager = cards.manager.clone();
    let key = on_card(move || manager.ssh_key(&module, pin))
        .await
        .map_err(card_error)?;
    tracing::info!(key_type = %key.public_key.algorithm(), "smart-card key found");
    let hash = match key.kind {
        encoding::KeyKind::Rsa => rsa_hash(handle, profile).await?,
        encoding::KeyKind::Ec(_) => None,
    };
    let mut signer = CardSigner {
        manager: cards.manager.clone(),
        key: key.clone(),
    };
    match handle
        .authenticate_publickey_with(user, key.public_key.clone(), hash, &mut signer)
        .await
    {
        Ok(result) => check(result, &format!("the key on {}", key.label)),
        Err(CardSignError::Send(e)) => Err(network_error(e)),
        Err(CardSignError::Card(e)) => Err(card_error(e)),
    }
}

/// Signs SSH user-auth requests on the card.
struct CardSigner {
    manager: Arc<CardManager>,
    key: CardKey,
}

#[derive(Debug)]
enum CardSignError {
    Send(russh::SendError),
    Card(CardError),
}

impl From<russh::SendError> for CardSignError {
    fn from(e: russh::SendError) -> Self {
        CardSignError::Send(e)
    }
}

impl russh::Signer for CardSigner {
    type Error = CardSignError;

    fn auth_sign(
        &mut self,
        _key: &russh::keys::agent::AgentIdentity,
        hash_alg: Option<HashAlg>,
        to_sign: Vec<u8>,
    ) -> impl Future<Output = Result<Vec<u8>, Self::Error>> + Send {
        let manager = self.manager.clone();
        let key = self.key.clone();
        async move {
            let req = encoding::sign_request(key.kind, hash_alg, &to_sign)
                .map_err(|e| CardSignError::Card(CardError::Other(e)))?;
            let input = req.input.clone();
            let card_key = key.clone();
            let raw = on_card(move || manager.sign(&card_key, &input))
                .await
                .map_err(CardSignError::Card)?;
            let blob = encoding::signature_blob(&req, &raw)
                .map_err(|e| CardSignError::Card(CardError::Other(e)))?;
            // Same layout as russh's agent signer: the signed data, then the signature.
            let mut out = to_sign;
            let len = u32::try_from(blob.len()).map_err(|_| {
                CardSignError::Card(CardError::Other("signature is too large".into()))
            })?;
            out.extend_from_slice(&len.to_be_bytes());
            out.extend_from_slice(&blob);
            Ok(out)
        }
    }
}

#[cfg(unix)]
async fn authenticate_agent(
    handle: &mut Handle<ClientHandler>,
    user: &str,
    profile: CryptoProfile,
) -> Result<(), SessionError> {
    let agent = AgentClient::connect_env().await.map_err(|e| {
        SessionError::new(
            "agent_unavailable",
            format!("no SSH agent is reachable (SSH_AUTH_SOCK): {e}"),
        )
    })?;
    with_agent(handle, user, profile, agent).await
}

#[cfg(windows)]
async fn authenticate_agent(
    handle: &mut Handle<ClientHandler>,
    user: &str,
    profile: CryptoProfile,
) -> Result<(), SessionError> {
    // The Windows OpenSSH agent service first, then Pageant.
    if let Ok(agent) = AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent").await {
        return with_agent(handle, user, profile, agent).await;
    }
    match AgentClient::connect_pageant().await {
        Ok(agent) => with_agent(handle, user, profile, agent).await,
        Err(_) => Err(SessionError::new(
            "agent_unavailable",
            "no SSH agent is running (Windows OpenSSH agent or Pageant)",
        )),
    }
}

async fn with_agent<S>(
    handle: &mut Handle<ClientHandler>,
    user: &str,
    profile: CryptoProfile,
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
            rsa_hash(handle, profile).await?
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_network_failures_after_connect_count_as_lost() {
        let lost = SessionError::new("network", "connection lost: reset").after_connect();
        assert_eq!(lost.kind, SessionError::CONNECTION_LOST);
        assert_eq!(lost.message, "connection lost: reset");
        assert_eq!(
            SessionError::new("protocol", "bad pdu")
                .after_connect()
                .kind,
            "protocol"
        );
    }

    fn negotiated(kex: &str, key: &str, cipher: &str, mac: &str) -> NegotiatedAlgorithms {
        let mut a = NegotiatedAlgorithms {
            kex: kex.into(),
            host_key: key.into(),
            cipher_client_to_server: cipher.into(),
            cipher_server_to_client: cipher.into(),
            mac_client_to_server: mac.into(),
            mac_server_to_client: mac.into(),
            strict_kex: true,
            profile: CryptoProfile::Legacy,
            host_key_fingerprint: None,
            legacy: Vec::new(),
        };
        a.legacy = a.legacy_names();
        a
    }

    #[test]
    fn modern_negotiation_has_no_legacy_names() {
        let a = negotiated(
            "curve25519-sha256",
            "ssh-ed25519",
            "chacha20-poly1305@openssh.com",
            // russh reports some MAC even for AEAD ciphers; it is not used.
            "hmac-sha1",
        );
        assert!(a.legacy.is_empty(), "{:?}", a.legacy);
    }

    #[test]
    fn legacy_negotiation_lists_each_weak_name_once() {
        let a = negotiated(
            "diffie-hellman-group14-sha1",
            "ssh-rsa",
            "aes128-cbc",
            "hmac-sha1",
        );
        assert_eq!(
            a.legacy,
            [
                "diffie-hellman-group14-sha1",
                "ssh-rsa",
                "aes128-cbc",
                "hmac-sha1"
            ]
        );
        let a = negotiated(
            "curve25519-sha256",
            "ssh-ed25519",
            "aes256-ctr",
            "hmac-sha2-256-etm@openssh.com",
        );
        assert!(a.legacy.is_empty());
    }

    #[test]
    fn sha1_rsa_signatures_only_in_legacy() {
        let modern = CryptoProfile::Modern;
        let legacy = CryptoProfile::Legacy;
        assert!(rsa_hash_for(Some(None), modern).is_err());
        assert_eq!(rsa_hash_for(Some(None), legacy).ok(), Some(None));
        assert_eq!(rsa_hash_for(None, modern).ok(), Some(Some(HashAlg::Sha256)));
        assert_eq!(rsa_hash_for(None, legacy).ok(), Some(None));
        assert_eq!(
            rsa_hash_for(Some(Some(HashAlg::Sha512)), legacy).ok(),
            Some(Some(HashAlg::Sha512))
        );
    }
}
