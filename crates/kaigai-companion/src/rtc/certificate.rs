//! The persisted DTLS certificate the browser pins through the pairing link.

use webrtc::peer_connection::certificate::RTCCertificate;

/// Generates a certificate and returns it as PEM (including the private key).
pub(crate) fn generate_pem() -> Result<String, String> {
    let key_pair =
        rcgen::KeyPair::generate().map_err(|error| format!("cannot generate DTLS key: {error}"))?;
    RTCCertificate::from_key_pair(key_pair)
        .map(|certificate| certificate.serialize_pem())
        .map_err(|error| format!("cannot generate DTLS certificate: {error}"))
}

pub(crate) fn parse_pem(pem: &str) -> Result<RTCCertificate, String> {
    RTCCertificate::from_pem(pem).map_err(|error| format!("invalid DTLS certificate: {error}"))
}

/// SHA-256 fingerprint in SDP notation: uppercase hex pairs joined by colons.
pub(crate) fn fingerprint(certificate: &RTCCertificate) -> Result<String, String> {
    certificate
        .get_fingerprints()
        .into_iter()
        .find(|fingerprint| fingerprint.algorithm == "sha-256")
        .map(|fingerprint| fingerprint.value.to_uppercase())
        .ok_or_else(|| "DTLS certificate has no SHA-256 fingerprint".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pem_round_trip_keeps_the_fingerprint() {
        let pem = generate_pem().unwrap();
        let first = fingerprint(&parse_pem(&pem).unwrap()).unwrap();
        let second = fingerprint(&parse_pem(&pem).unwrap()).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.len(), 32 * 3 - 1);
        assert!(
            first
                .chars()
                .all(|c| c == ':' || c.is_ascii_digit() || c.is_ascii_uppercase())
        );
    }
}
