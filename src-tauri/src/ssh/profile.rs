//! SSH algorithm lists per crypto profile (see CLAUDE.md, Crypto). These are the only
//! algorithms offered to the server; russh's own defaults are never used.

use std::borrow::Cow;

use russh::keys::{Algorithm, EcdsaCurve, HashAlg};
use russh::{Preferred, cipher, compression, kex, mac};

use crate::db::models::CryptoProfile;
use crate::error::{AppError, AppResult};

/// Pseudo-algorithms appended to every kex list: `ext-info-c` (so the server sends
/// `server-sig-algs`) and strict KEX (Terrapin mitigation).
const KEX_EXTENSIONS: [kex::Name; 2] = [
    kex::EXTENSION_SUPPORT_AS_CLIENT,
    kex::EXTENSION_OPENSSH_STRICT_KEX_AS_CLIENT,
];

const MODERN_KEX: &[kex::Name] = &[
    kex::MLKEM768X25519_SHA256,
    kex::CURVE25519,
    kex::ECDH_SHA2_NISTP384,
    kex::ECDH_SHA2_NISTP256,
    KEX_EXTENSIONS[0],
    KEX_EXTENSIONS[1],
];

const MODERN_CIPHERS: &[cipher::Name] = &[
    cipher::CHACHA20_POLY1305,
    cipher::AES_256_GCM,
    cipher::AES_128_GCM,
    cipher::AES_256_CTR,
];

/// MACs only matter for aes256-ctr; the AEAD ciphers carry their own integrity.
const ETM_MACS: &[mac::Name] = &[mac::HMAC_SHA512_ETM, mac::HMAC_SHA256_ETM];

const MODERN_KEYS: &[Algorithm] = &[
    Algorithm::Ed25519,
    Algorithm::Ecdsa {
        curve: EcdsaCurve::NistP256,
    },
    Algorithm::Ecdsa {
        curve: EcdsaCurve::NistP384,
    },
    Algorithm::Ecdsa {
        curve: EcdsaCurve::NistP521,
    },
    Algorithm::Rsa {
        hash: Some(HashAlg::Sha512),
    },
    Algorithm::Rsa {
        hash: Some(HashAlg::Sha256),
    },
];

/// FIPS: NIST curves, AES-GCM, ECDSA and RSA-SHA2 only. mlkem1024nistp384-sha384 is
/// added once the `kex-mlkem-nistp` russh feature is enabled.
const FIPS_KEX: &[kex::Name] = &[
    kex::ECDH_SHA2_NISTP384,
    kex::ECDH_SHA2_NISTP256,
    KEX_EXTENSIONS[0],
    KEX_EXTENSIONS[1],
];

const FIPS_CIPHERS: &[cipher::Name] = &[cipher::AES_256_GCM, cipher::AES_128_GCM];

const FIPS_KEYS: &[Algorithm] = &[
    Algorithm::Ecdsa {
        curve: EcdsaCurve::NistP256,
    },
    Algorithm::Ecdsa {
        curve: EcdsaCurve::NistP384,
    },
    Algorithm::Ecdsa {
        curve: EcdsaCurve::NistP521,
    },
    Algorithm::Rsa {
        hash: Some(HashAlg::Sha512),
    },
    Algorithm::Rsa {
        hash: Some(HashAlg::Sha256),
    },
];

const NO_COMPRESSION: &[compression::Name] = &[compression::NONE];

pub fn preferred(profile: CryptoProfile) -> AppResult<Preferred> {
    let (kex, key, cipher) = match profile {
        CryptoProfile::Modern => (MODERN_KEX, MODERN_KEYS, MODERN_CIPHERS),
        CryptoProfile::Fips => (FIPS_KEX, FIPS_KEYS, FIPS_CIPHERS),
        CryptoProfile::Legacy => {
            return Err(AppError::InvalidInput(
                "the Legacy crypto profile is not supported yet; use Modern or FIPS".into(),
            ));
        }
    };
    Ok(Preferred {
        kex: Cow::Borrowed(kex),
        key: Cow::Borrowed(key),
        host_key_certificates: Cow::Borrowed(&[]),
        cipher: Cow::Borrowed(cipher),
        mac: Cow::Borrowed(ETM_MACS),
        compression: Cow::Borrowed(NO_COMPRESSION),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names<T: AsRef<str>>(list: &[T]) -> Vec<&str> {
        list.iter().map(AsRef::as_ref).collect()
    }

    #[test]
    fn modern_matches_spec_order() {
        let p = preferred(CryptoProfile::Modern).unwrap();
        assert_eq!(
            names(&p.kex),
            [
                "mlkem768x25519-sha256",
                "curve25519-sha256",
                "ecdh-sha2-nistp384",
                "ecdh-sha2-nistp256",
                "ext-info-c",
                "kex-strict-c-v00@openssh.com",
            ]
        );
        assert_eq!(
            names(&p.cipher),
            [
                "chacha20-poly1305@openssh.com",
                "aes256-gcm@openssh.com",
                "aes128-gcm@openssh.com",
                "aes256-ctr",
            ]
        );
        assert_eq!(
            names(&p.mac),
            [
                "hmac-sha2-512-etm@openssh.com",
                "hmac-sha2-256-etm@openssh.com"
            ]
        );
        let keys: Vec<String> = p.key.iter().map(ToString::to_string).collect();
        assert_eq!(
            keys,
            [
                "ssh-ed25519",
                "ecdsa-sha2-nistp256",
                "ecdsa-sha2-nistp384",
                "ecdsa-sha2-nistp521",
                "rsa-sha2-512",
                "rsa-sha2-256",
            ]
        );
    }

    #[test]
    fn no_profile_offers_weak_algorithms() {
        for profile in [CryptoProfile::Modern, CryptoProfile::Fips] {
            let p = preferred(profile).unwrap();
            let all: Vec<String> = names(&p.kex)
                .into_iter()
                .chain(names(&p.cipher))
                .chain(names(&p.mac))
                .map(str::to_owned)
                .chain(p.key.iter().map(ToString::to_string))
                .collect();
            for name in &all {
                assert!(!name.contains("sha1"), "{profile:?} offers {name}");
                assert!(!name.contains("cbc"), "{profile:?} offers {name}");
                assert!(!name.contains("group1-"), "{profile:?} offers {name}");
                assert_ne!(name, "ssh-rsa", "{profile:?} offers ssh-rsa");
            }
            assert!(names(&p.kex).contains(&"kex-strict-c-v00@openssh.com"));
        }
    }

    #[test]
    fn fips_uses_nist_only() {
        let p = preferred(CryptoProfile::Fips).unwrap();
        assert!(!names(&p.kex).iter().any(|k| k.contains("25519")));
        assert!(!names(&p.cipher).iter().any(|c| c.contains("chacha")));
        assert!(!p.key.contains(&Algorithm::Ed25519));
    }

    #[test]
    fn legacy_is_refused_for_now() {
        assert!(preferred(CryptoProfile::Legacy).is_err());
    }
}
