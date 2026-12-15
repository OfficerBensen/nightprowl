//! Smart cards (CAC/PIV) over PKCS#11, for SSH login with the card's PIV Authentication
//! key. RDP smart-card redirection does not go through here: it forwards PC/SC calls to
//! the local reader (see rdp/scard.rs).
//!
//! Security rules (CLAUDE.md):
//! - The PIN is never stored or logged. It is used once for C_Login and zeroized
//!   (`AuthPin` is a `secrecy::SecretString`). The logged-in PKCS#11 session is what
//!   lasts for the card session, so later connections need no PIN.
//! - That session is closed (logging the card out) when the card is removed, when the
//!   user locks the cards, or when the module changes.
//! - Private keys never leave the card: signing is C_Sign on the card.
//!
//! All calls block on the card; callers run them on a blocking thread.

pub mod encoding;
pub mod module;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use cryptoki::context::{CInitializeArgs, CInitializeFlags, Pkcs11};
use cryptoki::error::{Error as P11Error, RvError};
use cryptoki::mechanism::Mechanism;
use cryptoki::object::{Attribute, AttributeType, KeyType, ObjectClass, ObjectHandle};
use cryptoki::session::{Session, UserType};
use cryptoki::slot::Slot;
use cryptoki::types::AuthPin;
use russh::keys::PublicKey;
use serde::Serialize;
use zeroize::Zeroizing;

use crate::db::{Db, settings};
use crate::error::AppResult;
use encoding::KeyKind;

/// The PKCS#11 module to use: the setting if there is one, else a detected install.
/// The flag says whether it came from the setting.
pub fn module_path(db: &Db) -> AppResult<(Option<PathBuf>, bool)> {
    Ok(match settings::get(db, settings::PKCS11_MODULE)? {
        Some(p) => (Some(PathBuf::from(p)), true),
        None => (module::detect(), false),
    })
}

/// How often logged-in cards are checked for removal.
const REMOVAL_POLL: Duration = Duration::from_secs(2);
/// PIV allows 6–8 digits; leave room for other card types but bound the input.
const MAX_PIN_LEN: usize = 64;
/// CKA_ID of the PIV Authentication key (slot 9A) in OpenSC and most PIV modules.
const PIV_AUTH_ID: &[u8] = &[0x01];

/// A card failure as shown to the user; never contains the PIN.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardError {
    /// No PKCS#11 module is configured or found.
    NoModule(String),
    /// The module loaded but no card is inserted.
    NoCard,
    /// The card needs its PIN. `label` names the card; `warning` says when few tries remain.
    PinRequired {
        label: String,
        warning: Option<&'static str>,
    },
    PinIncorrect {
        label: String,
        warning: Option<&'static str>,
    },
    PinLocked(String),
    /// Anything else, with a message for the user.
    Other(String),
}

impl std::fmt::Display for CardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CardError::NoModule(m) | CardError::Other(m) => f.write_str(m),
            CardError::NoCard => f.write_str("no smart card is inserted"),
            CardError::PinRequired { label, warning } => {
                write!(f, "enter the PIN for {label}")?;
                warning.map_or(Ok(()), |w| write!(f, " ({w})"))
            }
            CardError::PinIncorrect { label, warning } => {
                write!(f, "the PIN for {label} is incorrect")?;
                warning.map_or(Ok(()), |w| write!(f, " ({w})"))
            }
            CardError::PinLocked(label) => write!(
                f,
                "the PIN for {label} is blocked; it must be unblocked by your card administrator"
            ),
        }
    }
}

fn p11(what: &str, e: &P11Error) -> CardError {
    CardError::Other(format!("{what}: {e}"))
}

fn rv(e: &P11Error) -> Option<RvError> {
    match e {
        P11Error::Pkcs11(rv, _) => Some(*rv),
        _ => None,
    }
}

/// True when the error means the card (or the session on it) is gone.
fn card_gone(e: &P11Error) -> bool {
    matches!(
        rv(e),
        Some(
            RvError::DeviceRemoved
                | RvError::TokenNotPresent
                | RvError::SessionHandleInvalid
                | RvError::SessionClosed
                | RvError::UserNotLoggedIn
        )
    )
}

/// A card's signing key, ready for SSH.
#[derive(Debug, Clone)]
pub struct CardKey {
    pub public_key: PublicKey,
    pub kind: KeyKind,
    /// Card label, for messages.
    pub label: String,
    serial: String,
    handle: ObjectHandle,
}

/// One inserted card as listed in the smart-card dialog.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenStatus {
    pub label: String,
    pub manufacturer: String,
    pub model: String,
    pub serial: String,
    /// Logged in: SSH connections use it without asking for the PIN.
    pub unlocked: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardStatus {
    /// The module in use (setting or detected), if any.
    pub module_path: Option<String>,
    /// Whether `module_path` came from the setting (false: auto-detected).
    pub module_configured: bool,
    pub tokens: Vec<TokenStatus>,
    /// Why the module could not be used, if it could not.
    pub error: Option<String>,
}

struct LoadedModule {
    path: PathBuf,
    ctx: Pkcs11,
}

/// A logged-in card. Dropping the session closes it, which logs the card out.
struct CardSession {
    slot: Slot,
    session: Session,
}

#[derive(Default)]
struct Inner {
    module: Option<LoadedModule>,
    /// Logged-in cards by token serial number.
    sessions: HashMap<String, CardSession>,
}

/// PKCS#11 state shared by all SSH sessions.
#[derive(Default)]
pub struct CardManager {
    inner: Mutex<Inner>,
}

fn pin_warning(info: &cryptoki::slot::TokenInfo) -> Option<&'static str> {
    if info.user_pin_final_try() {
        Some("one try left before the card locks")
    } else if info.user_pin_count_low() {
        Some("few tries left before the card locks")
    } else {
        None
    }
}

impl CardManager {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic while holding the lock leaves only card handles behind; keep going.
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Starts the removal watcher. It ends when the manager is dropped.
    pub fn start_watcher(self: &Arc<Self>) {
        let weak: Weak<Self> = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("nightprowl-card-watch".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(REMOVAL_POLL);
                    let Some(m) = weak.upgrade() else { break };
                    m.forget_removed();
                }
            });
        if let Err(e) = spawned {
            tracing::error!(error = %e, "could not start the smart-card watcher");
        }
    }

    /// Loads (or reuses) the module at `path`. A different path closes every card session.
    fn module<'a>(inner: &'a mut Inner, path: &Path) -> Result<&'a Pkcs11, CardError> {
        if inner.module.as_ref().is_some_and(|m| m.path != path) {
            inner.sessions.clear();
            inner.module = None;
            tracing::info!("pkcs11 module changed; card sessions closed");
        }
        if inner.module.is_none() {
            let ctx = Pkcs11::new(path).map_err(|e| {
                CardError::NoModule(format!(
                    "could not load the PKCS#11 module {}: {e}",
                    path.display()
                ))
            })?;
            match ctx.initialize(CInitializeArgs::new(CInitializeFlags::OS_LOCKING_OK)) {
                Ok(()) => {}
                Err(e) if rv(&e) == Some(RvError::CryptokiAlreadyInitialized) => {}
                Err(e) => {
                    return Err(CardError::NoModule(format!(
                        "the PKCS#11 module {} did not start: {e}",
                        path.display()
                    )));
                }
            }
            tracing::info!(module = %path.display(), "pkcs11 module loaded");
            inner.module = Some(LoadedModule {
                path: path.to_path_buf(),
                ctx,
            });
        }
        inner
            .module
            .as_ref()
            .map(|m| &m.ctx)
            .ok_or_else(|| CardError::Other("the PKCS#11 module is not loaded".into()))
    }

    /// The inserted cards. `path` is the module to use (None: nothing configured or found).
    pub fn status(&self, path: Option<&Path>, configured: bool) -> CardStatus {
        let mut status = CardStatus {
            module_path: path.map(|p| p.display().to_string()),
            module_configured: configured,
            tokens: Vec::new(),
            error: None,
        };
        let Some(path) = path else {
            status.error = Some(
                "no PKCS#11 module was found; install OpenSC or choose your card's module".into(),
            );
            return status;
        };
        let mut inner = self.lock();
        let ctx = match Self::module(&mut inner, path) {
            Ok(c) => c.clone(),
            Err(e) => {
                status.error = Some(e.to_string());
                return status;
            }
        };
        let slots = match ctx.get_slots_with_token() {
            Ok(s) => s,
            Err(e) => {
                status.error = Some(format!("could not list the card readers: {e}"));
                return status;
            }
        };
        for slot in slots {
            let Ok(info) = ctx.get_token_info(slot) else {
                continue;
            };
            let serial = info.serial_number().trim().to_owned();
            status.tokens.push(TokenStatus {
                label: info.label().trim().to_owned(),
                manufacturer: info.manufacturer_id().trim().to_owned(),
                model: info.model().trim().to_owned(),
                unlocked: inner.sessions.contains_key(&serial),
                serial,
            });
        }
        status
    }

    /// Finds the card's SSH key, logging in with `pin` if the card is not unlocked yet.
    /// Without a PIN, a locked card yields `PinRequired`.
    pub fn ssh_key(
        &self,
        path: &Path,
        pin: Option<Zeroizing<String>>,
    ) -> Result<CardKey, CardError> {
        let mut inner = self.lock();
        let ctx = Self::module(&mut inner, path)?.clone();
        let slots = ctx
            .get_slots_with_token()
            .map_err(|e| p11("could not list the card readers", &e))?;
        let (slot, info) = slots
            .into_iter()
            .find_map(|s| ctx.get_token_info(s).ok().map(|i| (s, i)))
            .ok_or(CardError::NoCard)?;
        let serial = info.serial_number().trim().to_owned();
        let label = match info.label().trim() {
            "" => "the smart card".to_owned(),
            l => format!("\"{l}\""),
        };

        // A session whose card was swapped or pulled is dropped (logging it out).
        if inner
            .sessions
            .get(&serial)
            .is_some_and(|s| s.slot != slot || s.session.get_session_info().is_err())
        {
            inner.sessions.remove(&serial);
        }

        if !inner.sessions.contains_key(&serial) {
            let session = ctx
                .open_ro_session(slot)
                .map_err(|e| p11("could not open the card", &e))?;
            if info.login_required() {
                if info.user_pin_locked() {
                    return Err(CardError::PinLocked(label));
                }
                if info.protected_authentication_path() {
                    // PIN pad reader: the PIN is entered on the reader, not in the app.
                    session
                        .login(UserType::User, None)
                        .map_err(|e| login_error(&e, &label, &ctx, slot))?;
                } else {
                    let Some(pin) = pin else {
                        return Err(CardError::PinRequired {
                            label,
                            warning: pin_warning(&info),
                        });
                    };
                    check_pin(&pin)?;
                    // Both copies are zeroized when they drop at the end of this block.
                    let pin = AuthPin::from(pin.as_str());
                    match session.login(UserType::User, Some(&pin)) {
                        Ok(()) => {}
                        Err(e) if rv(&e) == Some(RvError::UserAlreadyLoggedIn) => {}
                        Err(e) => return Err(login_error(&e, &label, &ctx, slot)),
                    }
                }
                tracing::info!(token = %serial, "smart card unlocked");
            }
            inner
                .sessions
                .insert(serial.clone(), CardSession { slot, session });
        }

        let card = inner
            .sessions
            .get(&serial)
            .ok_or_else(|| CardError::Other("the card session was lost".into()))?;
        let (handle, public_key, kind) = find_auth_key(&card.session)?;
        Ok(CardKey {
            public_key,
            kind,
            label,
            serial,
            handle,
        })
    }

    /// Signs on the card with `key`. CKM_RSA_PKCS or CKM_ECDSA over the prepared input.
    pub fn sign(&self, key: &CardKey, input: &[u8]) -> Result<Vec<u8>, CardError> {
        let mut inner = self.lock();
        let card = inner.sessions.get(&key.serial).ok_or_else(|| {
            CardError::Other("the smart card was removed or locked; connect again".into())
        })?;
        let mechanism = match key.kind {
            KeyKind::Rsa => Mechanism::RsaPkcs,
            KeyKind::Ec(_) => Mechanism::Ecdsa,
        };
        match card.session.sign(&mechanism, key.handle, input) {
            Ok(sig) => Ok(sig),
            Err(e) => {
                if card_gone(&e) {
                    inner.sessions.remove(&key.serial);
                }
                Err(p11("the smart card could not sign", &e))
            }
        }
    }

    /// Logs every card out (the app's "lock smart cards" action).
    pub fn lock_all(&self) {
        let mut inner = self.lock();
        let n = inner.sessions.len();
        for (_, card) in inner.sessions.drain() {
            let _ = card.session.logout();
        }
        if n > 0 {
            tracing::info!(cards = n, "smart cards locked");
        }
    }

    /// Closes the sessions of cards that are no longer in their reader.
    fn forget_removed(&self) {
        let mut inner = self.lock();
        if inner.sessions.is_empty() {
            return;
        }
        let Some(ctx) = inner.module.as_ref().map(|m| m.ctx.clone()) else {
            return;
        };
        inner.sessions.retain(|serial, card| {
            let present = ctx
                .get_slot_info(card.slot)
                .is_ok_and(|i| i.token_present())
                && ctx
                    .get_token_info(card.slot)
                    .is_ok_and(|t| t.serial_number().trim() == serial);
            if !present {
                tracing::info!(token = %serial, "smart card removed; session closed");
            }
            present
        });
    }
}

fn check_pin(pin: &str) -> Result<(), CardError> {
    let len = pin.chars().count();
    if len == 0 || len > MAX_PIN_LEN {
        return Err(CardError::Other("the PIN is empty or too long".into()));
    }
    Ok(())
}

fn login_error(e: &P11Error, label: &str, ctx: &Pkcs11, slot: Slot) -> CardError {
    let info = ctx.get_token_info(slot).ok();
    match rv(e) {
        Some(RvError::PinIncorrect) => {
            if info
                .as_ref()
                .is_some_and(cryptoki::slot::TokenInfo::user_pin_locked)
            {
                CardError::PinLocked(label.to_owned())
            } else {
                tracing::warn!("smart card PIN rejected");
                CardError::PinIncorrect {
                    label: label.to_owned(),
                    warning: info.as_ref().and_then(pin_warning),
                }
            }
        }
        Some(RvError::PinLocked) => CardError::PinLocked(label.to_owned()),
        Some(RvError::PinLenRange) => CardError::PinIncorrect {
            label: label.to_owned(),
            warning: Some("wrong length"),
        },
        _ => p11("the card refused the login", e),
    }
}

fn attr_bytes(attrs: &[Attribute], ty: AttributeType) -> Option<&[u8]> {
    attrs.iter().find_map(|a| match (a, ty) {
        (Attribute::Id(v), AttributeType::Id)
        | (Attribute::Modulus(v), AttributeType::Modulus)
        | (Attribute::PublicExponent(v), AttributeType::PublicExponent)
        | (Attribute::EcParams(v), AttributeType::EcParams)
        | (Attribute::EcPoint(v), AttributeType::EcPoint)
        | (Attribute::Value(v), AttributeType::Value) => Some(v.as_slice()),
        _ => None,
    })
}

/// The PIV Authentication key (CKA_ID 01), or else the only signing key on the card,
/// with its public key from the public-key object or the certificate with the same ID.
fn find_auth_key(session: &Session) -> Result<(ObjectHandle, PublicKey, KeyKind), CardError> {
    let keys = session
        .find_objects(&[
            Attribute::Class(ObjectClass::PRIVATE_KEY),
            Attribute::Sign(true),
        ])
        .map_err(|e| p11("could not read the card's keys", &e))?;
    let mut candidates = Vec::new();
    for handle in keys {
        let attrs = session
            .get_attributes(handle, &[AttributeType::Id, AttributeType::KeyType])
            .map_err(|e| p11("could not read the card's keys", &e))?;
        let id = attr_bytes(&attrs, AttributeType::Id)
            .unwrap_or_default()
            .to_vec();
        let key_type = attrs.iter().find_map(|a| match a {
            Attribute::KeyType(t) => Some(*t),
            _ => None,
        });
        candidates.push((handle, id, key_type));
    }
    let chosen = match candidates.iter().position(|(_, id, _)| id == PIV_AUTH_ID) {
        Some(i) => candidates.swap_remove(i),
        None if candidates.len() == 1 => candidates.swap_remove(0),
        None if candidates.is_empty() => {
            return Err(CardError::Other(
                "the smart card holds no signing key".into(),
            ));
        }
        None => {
            return Err(CardError::Other(
                "the smart card holds several keys and no PIV Authentication key".into(),
            ));
        }
    };
    let (handle, id, key_type) = chosen;
    let (public_key, kind) = public_key_for(session, &id, key_type)?;
    Ok((handle, public_key, kind))
}

fn public_key_for(
    session: &Session,
    id: &[u8],
    key_type: Option<KeyType>,
) -> Result<(PublicKey, KeyKind), CardError> {
    let read_err = |e: P11Error| p11("could not read the card's public key", &e);
    let pubs = session
        .find_objects(&[
            Attribute::Class(ObjectClass::PUBLIC_KEY),
            Attribute::Id(id.to_vec()),
        ])
        .map_err(read_err)?;
    if let Some(&obj) = pubs.first() {
        if key_type == Some(KeyType::RSA) {
            let attrs = session
                .get_attributes(
                    obj,
                    &[AttributeType::Modulus, AttributeType::PublicExponent],
                )
                .map_err(read_err)?;
            if let (Some(n), Some(e)) = (
                attr_bytes(&attrs, AttributeType::Modulus),
                attr_bytes(&attrs, AttributeType::PublicExponent),
            ) {
                let key = encoding::rsa_public_key(n, e).map_err(CardError::Other)?;
                return Ok((key, KeyKind::Rsa));
            }
        } else if key_type == Some(KeyType::EC) {
            let attrs = session
                .get_attributes(obj, &[AttributeType::EcParams, AttributeType::EcPoint])
                .map_err(read_err)?;
            if let (Some(params), Some(point)) = (
                attr_bytes(&attrs, AttributeType::EcParams),
                attr_bytes(&attrs, AttributeType::EcPoint),
            ) {
                let (key, curve) =
                    encoding::ec_public_key(params, point).map_err(CardError::Other)?;
                return Ok((key, KeyKind::Ec(curve)));
            }
        } else {
            return Err(CardError::Other(
                "the smart card's key type is not supported (RSA and ECDSA only)".into(),
            ));
        }
    }
    let certs = session
        .find_objects(&[
            Attribute::Class(ObjectClass::CERTIFICATE),
            Attribute::Id(id.to_vec()),
        ])
        .map_err(read_err)?;
    let cert = certs.first().ok_or_else(|| {
        CardError::Other("the smart card has no public key or certificate for its key".into())
    })?;
    let attrs = session
        .get_attributes(*cert, &[AttributeType::Value])
        .map_err(read_err)?;
    let der = attr_bytes(&attrs, AttributeType::Value)
        .ok_or_else(|| CardError::Other("the card certificate is empty".into()))?;
    encoding::certificate_public_key(der).map_err(CardError::Other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_never_mention_the_pin_value() {
        let e = CardError::PinIncorrect {
            label: "\"PIV Card\"".into(),
            warning: Some("one try left before the card locks"),
        };
        assert_eq!(
            e.to_string(),
            "the PIN for \"PIV Card\" is incorrect (one try left before the card locks)"
        );
        let e = CardError::PinRequired {
            label: "the smart card".into(),
            warning: None,
        };
        assert_eq!(e.to_string(), "enter the PIN for the smart card");
    }

    #[test]
    fn pins_are_bounded() {
        assert!(check_pin("").is_err());
        assert!(check_pin(&"x".repeat(MAX_PIN_LEN + 1)).is_err());
        assert!(check_pin("123456").is_ok());
    }

    #[test]
    fn missing_module_is_reported() {
        let m = CardManager::default();
        let s = m.status(None, false);
        assert!(s.error.is_some());
        assert!(s.tokens.is_empty());
        let bogus = std::env::temp_dir().join("nightprowl-no-such-module.so");
        assert!(matches!(
            m.ssh_key(&bogus, None),
            Err(CardError::NoModule(_))
        ));
        m.lock_all();
    }
}

/// Against a real PKCS#11 token (a card, or SoftHSM2 with an RSA or EC key whose CKA_ID
/// is 01). Run with:
/// NIGHTPROWL_TEST_PKCS11=/path/to/module NIGHTPROWL_TEST_PIN=123456 \
///   cargo test --lib card_signs -- --ignored
#[cfg(test)]
mod hardware {
    use super::*;
    use russh::keys::HashAlg;
    use russh::keys::signature::Verifier;
    use russh::keys::ssh_encoding::{Decode, Decoder};
    use russh::keys::ssh_key::Signature;

    #[test]
    #[ignore = "needs a PKCS#11 token (NIGHTPROWL_TEST_PKCS11, NIGHTPROWL_TEST_PIN)"]
    fn card_signs_and_the_signature_verifies() {
        let module = PathBuf::from(std::env::var("NIGHTPROWL_TEST_PKCS11").unwrap());
        let pin = Zeroizing::new(std::env::var("NIGHTPROWL_TEST_PIN").unwrap());
        let m = CardManager::default();
        assert!(matches!(
            m.ssh_key(&module, None),
            Err(CardError::PinRequired { .. })
        ));
        let key = m.ssh_key(&module, Some(pin)).unwrap();
        // Unlocked: no PIN needed the second time.
        m.ssh_key(&module, None).unwrap();

        let data = b"nightprowl smart-card test";
        let req = encoding::sign_request(key.kind, Some(HashAlg::Sha512), data).unwrap();
        let raw = m.sign(&key, &req.input).unwrap();
        let blob = encoding::signature_blob(&req, &raw).unwrap();
        let sig = Signature::decode(&mut Decoder::new(blob.as_slice()).unwrap()).unwrap();
        key.public_key.key_data().verify(data, &sig).unwrap();

        m.lock_all();
        assert!(m.sign(&key, &req.input).is_err());
        assert!(matches!(
            m.ssh_key(&module, None),
            Err(CardError::PinRequired { .. })
        ));
    }
}
