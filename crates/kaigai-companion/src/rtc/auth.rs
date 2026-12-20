//! Challenge/response that authenticates the browser inside the `DataChannel`.

use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;

use crate::{random::hex, session::tokens_match};

/// Sent before closing a peer that failed the challenge.
pub(crate) const UNAUTHORIZED_FRAME: &str = r#"{"type":"unauthorized"}"#;

pub(crate) fn challenge_frame(nonce: &str) -> String {
    format!(r#"{{"type":"challenge","nonce":"{nonce}"}}"#)
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ClientFrame {
    Auth { mac: String },
}

/// Hex HMAC-SHA256 keyed with the token over the nonce's UTF-8 bytes.
fn expected_mac(token: &str, nonce: &str) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(token.as_bytes()).expect("HMAC accepts keys of any length");
    mac.update(nonce.as_bytes());
    hex(&mac.finalize().into_bytes())
}

/// True when `frame` is an `auth` message carrying the right MAC for `nonce`.
pub(crate) fn frame_authenticates(token: &str, nonce: &str, frame: &str) -> bool {
    match serde_json::from_str::<ClientFrame>(frame) {
        Ok(ClientFrame::Auth { mac }) => {
            tokens_match(&expected_mac(token, nonce), &mac.to_ascii_lowercase())
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_matches_the_rfc_4231_style_vector() {
        // key "Jefe", data "what do ya want for nothing?" (RFC 4231 test case 2)
        assert_eq!(
            expected_mac("Jefe", "what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn only_a_correct_auth_frame_passes() {
        let mac = expected_mac("tok", "nonce");
        let good = format!(r#"{{"type":"auth","mac":"{mac}"}}"#);
        assert!(frame_authenticates("tok", "nonce", &good));
        assert!(!frame_authenticates("other", "nonce", &good));
        assert!(!frame_authenticates("tok", "nonce2", &good));
        assert!(!frame_authenticates(
            "tok",
            "nonce",
            r#"{"type":"auth","mac":"00"}"#
        ));
        assert!(!frame_authenticates("tok", "nonce", r#"{"type":"stop"}"#));
        assert!(!frame_authenticates("tok", "nonce", "garbage"));
    }
}
