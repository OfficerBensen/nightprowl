//! Incremental UTF-8 decoding of terminal output. SSH data arrives in arbitrary chunks,
//! so a multi-byte character can be split across two of them.

/// Longest incomplete UTF-8 sequence that can be carried to the next chunk.
const MAX_PENDING: usize = 3;

#[derive(Default)]
pub struct Utf8Decoder {
    pending: Vec<u8>,
}

impl Utf8Decoder {
    /// Decodes `input`, holding back a trailing incomplete character for the next call.
    /// Invalid bytes become U+FFFD.
    pub fn decode(&mut self, input: &[u8]) -> String {
        let mut buf = std::mem::take(&mut self.pending);
        buf.extend_from_slice(input);
        let mut out = String::with_capacity(buf.len());
        let mut rest: &[u8] = &buf;
        loop {
            match std::str::from_utf8(rest) {
                Ok(s) => {
                    out.push_str(s);
                    break;
                }
                Err(e) => {
                    let (valid, after) = rest.split_at(e.valid_up_to());
                    out.push_str(std::str::from_utf8(valid).unwrap_or_default());
                    match e.error_len() {
                        None if after.len() <= MAX_PENDING => {
                            self.pending = after.to_vec();
                            break;
                        }
                        None => {
                            out.push('\u{FFFD}');
                            break;
                        }
                        Some(n) => {
                            out.push('\u{FFFD}');
                            rest = after.get(n..).unwrap_or_default();
                        }
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_split_characters() {
        let bytes = "héllo €".as_bytes();
        let mut d = Utf8Decoder::default();
        let mut out = String::new();
        for chunk in bytes.chunks(1) {
            out.push_str(&d.decode(chunk));
        }
        assert_eq!(out, "héllo €");
    }

    #[test]
    fn replaces_invalid_bytes() {
        let mut d = Utf8Decoder::default();
        assert_eq!(d.decode(b"a\xffb"), "a\u{FFFD}b");
        // An incomplete sequence followed by ASCII is invalid, not pending.
        assert_eq!(d.decode(b"\xe2\x82x"), "\u{FFFD}x");
    }
}
