//! TLS to RDP and VNC (VeNCrypt) servers, with our own certificate policy.
//!
//! These servers usually present a self-signed certificate, so the handshake itself
//! accepts any certificate (still verifying the handshake signatures) and records what
//! was presented. `check_certificate` then decides, before any credential is sent:
//! - a certificate that chains to the OS trust store and matches the host name is
//!   trusted as is;
//! - anything else is checked against the pinned certificates (`db::tls_certs`), and
//!   an unknown or changed one is shown to the user, who must accept it.
//!
//! Unlike ironrdp-tls, no key log is configured: TLS secrets are never written out.

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::client::WebPkiServerVerifier;
use tokio_rustls::rustls::client::danger::{
    HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
};
use tokio_rustls::rustls::crypto::{self, CryptoProvider, WebPkiSupportedAlgorithms};
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::{
    self, ClientConfig, DigitallySignedStruct, Error as TlsError, RootCertStore, SignatureScheme,
};
use x509_cert::der::Decode;

use crate::db::Db;
use crate::db::known_hosts::HostKeyStatus;
use crate::db::tls_certs::{self, Service};
use crate::session::{Emitter, HostKeyReply};
use crate::ssh::client::{HostKeyRequest, SessionError};

const CERT_PROMPT_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// What the server presented, and whether it chains to the OS trust store.
pub struct PresentedCertificate {
    /// Uppercase hex SHA-256 of `der`, colon-separated.
    pub fingerprint: String,
    /// Subject as an RFC 4514 string, for the prompt.
    pub subject: String,
    /// The subject public key, which CredSSP binds to.
    pub public_key: Vec<u8>,
    /// True if the chain and host name verified against the OS trust store.
    pub platform_trusted: bool,
    /// Negotiated TLS version and cipher suite, for the info panel.
    pub version: String,
    pub cipher_suite: String,
}

pub fn fingerprint(der: &[u8]) -> String {
    Sha256::digest(der)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

#[derive(Debug)]
struct RecordingVerifier {
    /// Strict verifier against the OS roots; `None` if the store has no usable roots.
    platform: Option<Arc<WebPkiServerVerifier>>,
    algorithms: WebPkiSupportedAlgorithms,
    platform_trusted: Mutex<bool>,
}

impl ServerCertVerifier for RecordingVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        let trusted = self.platform.as_ref().is_some_and(|v| {
            v.verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
                .is_ok()
        });
        if let Ok(mut slot) = self.platform_trusted.lock() {
            *slot = trusted;
        }
        // Accepted here; trust is decided by the caller before anything secret is sent.
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

fn platform_verifier(provider: &Arc<CryptoProvider>) -> Option<Arc<WebPkiServerVerifier>> {
    let native = rustls_native_certs::load_native_certs();
    let mut roots = RootCertStore::empty();
    let (added, _) = roots.add_parsable_certificates(native.certs);
    if added == 0 {
        tracing::warn!("no usable roots in the OS certificate store");
        return None;
    }
    WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
        .build()
        .ok()
}

/// Upgrades `stream` to TLS. Fails only on handshake errors; trust is the caller's call.
pub async fn upgrade<S>(stream: S, host: &str) -> io::Result<(TlsStream<S>, PresentedCertificate)>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = Arc::new(RecordingVerifier {
        platform: platform_verifier(&provider),
        algorithms: provider.signature_verification_algorithms,
        platform_trusted: Mutex::new(false),
    });
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_no_client_auth();
    // CredSSP binds to this TLS session, and resumption would skip the certificate
    // (and so the trust decision below).
    config.resumption = rustls::client::Resumption::disabled();

    let name = ServerName::try_from(host.to_owned())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid host name"))?;
    let mut tls = tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(name, stream)
        .await?;
    tls.flush().await?;

    let (_, conn) = tls.get_ref();
    let der = conn
        .peer_certificates()
        .and_then(|c| c.first())
        .ok_or_else(|| io::Error::other("the server sent no certificate"))?
        .as_ref()
        .to_vec();
    let cert = x509_cert::Certificate::from_der(&der).map_err(io::Error::other)?;
    let public_key = cert
        .tbs_certificate()
        .subject_public_key_info()
        .subject_public_key
        .as_bytes()
        .ok_or_else(|| io::Error::other("the certificate's public key is malformed"))?
        .to_vec();
    let presented = PresentedCertificate {
        fingerprint: fingerprint(&der),
        subject: cert.tbs_certificate().subject().to_string(),
        public_key,
        platform_trusted: verifier.platform_trusted.lock().is_ok_and(|t| *t),
        version: conn
            .protocol_version()
            .map(|v| format!("{v:?}"))
            .unwrap_or_default(),
        cipher_suite: conn
            .negotiated_cipher_suite()
            .map(|c| format!("{:?}", c.suite()))
            .unwrap_or_default(),
    };
    Ok((tls, presented))
}

/// Connects to a public HTTPS server: the handshake fails unless its certificate chains to
/// the OS trust store and matches `host`. No prompt and no pinning.
pub async fn connect_trusted<S>(stream: S, host: &str) -> io::Result<TlsStream<S>>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = platform_verifier(&provider)
        .ok_or_else(|| io::Error::other("the system has no trusted certificates"))?;
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .with_webpki_verifier(verifier)
        .with_no_client_auth();
    let name = ServerName::try_from(host.to_owned())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid host name"))?;
    tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(name, stream)
        .await
}

/// Decides whether to trust the server's certificate, asking the user if needed.
/// Returns "system" (chains to the OS trust store) or "pinned".
pub async fn check_certificate(
    emit: &Emitter,
    reply: &HostKeyReply,
    db: &Db,
    service: Service,
    host: &str,
    port: u16,
    cert: &PresentedCertificate,
) -> Result<&'static str, SessionError> {
    if cert.platform_trusted {
        return Ok("system");
    }
    let status = tls_certs::check(db, host, port, &cert.fingerprint).map_err(|e| {
        SessionError::new(
            "host_key_rejected",
            format!("could not read trusted certificates: {e}"),
        )
    })?;
    let (status_name, known_fingerprints) = match status {
        HostKeyStatus::Trusted => return Ok("pinned"),
        HostKeyStatus::Unknown => ("unknown", Vec::new()),
        HostKeyStatus::Changed { known_fingerprints } => ("changed", known_fingerprints),
    };
    let changed = status_name == "changed";
    let rx = emit.ask_host_key(
        reply,
        &HostKeyRequest {
            status: status_name,
            host: host.to_owned(),
            port,
            algorithm: format!("TLS certificate ({})", cert.subject),
            fingerprint: cert.fingerprint.clone(),
            known_fingerprints,
            jump_host: None,
        },
    );
    let accepted = matches!(
        tokio::time::timeout(CERT_PROMPT_TIMEOUT, rx).await,
        Ok(Ok(true))
    );
    if !accepted {
        tracing::warn!(%host, port, fingerprint = %cert.fingerprint, changed, ?service, "certificate rejected");
        return Err(SessionError::new(
            "host_key_rejected",
            if changed {
                "the server's certificate has changed and was not accepted"
            } else {
                "the server's certificate was not accepted"
            },
        ));
    }
    tls_certs::trust(
        db,
        service,
        host,
        port,
        &cert.fingerprint,
        &cert.subject,
        changed,
    )
    .map_err(|e| {
        SessionError::new(
            "host_key_rejected",
            format!("could not save the certificate: {e}"),
        )
    })?;
    tracing::info!(%host, port, fingerprint = %cert.fingerprint, replaced = changed, ?service, "certificate trusted");
    Ok("pinned")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_is_colon_hex_sha256() {
        let fp = fingerprint(b"abc");
        assert!(fp.starts_with("BA:78:16:BF:"));
        assert_eq!(fp.len(), 32 * 3 - 1);
    }
}
