//! Relay-less WebRTC `DataChannel` transport.
//!
//! The companion PWA is hosted on GitHub Pages over HTTPS, so it cannot open a
//! `ws://` socket to the desktop. Instead it connects to the desktop over a
//! WebRTC `DataChannel` with no signaling or relay server: everything a browser
//! needs to know is in the pairing QR code.
//!
//! The protocol on the channel is the one of the WebSocket transport (see
//! [`crate::protocol`]), preceded by an authentication handshake.
//!
//! # Pairing link
//!
//! `https://lumisxh.github.io/Kaigai/#pair=<base64url(JSON) without padding>`
//!
//! ```text
//! { "v": 1,
//!   "h": ["192.168.1.5", ...],  // LAN IPv4 addresses (non-loopback, non-link-local; may be empty)
//!   "n": "Lucas-MacBook.local", // optional mDNS hostname, an extra host candidate
//!   "p": 7318,                  // fixed desktop UDP port
//!   "f": "AB:CD:...",           // DTLS certificate SHA-256 fingerprint, uppercase hex with colons
//!   "u": "<ice-ufrag>",         // desktop ICE ufrag, 16 chars [A-Za-z0-9]
//!   "w": "<ice-pwd>",           // desktop ICE pwd, 32 chars [A-Za-z0-9]
//!   "k": "<token>" }            // pairing token (same as the WebSocket transport, 64 hex chars)
//! ```
//!
//! The certificate, ufrag, pwd and port persist in `companion.json`, so a
//! pairing survives restarts. Only an IP change or "New pairing code" (which
//! rotates the token, ufrag and pwd) needs a re-scan.
//!
//! # Browser side
//!
//! 1. `pc = new RTCPeerConnection({ iceServers: [] })`;
//!    `dc = pc.createDataChannel("kaigai", { ordered: true })`.
//! 2. `offer = await pc.createOffer()`, then replace its `a=ice-ufrag` and
//!    `a=ice-pwd` values by one random string of 32 characters `[A-Za-z0-9]`
//!    (the same string for both) before `pc.setLocalDescription(offer)`. This
//!    is the only munging. webrtc-rs answers every binding request with a
//!    check of its own, signed with the browser's password, and only selects
//!    a candidate pair once the browser answers it; the browser's real
//!    password cannot be known otherwise (rust-libp2p does the same).
//! 3. Take the `mid` of the application m-line and set the synthesized answer
//!    (lines joined with `\r\n`, trailing `\r\n`):
//!
//! ```text
//! v=0
//! o=- 0 0 IN IP4 0.0.0.0
//! s=-
//! t=0 0
//! a=group:BUNDLE <mid>
//! a=ice-lite
//! m=application <p> UDP/DTLS/SCTP webrtc-datachannel
//! c=IN IP4 <first h or 0.0.0.0>
//! a=mid:<mid>
//! a=ice-ufrag:<u>
//! a=ice-pwd:<w>
//! a=fingerprint:sha-256 <f>
//! a=setup:passive
//! a=sctp-port:5000
//! a=max-message-size:16384   (`protocol::MAX_MESSAGE_BYTES`)
//! a=candidate:<i> 1 UDP <prio> <host> <p> typ host   (one per entry in h, plus n if present)
//! a=end-of-candidates
//! ```
//!
//! 4. The browser runs ICE (controlling) against the desktop's host candidates
//!    and verifies the desktop's DTLS certificate against `f`.
//!
//! # Desktop side
//!
//! - One UDP socket bound to `0.0.0.0:<p>` is shared by all peers ([`mux`]).
//! - A STUN binding request from an unknown address carries the USERNAME
//!   `<u>:<remote_ufrag>`. It is rejected unless the part before the colon is
//!   `u` and MESSAGE-INTEGRITY verifies with `w`. Otherwise a peer
//!   connection is created for that remote: ICE credentials `(u, w)`, ICE lite,
//!   DTLS server role, certificate fingerprint verification disabled (the
//!   browser's certificate is unknown), the muxed UDP network and the persisted
//!   certificate. Further addresses of the same remote ufrag join its peer. Its remote description is an offer rebuilt from the first
//!   request (`ice-ufrag` and `ice-pwd` = the remote ufrag, `a=setup:actpass`,
//!   `mid` 0; like rust-libp2p, the mid need not match the browser's because the
//!   answer is never transmitted).
//! - At most 4 peers at once; a peer that is not authenticated within 10 s is
//!   dropped. Only the data channel labelled `kaigai` is served.
//! - A connected peer that sends nothing (not even ICE consent checks) for 5 s
//!   is disconnected, and for 15 s is failed: the peer is then closed and its
//!   slot freed. A browser that merely loses Wi-Fi for a few seconds recovers
//!   from the disconnected state.
//!
//! # `DataChannel` handshake (JSON text messages)
//!
//! 1. desktop to browser: `{"type":"challenge","nonce":"<64 hex chars, 32 random bytes>"}`
//! 2. browser to desktop: `{"type":"auth","mac":"<hex HMAC-SHA256(key = UTF-8 token, message = UTF-8 nonce)>"}`
//! 3. The desktop compares in constant time. On a mismatch it sends
//!    `{"type":"unauthorized"}` and closes the peer connection. Otherwise the
//!    normal protocol starts: `hello`, `history` chunks, then events; the
//!    browser may send client commands.
//!
//! The browser authenticates the desktop by the DTLS fingerprint `f`; the
//! desktop authenticates the browser by the HMAC, which travels inside the DTLS
//! channel bound to the desktop's certificate, so a man in the middle cannot
//! relay it.
//!
//! The mux and the ICE settings are adapted from rust-libp2p's WebRTC transport
//! (MIT).

mod auth;
pub(crate) mod certificate;
mod mux;
mod peer;

use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use kaigai_core::runtime::AppServices;
use tokio::{
    sync::watch,
    task::{JoinHandle, JoinSet},
};

use crate::{config::CompanionConfig, pairing::PairingPayload, session::wait_for_stop};
use mux::{LocalIce, UdpMux};
use peer::PeerContext;

/// Limits of the transport; the defaults are the contract documented above.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RtcTuning {
    pub(crate) max_peers: usize,
    /// From the first binding request to a successful authentication.
    pub(crate) handshake_timeout: Duration,
    /// Silence from the browser after which ICE reports the peer disconnected.
    pub(crate) ice_disconnected: Duration,
    /// Further silence after which ICE fails and the peer is closed.
    pub(crate) ice_failed: Duration,
}

impl Default for RtcTuning {
    fn default() -> Self {
        Self {
            max_peers: 4,
            handshake_timeout: Duration::from_secs(10),
            ice_disconnected: Duration::from_secs(5),
            ice_failed: Duration::from_secs(10),
        }
    }
}

/// How long peers get to close on shutdown before they are cut off.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(3);

/// The running WebRTC transport.
pub(crate) struct RtcTransport {
    local_addr: SocketAddr,
    fingerprint: String,
    ice: LocalIce,
    token: String,
    hostname: Option<String>,
    task: JoinHandle<()>,
}

impl RtcTransport {
    /// Binds the UDP socket at `bind` and accepts peers until `shutdown` fires.
    /// Must run inside a tokio runtime context.
    pub(crate) fn start(
        services: AppServices,
        config: &CompanionConfig,
        bind: SocketAddr,
        tuning: RtcTuning,
        hostname: Option<String>,
        shutdown: watch::Receiver<bool>,
    ) -> Result<Self, String> {
        let certificate = certificate::parse_pem(&config.dtls_cert)?;
        let fingerprint = certificate::fingerprint(&certificate)?;
        let ice = LocalIce {
            ufrag: config.ice_ufrag.clone(),
            pwd: config.ice_pwd.clone(),
        };
        let mux = UdpMux::bind(bind, ice.clone(), shutdown.clone()).map_err(|error| {
            if error.kind() == std::io::ErrorKind::AddrInUse {
                format!("companion WebRTC port {} is already in use", bind.port())
            } else {
                format!("cannot bind companion WebRTC socket to {bind}: {error}")
            }
        })?;
        let local_addr = mux.local_addr();
        let context = Arc::new(PeerContext {
            certificate,
            ice: ice.clone(),
            token: config.token.clone(),
            tuning,
            services,
            shutdown: shutdown.clone(),
        });
        let task = tokio::spawn(accept_loop(mux, context, shutdown));
        tracing::info!(%local_addr, "companion WebRTC transport listening");
        Ok(Self {
            local_addr,
            fingerprint,
            ice,
            token: config.token.clone(),
            hostname,
            task,
        })
    }

    pub(crate) const fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// The pairing payload for a phone that can reach `hosts`.
    pub(crate) fn pairing(&self, hosts: Vec<Ipv4Addr>) -> PairingPayload {
        PairingPayload::new(
            hosts,
            self.hostname.clone(),
            self.local_addr.port(),
            self.fingerprint.clone(),
            (self.ice.ufrag.clone(), self.ice.pwd.clone()),
            self.token.clone(),
        )
    }

    /// Waits until every peer is closed and the UDP port is released.
    pub(crate) async fn closed(self) {
        let _ = self.task.await;
    }
}

async fn accept_loop(
    mut mux: UdpMux,
    context: Arc<PeerContext>,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut peers = JoinSet::new();
    loop {
        tokio::select! {
            () = wait_for_stop(&mut shutdown) => break,
            Some(_) = peers.join_next() => {}
            incoming = mux.next_peer() => {
                let Some(incoming) = incoming else { break };
                if peers.len() >= context.tuning.max_peers {
                    tracing::warn!(addr = %incoming.addr, "too many companion WebRTC peers");
                    incoming.mux.release();
                    continue;
                }
                let context = Arc::clone(&context);
                peers.spawn(async move { peer::run(&context, incoming).await });
            }
        }
    }
    let drained = tokio::time::timeout(SHUTDOWN_GRACE, async {
        while peers.join_next().await.is_some() {}
    })
    .await;
    if drained.is_err() {
        peers.shutdown().await;
    }
    mux.closed().await;
}

#[cfg(test)]
mod tests;
