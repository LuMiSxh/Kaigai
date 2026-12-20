//! Random secrets drawn from the OS RNG.

use std::fmt::Write as _;

const ALPHANUMERIC: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
/// Largest multiple of 62 below 256: bytes at or above it are rejected so
/// every character is equally likely.
const ALPHANUMERIC_LIMIT: u8 = 248;

/// Lowercase hex encoding.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// `byte_count` random bytes as lowercase hex.
pub(crate) fn random_hex(byte_count: usize) -> Result<String, String> {
    let mut bytes = vec![0_u8; byte_count];
    getrandom::fill(&mut bytes)
        .map_err(|error| format!("cannot generate random bytes: {error}"))?;
    Ok(hex(&bytes))
}

/// `len` random characters from `[A-Za-z0-9]`.
pub(crate) fn random_alphanumeric(len: usize) -> Result<String, String> {
    let mut out = String::with_capacity(len);
    let mut bytes = [0_u8; 64];
    while out.len() < len {
        getrandom::fill(&mut bytes)
            .map_err(|error| format!("cannot generate random bytes: {error}"))?;
        out.extend(
            bytes
                .iter()
                .filter(|byte| **byte < ALPHANUMERIC_LIMIT)
                .map(|byte| char::from(ALPHANUMERIC[usize::from(*byte) % ALPHANUMERIC.len()]))
                .take(len - out.len()),
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_is_lowercase_and_padded() {
        assert_eq!(hex(&[0x0a, 0xff, 0x00]), "0aff00");
    }

    #[test]
    fn alphanumeric_has_requested_length_and_alphabet() {
        let value = random_alphanumeric(200).unwrap();
        assert_eq!(value.len(), 200);
        assert!(value.chars().all(|c| c.is_ascii_alphanumeric()));
    }
}
