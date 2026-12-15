//! Turns what a PKCS#11 token returns into SSH wire formats: public keys from key or
//! certificate attributes, and signature blobs from raw card signatures. Pure functions,
//! no card access, so they are unit-tested.

use russh::keys::HashAlg;
use russh::keys::ssh_key::public::{EcdsaPublicKey, KeyData, RsaPublicKey};
use russh::keys::ssh_key::{Mpint, PublicKey};
use sha2::{Digest, Sha256, Sha384, Sha512};
use x509_cert::Certificate;
use x509_cert::der::asn1::{ObjectIdentifier, OctetString, UintRef};
use x509_cert::der::{Decode, Reader, SliceReader};

const OID_RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
const OID_EC: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
const OID_P256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.3.1.7");
const OID_P384: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.132.0.34");
const OID_P521: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.132.0.35");

/// DigestInfo prefixes (RFC 8017 §9.2, note 1) for PKCS#1 v1.5 signatures made with the
/// raw CKM_RSA_PKCS mechanism, which every PIV card supports.
const DIGEST_INFO_SHA256: &[u8] = &[
    0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05,
    0x00, 0x04, 0x20,
];
const DIGEST_INFO_SHA512: &[u8] = &[
    0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03, 0x05,
    0x00, 0x04, 0x40,
];

/// Minimum RSA size accepted for card keys (CLAUDE.md, Crypto: modern only).
pub const MIN_RSA_BITS: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    P256,
    P384,
    P521,
}

impl Curve {
    fn from_oid(oid: ObjectIdentifier) -> Option<Self> {
        match oid {
            o if o == OID_P256 => Some(Curve::P256),
            o if o == OID_P384 => Some(Curve::P384),
            o if o == OID_P521 => Some(Curve::P521),
            _ => None,
        }
    }

    /// Bytes of each of r and s in a raw CKM_ECDSA signature.
    fn scalar_len(self) -> usize {
        match self {
            Curve::P256 => 32,
            Curve::P384 => 48,
            Curve::P521 => 66,
        }
    }

    fn ssh_name(self) -> &'static str {
        match self {
            Curve::P256 => "ecdsa-sha2-nistp256",
            Curve::P384 => "ecdsa-sha2-nistp384",
            Curve::P521 => "ecdsa-sha2-nistp521",
        }
    }
}

/// What kind of key a card holds, and how to sign with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    Rsa,
    Ec(Curve),
}

pub type EncodingError = String;

/// The SSH public key of an RSA key from its CKA_MODULUS and CKA_PUBLIC_EXPONENT.
pub fn rsa_public_key(modulus: &[u8], exponent: &[u8]) -> Result<PublicKey, EncodingError> {
    let n = Mpint::from_bytes(modulus).map_err(|e| format!("invalid RSA modulus: {e}"))?;
    let e = Mpint::from_bytes(exponent).map_err(|e| format!("invalid RSA exponent: {e}"))?;
    let bits = n.as_bytes().len() * 8;
    if bits < MIN_RSA_BITS {
        return Err(format!(
            "the card's RSA key is {bits} bits; at least {MIN_RSA_BITS} bits are required"
        ));
    }
    let key = RsaPublicKey::new(e, n).map_err(|e| format!("invalid RSA key: {e}"))?;
    Ok(PublicKey::from(KeyData::Rsa(key)))
}

/// The curve named by DER-encoded CKA_EC_PARAMS (an OID; explicit curves are refused).
pub fn curve_from_params(params: &[u8]) -> Result<Curve, EncodingError> {
    let oid = ObjectIdentifier::from_der(params)
        .map_err(|_| "the card's EC key uses an unsupported curve encoding".to_owned())?;
    Curve::from_oid(oid)
        .ok_or_else(|| format!("the card's EC key uses an unsupported curve ({oid})"))
}

/// The SSH public key of an EC key from CKA_EC_PARAMS and CKA_EC_POINT. The point is
/// normally a DER OCTET STRING around the SEC1 point; some modules return it bare.
pub fn ec_public_key(params: &[u8], point: &[u8]) -> Result<(PublicKey, Curve), EncodingError> {
    let curve = curve_from_params(params)?;
    let wrapped = OctetString::from_der(point).ok();
    let sec1 = match &wrapped {
        Some(os) if os.as_bytes().first() == Some(&0x04) => os.as_bytes(),
        _ => point,
    };
    let key =
        EcdsaPublicKey::from_sec1_bytes(sec1).map_err(|e| format!("invalid EC point: {e}"))?;
    Ok((PublicKey::from(KeyData::Ecdsa(key)), curve))
}

/// The SSH public key in a DER X.509 certificate (CKA_VALUE of the key's certificate),
/// for modules that expose no public-key object.
pub fn certificate_public_key(der: &[u8]) -> Result<(PublicKey, KeyKind), EncodingError> {
    let cert = Certificate::from_der(der)
        .map_err(|e| format!("could not read the card certificate: {e}"))?;
    let spki = &cert.tbs_certificate().subject_public_key_info();
    let bits = spki
        .subject_public_key
        .as_bytes()
        .ok_or_else(|| "the certificate's public key is malformed".to_owned())?;
    let alg = spki.algorithm.oid;
    if alg == OID_RSA {
        let (n, e) = parse_pkcs1_public(bits)?;
        Ok((rsa_public_key(&n, &e)?, KeyKind::Rsa))
    } else if alg == OID_EC {
        let params = spki
            .algorithm
            .parameters
            .as_ref()
            .ok_or_else(|| "the certificate's EC key names no curve".to_owned())?;
        let oid: ObjectIdentifier = params.decode_as().map_err(|_| {
            "the certificate's EC key uses an unsupported curve encoding".to_owned()
        })?;
        let curve = Curve::from_oid(oid)
            .ok_or_else(|| format!("the card's EC key uses an unsupported curve ({oid})"))?;
        let key =
            EcdsaPublicKey::from_sec1_bytes(bits).map_err(|e| format!("invalid EC point: {e}"))?;
        Ok((PublicKey::from(KeyData::Ecdsa(key)), KeyKind::Ec(curve)))
    } else {
        Err(format!(
            "the card certificate's key type ({alg}) is not supported"
        ))
    }
}

/// RSAPublicKey ::= SEQUENCE { modulus INTEGER, publicExponent INTEGER } (RFC 8017 A.1.1).
fn parse_pkcs1_public(der: &[u8]) -> Result<(Vec<u8>, Vec<u8>), EncodingError> {
    let malformed = |_| "the certificate's RSA key is malformed".to_owned();
    let mut reader = SliceReader::new(der).map_err(malformed)?;
    let (n, e) = reader
        .sequence(|seq| {
            let n = UintRef::decode(seq)?;
            let e = UintRef::decode(seq)?;
            Ok((n.as_bytes().to_vec(), e.as_bytes().to_vec()))
        })
        .map_err(malformed)?;
    Ok((n, e))
}

/// What to hand to C_Sign, and how to wrap the result.
#[derive(Debug, PartialEq, Eq)]
pub struct SignRequest {
    /// Input for CKM_RSA_PKCS (DigestInfo || digest) or CKM_ECDSA (digest).
    pub input: Vec<u8>,
    algorithm: &'static str,
    kind: KeyKind,
}

/// Hashes `data` for the card. RSA uses SHA-2 only; a server that accepts nothing but
/// SHA-1 `ssh-rsa` cannot use a card key.
pub fn sign_request(
    kind: KeyKind,
    hash: Option<HashAlg>,
    data: &[u8],
) -> Result<SignRequest, EncodingError> {
    let (input, algorithm) = match kind {
        KeyKind::Rsa => match hash {
            Some(HashAlg::Sha256) => (
                [DIGEST_INFO_SHA256, Sha256::digest(data).as_slice()].concat(),
                "rsa-sha2-256",
            ),
            Some(HashAlg::Sha512) => (
                [DIGEST_INFO_SHA512, Sha512::digest(data).as_slice()].concat(),
                "rsa-sha2-512",
            ),
            _ => {
                return Err(
                    "smart-card RSA keys sign with rsa-sha2-256 or rsa-sha2-512 only; the server accepts only SHA-1 (ssh-rsa)"
                        .to_owned(),
                );
            }
        },
        // RFC 5656 §6.2.1: the hash follows the curve size.
        KeyKind::Ec(curve) => {
            let digest = match curve {
                Curve::P256 => Sha256::digest(data).to_vec(),
                Curve::P384 => Sha384::digest(data).to_vec(),
                Curve::P521 => Sha512::digest(data).to_vec(),
            };
            (digest, curve.ssh_name())
        }
    };
    Ok(SignRequest {
        input,
        algorithm,
        kind,
    })
}

fn put_string(out: &mut Vec<u8>, bytes: &[u8]) -> Result<(), EncodingError> {
    let len = u32::try_from(bytes.len()).map_err(|_| "signature is too large".to_owned())?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(bytes);
    Ok(())
}

/// RFC 4251 §5 mpint of an unsigned big-endian integer.
fn put_mpint(out: &mut Vec<u8>, magnitude: &[u8]) -> Result<(), EncodingError> {
    let start = magnitude
        .iter()
        .position(|&b| b != 0)
        .unwrap_or(magnitude.len());
    let trimmed = &magnitude[start..];
    if trimmed.first().is_some_and(|&b| b & 0x80 != 0) {
        put_string(out, &[&[0u8][..], trimmed].concat())
    } else {
        put_string(out, trimmed)
    }
}

/// The SSH signature blob (RFC 4253 §6.6 / RFC 5656 §3.1.2) for the card's raw signature:
/// `string algorithm || string signature`.
pub fn signature_blob(req: &SignRequest, raw: &[u8]) -> Result<Vec<u8>, EncodingError> {
    let mut sig = Vec::new();
    match req.kind {
        KeyKind::Rsa => sig.extend_from_slice(raw),
        KeyKind::Ec(curve) => {
            let n = curve.scalar_len();
            if raw.len() != 2 * n {
                return Err(format!(
                    "the card returned a {}-byte ECDSA signature; expected {}",
                    raw.len(),
                    2 * n
                ));
            }
            put_mpint(&mut sig, &raw[..n])?;
            put_mpint(&mut sig, &raw[n..])?;
        }
    }
    let mut blob = Vec::new();
    put_string(&mut blob, req.algorithm.as_bytes())?;
    put_string(&mut blob, &sig)?;
    Ok(blob)
}

#[cfg(test)]
mod tests {
    use super::*;

    // DER OID for P-256 and an uncompressed point on it (the generator).
    const P256_PARAMS: &[u8] = &[0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
    const P256_G: &str = "046b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c2964fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5";

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn ec_point_is_read_wrapped_or_bare() {
        let point = hex(P256_G);
        let mut wrapped = vec![0x04, 65];
        wrapped.extend_from_slice(&point);
        let (a, curve) = ec_public_key(P256_PARAMS, &wrapped).unwrap();
        let (b, _) = ec_public_key(P256_PARAMS, &point).unwrap();
        assert_eq!(curve, Curve::P256);
        assert_eq!(a, b);
        assert_eq!(a.algorithm().as_str(), "ecdsa-sha2-nistp256");
    }

    #[test]
    fn certificate_keys_match_public_key_objects() {
        // Throwaway self-signed certificates (tests/fixtures; private keys discarded).
        let ec = include_bytes!("../../tests/fixtures/piv-p384.der");
        let (key, kind) = certificate_public_key(ec).unwrap();
        assert_eq!(kind, KeyKind::Ec(Curve::P384));
        let p384 = [0x06, 0x05, 0x2b, 0x81, 0x04, 0x00, 0x22];
        let point = hex(
            "04b5df4de31df0980855d629aa0790b758541512f5c9702c1066b6d7fd385b195b0300e9bf6512bca037eb49c03923a88ca9b5da973dfdb9309fcac2cf9a887c2b50b54ab6a6b5d35d8570c3c4aff559c3279a91584e7ec88054d390e6f2a603ed",
        );
        assert_eq!(ec_public_key(&p384, &point).unwrap().0, key);

        let rsa = include_bytes!("../../tests/fixtures/piv-rsa2048.der");
        let (key, kind) = certificate_public_key(rsa).unwrap();
        assert_eq!(kind, KeyKind::Rsa);
        assert!(key.algorithm().is_rsa());
        assert!(certificate_public_key(&rsa[..100]).is_err());
    }

    #[test]
    fn unknown_curves_are_refused() {
        // secp256k1
        let params = [0x06, 0x05, 0x2b, 0x81, 0x04, 0x00, 0x0a];
        assert!(curve_from_params(&params).is_err());
    }

    #[test]
    fn small_rsa_keys_are_refused() {
        assert!(rsa_public_key(&[0xc3; 128], &[1, 0, 1]).is_err());
        let key = rsa_public_key(&[0xc3; 256], &[1, 0, 1]).unwrap();
        assert!(key.algorithm().is_rsa());
    }

    #[test]
    fn rsa_input_is_digest_info_and_sha1_is_refused() {
        let req = sign_request(KeyKind::Rsa, Some(HashAlg::Sha256), b"abc").unwrap();
        assert_eq!(&req.input[..19], DIGEST_INFO_SHA256);
        assert_eq!(req.input.len(), 19 + 32);
        let req = sign_request(KeyKind::Rsa, Some(HashAlg::Sha512), b"abc").unwrap();
        assert_eq!(req.input.len(), 19 + 64);
        assert!(sign_request(KeyKind::Rsa, None, b"abc").is_err());
    }

    #[test]
    fn ecdsa_hash_follows_curve() {
        for (curve, len) in [(Curve::P256, 32), (Curve::P384, 48), (Curve::P521, 64)] {
            let req = sign_request(KeyKind::Ec(curve), None, b"abc").unwrap();
            assert_eq!(req.input.len(), len);
        }
    }

    #[test]
    fn ecdsa_blob_uses_mpints() {
        let req = sign_request(KeyKind::Ec(Curve::P256), None, b"x").unwrap();
        let mut raw = vec![0u8; 64];
        raw[0] = 0x80; // r needs a sign byte
        raw[33] = 0x01; // s has leading zeros to strip
        let blob = signature_blob(&req, &raw).unwrap();
        let name = b"ecdsa-sha2-nistp256";
        assert_eq!(&blob[..4], &(name.len() as u32).to_be_bytes());
        assert_eq!(&blob[4..4 + name.len()], name);
        let sig = &blob[4 + name.len() + 4..];
        // r: 33 bytes (0x00 pad + 32), s: 31 bytes (leading zero stripped)
        assert_eq!(&sig[..4], &33u32.to_be_bytes());
        assert_eq!(sig[4], 0);
        assert_eq!(sig[5], 0x80);
        assert_eq!(&sig[4 + 33..4 + 33 + 4], &31u32.to_be_bytes());
        assert!(signature_blob(&req, &raw[..63]).is_err());
    }

    #[test]
    fn rsa_blob_is_raw_signature() {
        let req = sign_request(KeyKind::Rsa, Some(HashAlg::Sha512), b"x").unwrap();
        let blob = signature_blob(&req, &[9; 256]).unwrap();
        assert_eq!(&blob[4..16], b"rsa-sha2-512");
        assert_eq!(&blob[16..20], &256u32.to_be_bytes());
    }
}
