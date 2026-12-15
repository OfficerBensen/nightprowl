//! SSH algorithm lists per crypto profile (see CLAUDE.md, Crypto). These are the only
//! algorithms offered to the server; russh's own defaults are never used.

use std::borrow::Cow;

use russh::keys::{Algorithm, EcdsaCurve, HashAlg};
use russh::{Preferred, cipher, compression, kex, mac};

use crate::db::models::CryptoProfile;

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

/// MACs only matter for CTR (and, in Legacy, CBC); the AEAD ciphers carry their own
/// integrity.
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

/// FIPS: NIST curves, AES-GCM, ECDSA and RSA-SHA2 only, with the NIST-curve ML-KEM
/// hybrid first.
const FIPS_KEX: &[kex::Name] = &[
    kex::MLKEM1024NISTP384_SHA384,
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

/// Legacy: the Modern lists first (so a capable server still negotiates them), then
/// finite-field DH, SHA-1, CBC and ssh-rsa for old network gear.
const LEGACY_KEX: &[kex::Name] = &[
    kex::MLKEM768X25519_SHA256,
    kex::CURVE25519,
    kex::CURVE25519_PRE_RFC_8731,
    kex::ECDH_SHA2_NISTP384,
    kex::ECDH_SHA2_NISTP256,
    kex::ECDH_SHA2_NISTP521,
    kex::DH_G16_SHA512,
    kex::DH_G14_SHA256,
    kex::DH_GEX_SHA256,
    kex::DH_G14_SHA1,
    kex::DH_GEX_SHA1,
    kex::DH_G1_SHA1,
    KEX_EXTENSIONS[0],
    KEX_EXTENSIONS[1],
];

const LEGACY_CIPHERS: &[cipher::Name] = &[
    cipher::CHACHA20_POLY1305,
    cipher::AES_256_GCM,
    cipher::AES_128_GCM,
    cipher::AES_256_CTR,
    cipher::AES_192_CTR,
    cipher::AES_128_CTR,
    cipher::AES_256_CBC,
    cipher::AES_192_CBC,
    cipher::AES_128_CBC,
    cipher::TRIPLE_DES_CBC,
];

const LEGACY_MACS: &[mac::Name] = &[
    mac::HMAC_SHA512_ETM,
    mac::HMAC_SHA256_ETM,
    mac::HMAC_SHA512,
    mac::HMAC_SHA256,
    mac::HMAC_SHA1_ETM,
    mac::HMAC_SHA1,
];

const LEGACY_KEYS: &[Algorithm] = &[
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
    Algorithm::Rsa { hash: None },
];

const NO_COMPRESSION: &[compression::Name] = &[compression::NONE];

/// Smallest RSA host key accepted. Legacy allows 1024-bit keys found on old gear.
pub fn min_rsa_bits(profile: CryptoProfile) -> u32 {
    match profile {
        CryptoProfile::Modern | CryptoProfile::Fips => 2048,
        CryptoProfile::Legacy => 1024,
    }
}

/// The algorithm lists for `profile`. `known_key_types` are the key types already
/// trusted for this host ("ssh-ed25519", "ssh-rsa", …): host-key algorithms matching
/// them are offered first, so the server presents the key we already trust instead of
/// a different one that would look like a changed key.
pub fn preferred(profile: CryptoProfile, known_key_types: &[String]) -> Preferred {
    let (kex, keys, cipher, macs) = match profile {
        CryptoProfile::Modern => (MODERN_KEX, MODERN_KEYS, MODERN_CIPHERS, ETM_MACS),
        CryptoProfile::Fips => (FIPS_KEX, FIPS_KEYS, FIPS_CIPHERS, ETM_MACS),
        CryptoProfile::Legacy => (LEGACY_KEX, LEGACY_KEYS, LEGACY_CIPHERS, LEGACY_MACS),
    };
    Preferred {
        kex: Cow::Borrowed(kex),
        key: order_host_keys(keys, known_key_types),
        host_key_certificates: Cow::Borrowed(&[]),
        cipher: Cow::Borrowed(cipher),
        mac: Cow::Borrowed(macs),
        compression: Cow::Borrowed(NO_COMPRESSION),
    }
}

/// Whether a signature/host-key algorithm uses a key of the stored `key_type`. RSA
/// keys are stored as "ssh-rsa" whatever hash signs with them.
fn matches_key_type(alg: &Algorithm, key_type: &str) -> bool {
    match alg {
        Algorithm::Rsa { .. } => key_type == "ssh-rsa",
        other => other.to_string() == key_type,
    }
}

fn order_host_keys(keys: &'static [Algorithm], known: &[String]) -> Cow<'static, [Algorithm]> {
    let is_known = |a: &Algorithm| known.iter().any(|k| matches_key_type(a, k));
    if !keys.iter().any(is_known) {
        return Cow::Borrowed(keys);
    }
    let (mut first, rest): (Vec<_>, Vec<_>) = keys.iter().cloned().partition(is_known);
    first.extend(rest);
    Cow::Owned(first)
}

/// Whether `name` (a kex, cipher, MAC or host-key algorithm) is in the Modern or FIPS
/// profile. Anything else could only have been negotiated through Legacy.
pub fn is_modern_or_fips(name: &str) -> bool {
    let kex = MODERN_KEX.iter().chain(FIPS_KEX).map(AsRef::as_ref);
    let ciphers = MODERN_CIPHERS.iter().chain(FIPS_CIPHERS).map(AsRef::as_ref);
    let macs = ETM_MACS.iter().map(AsRef::as_ref);
    kex.chain(ciphers).chain(macs).any(|n: &str| n == name)
        || MODERN_KEYS
            .iter()
            .chain(FIPS_KEYS)
            .any(|k| k.to_string() == name)
}

/// Whether the cipher carries its own integrity, so the negotiated MAC is unused.
pub fn is_aead(cipher: &str) -> bool {
    cipher == cipher::CHACHA20_POLY1305.as_ref()
        || cipher == cipher::AES_256_GCM.as_ref()
        || cipher == cipher::AES_128_GCM.as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names<T: AsRef<str>>(list: &[T]) -> Vec<&str> {
        list.iter().map(AsRef::as_ref).collect()
    }

    fn key_names(p: &Preferred) -> Vec<String> {
        p.key.iter().map(ToString::to_string).collect()
    }

    fn all_names(p: &Preferred) -> Vec<String> {
        names(&p.kex)
            .into_iter()
            .chain(names(&p.cipher))
            .chain(names(&p.mac))
            .map(str::to_owned)
            .chain(key_names(p))
            .collect()
    }

    #[test]
    fn modern_matches_spec_order() {
        let p = preferred(CryptoProfile::Modern, &[]);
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
        assert_eq!(
            key_names(&p),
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
    fn modern_and_fips_offer_no_weak_algorithms() {
        for profile in [CryptoProfile::Modern, CryptoProfile::Fips] {
            let p = preferred(profile, &[]);
            for name in all_names(&p) {
                assert!(!name.contains("sha1"), "{profile:?} offers {name}");
                assert!(!name.contains("cbc"), "{profile:?} offers {name}");
                assert!(
                    !name.starts_with("diffie-hellman"),
                    "{profile:?} offers {name}"
                );
                assert_ne!(name, "ssh-rsa", "{profile:?} offers ssh-rsa");
            }
        }
    }

    #[test]
    fn every_profile_requests_strict_kex() {
        for profile in [
            CryptoProfile::Modern,
            CryptoProfile::Fips,
            CryptoProfile::Legacy,
        ] {
            let p = preferred(profile, &[]);
            assert!(names(&p.kex).contains(&"kex-strict-c-v00@openssh.com"));
            assert!(names(&p.kex).contains(&"ext-info-c"));
        }
    }

    #[test]
    fn fips_uses_nist_only_with_mlkem_first() {
        let p = preferred(CryptoProfile::Fips, &[]);
        assert_eq!(names(&p.kex)[0], "mlkem1024nistp384-sha384");
        assert!(!names(&p.kex).iter().any(|k| k.contains("25519")));
        assert!(!names(&p.cipher).iter().any(|c| c.contains("chacha")));
        assert!(!names(&p.cipher).iter().any(|c| c.ends_with("-ctr")));
        assert!(!p.key.contains(&Algorithm::Ed25519));
    }

    #[test]
    fn legacy_prefers_modern_then_adds_old_algorithms() {
        let p = preferred(CryptoProfile::Legacy, &[]);
        let modern = preferred(CryptoProfile::Modern, &[]);
        // The Modern algorithms lead every list, in the same order.
        assert!(names(&p.kex).starts_with(&names(&modern.kex)[..2]));
        assert!(names(&p.cipher).starts_with(&names(&modern.cipher)));
        assert!(names(&p.mac).starts_with(&names(&modern.mac)));
        assert!(key_names(&p).starts_with(&key_names(&modern)));
        // And the old ones are there for gear that needs them.
        for needed in [
            "diffie-hellman-group14-sha1",
            "diffie-hellman-group1-sha1",
            "aes128-cbc",
            "3des-cbc",
            "hmac-sha1",
            "ssh-rsa",
        ] {
            assert!(
                all_names(&p).iter().any(|n| n == needed),
                "missing {needed}"
            );
        }
    }

    #[test]
    fn known_key_types_are_offered_first() {
        let p = preferred(CryptoProfile::Modern, &["ssh-rsa".into()]);
        assert_eq!(
            key_names(&p),
            [
                "rsa-sha2-512",
                "rsa-sha2-256",
                "ssh-ed25519",
                "ecdsa-sha2-nistp256",
                "ecdsa-sha2-nistp384",
                "ecdsa-sha2-nistp521",
            ]
        );
        let p = preferred(CryptoProfile::Modern, &["ecdsa-sha2-nistp384".into()]);
        assert_eq!(key_names(&p)[0], "ecdsa-sha2-nistp384");
        assert_eq!(key_names(&p).len(), 6);
        // A known type the profile does not offer changes nothing.
        let p = preferred(CryptoProfile::Fips, &["ssh-ed25519".into()]);
        assert_eq!(
            key_names(&p),
            key_names(&preferred(CryptoProfile::Fips, &[]))
        );
    }

    #[test]
    fn classifies_legacy_names() {
        for ok in [
            "curve25519-sha256",
            "mlkem1024nistp384-sha384",
            "aes256-gcm@openssh.com",
            "hmac-sha2-256-etm@openssh.com",
            "rsa-sha2-512",
            "ssh-ed25519",
        ] {
            assert!(is_modern_or_fips(ok), "{ok}");
        }
        for weak in [
            "diffie-hellman-group14-sha1",
            "diffie-hellman-group14-sha256",
            "aes128-cbc",
            "hmac-sha1",
            "hmac-sha2-256",
            "ssh-rsa",
        ] {
            assert!(!is_modern_or_fips(weak), "{weak}");
        }
        assert!(is_aead("chacha20-poly1305@openssh.com"));
        assert!(!is_aead("aes256-ctr"));
    }

    #[test]
    fn rsa_minimum_depends_on_profile() {
        assert_eq!(min_rsa_bits(CryptoProfile::Modern), 2048);
        assert_eq!(min_rsa_bits(CryptoProfile::Fips), 2048);
        assert_eq!(min_rsa_bits(CryptoProfile::Legacy), 1024);
    }
}
