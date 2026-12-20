//! The pairing payload carried by the QR code, and the LAN addresses it lists.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Serialize;

const PAIRING_PAGE: &str = "https://lumisxh.github.io/Kaigai/";
const PAYLOAD_VERSION: u8 = 1;

/// JSON inside the `#pair=` fragment; see [`crate::rtc`] for the contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PairingPayload {
    pub v: u8,
    /// LAN IPv4 addresses of the desktop.
    pub h: Vec<Ipv4Addr>,
    /// mDNS hostname, an extra host candidate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub n: Option<String>,
    /// UDP port of the WebRTC transport.
    pub p: u16,
    /// DTLS certificate fingerprint (SDP notation).
    pub f: String,
    /// ICE username fragment.
    pub u: String,
    /// ICE password.
    pub w: String,
    /// Pairing token.
    pub k: String,
}

impl PairingPayload {
    #[must_use]
    pub fn new(
        hosts: Vec<Ipv4Addr>,
        hostname: Option<String>,
        port: u16,
        fingerprint: String,
        ice: (String, String),
        token: String,
    ) -> Self {
        Self {
            v: PAYLOAD_VERSION,
            h: hosts,
            n: hostname,
            p: port,
            f: fingerprint,
            u: ice.0,
            w: ice.1,
            k: token,
        }
    }

    /// The link the QR code encodes.
    #[must_use]
    pub fn link(&self) -> String {
        let json = serde_json::to_vec(self).unwrap_or_default();
        format!("{PAIRING_PAGE}#pair={}", URL_SAFE_NO_PAD.encode(json))
    }
}

/// Address of the interface that routes to the LAN; connecting a UDP socket
/// selects a route without sending any packet.
pub(crate) fn lan_ipv4() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

/// Every non-loopback, non-link-local IPv4 address of this machine, the
/// routed one ([`lan_ipv4`]) first.
pub(crate) fn lan_ipv4s() -> Vec<Ipv4Addr> {
    let mut hosts: Vec<Ipv4Addr> = lan_ipv4().into_iter().collect();
    for interface in webrtc::util::ifaces::ifaces().unwrap_or_default() {
        if let Some(IpAddr::V4(ip)) = interface.addr.map(|addr| addr.ip())
            && !ip.is_loopback()
            && !ip.is_link_local()
            && !ip.is_unspecified()
            && !hosts.contains(&ip)
        {
            hosts.push(ip);
        }
    }
    hosts
}

/// The `<name>.local` mDNS hostname of this Mac, when it has one.
#[cfg(target_os = "macos")]
pub(crate) fn mdns_hostname() -> Option<String> {
    let output = std::process::Command::new("hostname").output().ok()?;
    let name = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    name.to_ascii_lowercase()
        .ends_with(".local")
        .then_some(name)
}

#[cfg(not(target_os = "macos"))]
pub(crate) const fn mdns_hostname() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload(hostname: Option<&str>) -> PairingPayload {
        PairingPayload::new(
            vec![Ipv4Addr::new(192, 168, 1, 5)],
            hostname.map(str::to_owned),
            7318,
            "AB:CD".into(),
            ("ufrag".into(), "pwd".into()),
            "tok".into(),
        )
    }

    #[test]
    fn payload_json_uses_the_contract_field_names() {
        assert_eq!(
            serde_json::to_string(&payload(Some("Mac.local"))).unwrap(),
            r#"{"v":1,"h":["192.168.1.5"],"n":"Mac.local","p":7318,"f":"AB:CD","u":"ufrag","w":"pwd","k":"tok"}"#
        );
        assert_eq!(
            serde_json::to_string(&payload(None)).unwrap(),
            r#"{"v":1,"h":["192.168.1.5"],"p":7318,"f":"AB:CD","u":"ufrag","w":"pwd","k":"tok"}"#
        );
    }

    #[test]
    fn link_is_unpadded_base64url_in_the_fragment() {
        assert_eq!(
            payload(None).link(),
            "https://lumisxh.github.io/Kaigai/#pair=eyJ2IjoxLCJoIjpbIjE5Mi4xNjguMS41Il0sInAiOjczMTgsImYiOiJBQjpDRCIsInUiOiJ1ZnJhZyIsInciOiJwd2QiLCJrIjoidG9rIn0"
        );
    }
}
