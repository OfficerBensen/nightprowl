//! VNC authentication (RFC 6143 7.2.2): the server sends a 16-byte challenge and the
//! client returns it DES-encrypted with the password as the key. Only the first 8
//! bytes of the password count, and each key byte is bit-reversed (a quirk of the
//! original implementation). DES is weak: this is used only inside VeNCrypt's TLS, or
//! without it when the connection's profile is Legacy.

use des::Des;
use des::cipher::{Array, BlockCipherEncrypt, KeyInit};
use zeroize::Zeroizing;

pub const CHALLENGE_LEN: usize = 16;

/// The response to `challenge` for `password` (its UTF-8 bytes, as other viewers do).
pub fn response(password: &str, challenge: &[u8; CHALLENGE_LEN]) -> [u8; CHALLENGE_LEN] {
    response_bytes(password.as_bytes(), challenge)
}

fn response_bytes(password: &[u8], challenge: &[u8; CHALLENGE_LEN]) -> [u8; CHALLENGE_LEN] {
    let mut key = Zeroizing::new([0u8; 8]);
    for (k, &b) in key.iter_mut().zip(password) {
        *k = b.reverse_bits();
    }
    // The key schedule is zeroized on drop (des "zeroize" feature).
    let cipher = Des::new(&Array::from(*key));
    let mut out = [0u8; CHALLENGE_LEN];
    for (src, dst) in challenge
        .as_chunks::<8>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<8>().0)
    {
        let mut block = Array::from(*src);
        cipher.encrypt_block(&mut block);
        dst.copy_from_slice(&block);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn des_known_answer() {
        // FIPS 81 / classic DES test vector: key 133457799BBCDFF1, plaintext
        // 0123456789ABCDEF -> 85E813540F0AB405.
        let cipher = Des::new(&Array::from([
            0x13, 0x34, 0x57, 0x79, 0x9B, 0xBC, 0xDF, 0xF1,
        ]));
        let mut block = Array::from([0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF]);
        cipher.encrypt_block(&mut block);
        assert_eq!(
            block.as_slice(),
            &[0x85, 0xE8, 0x13, 0x54, 0x0F, 0x0A, 0xB4, 0x05]
        );
    }

    #[test]
    fn key_bytes_are_bit_reversed() {
        // Bit-reversed, these password bytes are the key of the test vector above.
        let password = [0xC8, 0x2C, 0xEA, 0x9E, 0xD9, 0x3D, 0xFB, 0x8F];
        let mut challenge = [0u8; 16];
        challenge[..8].copy_from_slice(&[0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF]);
        challenge[8..].copy_from_slice(&[0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF]);
        let r = response_bytes(&password, &challenge);
        // Each 8-byte half is encrypted on its own (ECB).
        assert_eq!(&r[..8], &[0x85, 0xE8, 0x13, 0x54, 0x0F, 0x0A, 0xB4, 0x05]);
        assert_eq!(r[..8], r[8..]);
    }

    #[test]
    fn only_eight_bytes_count() {
        let challenge = [3u8; 16];
        assert_eq!(
            response("password", &challenge),
            response("password-long", &challenge)
        );
        assert_ne!(
            response("password", &challenge),
            response("passwore", &challenge)
        );
    }

    #[test]
    fn short_passwords_are_zero_padded() {
        let challenge = [7u8; 16];
        let mut padded = String::from("ab");
        padded.push('\0');
        assert_eq!(response("ab", &challenge), response(&padded, &challenge));
    }
}
