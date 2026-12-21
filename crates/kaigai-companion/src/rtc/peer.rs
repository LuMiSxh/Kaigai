//! One browser peer: negotiation, authentication, then the shared session.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use kaigai_core::runtime::AppServices;
use tokio::sync::{mpsc, watch};
use webrtc::{
    api::{APIBuilder, setting_engine::SettingEngine},
    data_channel::RTCDataChannel,
    dtls_transport::dtls_role::DTLSRole,
    ice::{network_type::NetworkType, udp_mux::UDPMux, udp_network::UDPNetwork},
    peer_connection::{
        RTCPeerConnection, certificate::RTCCertificate, configuration::RTCConfiguration,
        peer_connection_state::RTCPeerConnectionState,
        sdp::session_description::RTCSessionDescription,
    },
};

use super::{
    RtcTuning, auth,
    mux::{Incoming, LocalIce},
};
use crate::{
    protocol::MAX_MESSAGE_BYTES,
    random::random_hex,
    session::{Channel, ChannelClosed, serve_client, wait_for_stop},
};

const DATA_CHANNEL_LABEL: &str = "kaigai";
/// How long a rejected browser gets to read `unauthorized` before teardown.
const REJECT_GRACE: Duration = Duration::from_secs(2);
const NONCE_BYTES: usize = 32;
const INBOUND_QUEUE: usize = 64;
/// Certificate fingerprint verification is off, so the offer carries a dummy.
const DUMMY_FINGERPRINT: &str = "FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF:FF";

/// What every peer of one transport shares.
pub(crate) struct PeerContext {
    pub(crate) certificate: RTCCertificate,
    pub(crate) ice: LocalIce,
    pub(crate) token: String,
    pub(crate) tuning: RtcTuning,
    pub(crate) services: AppServices,
    pub(crate) shutdown: watch::Receiver<bool>,
}

/// Runs one peer to completion and releases its slot in the mux.
pub(crate) async fn run(context: &PeerContext, incoming: Incoming) {
    let Incoming {
        addr,
        remote_ufrag,
        mux,
    } = incoming;
    tracing::debug!(%addr, "companion WebRTC peer connecting");
    let udp: Arc<dyn UDPMux + Send + Sync> = mux.clone();
    if let Err(error) = serve(context, udp, addr, &remote_ufrag).await {
        tracing::debug!(%addr, %error, "companion WebRTC peer ended");
    }
    mux.release();
}

/// Frames from the browser; `None` marks the end of the connection.
type Inbound = Option<String>;

async fn serve(
    context: &PeerContext,
    udp: Arc<dyn UDPMux + Send + Sync>,
    addr: std::net::SocketAddr,
    remote_ufrag: &str,
) -> Result<(), String> {
    let connection = build_connection(context, udp).await?;
    let (inbound_tx, inbound_rx) = mpsc::channel::<Inbound>(INBOUND_QUEUE);
    let (link_tx, link_rx) = mpsc::channel::<Arc<RTCDataChannel>>(1);
    watch_connection(&connection, inbound_tx, link_tx);

    let mut shutdown = context.shutdown.clone();
    let outcome = tokio::select! {
        () = wait_for_stop(&mut shutdown) => Ok(()),
        outcome = session(context, &connection, addr, remote_ufrag, link_rx, inbound_rx) => outcome,
    };
    let _ = connection.close().await;
    outcome
}

async fn session(
    context: &PeerContext,
    connection: &RTCPeerConnection,
    addr: std::net::SocketAddr,
    remote_ufrag: &str,
    link_rx: mpsc::Receiver<Arc<RTCDataChannel>>,
    inbound: mpsc::Receiver<Inbound>,
) -> Result<(), String> {
    let handshake = handshake(context, connection, addr, remote_ufrag, link_rx, inbound);
    let mut channel = tokio::time::timeout(context.tuning.handshake_timeout, handshake)
        .await
        .map_err(|_| "handshake timed out".to_owned())??;
    tracing::info!(%addr, "companion WebRTC client authenticated");
    serve_client(
        &mut channel,
        context.services.clone(),
        context.shutdown.clone(),
    )
    .await;
    Ok(())
}

async fn handshake(
    context: &PeerContext,
    connection: &RTCPeerConnection,
    addr: std::net::SocketAddr,
    remote_ufrag: &str,
    mut link_rx: mpsc::Receiver<Arc<RTCDataChannel>>,
    inbound: mpsc::Receiver<Inbound>,
) -> Result<RtcChannel, String> {
    negotiate(connection, addr, remote_ufrag).await?;
    let data_channel = link_rx
        .recv()
        .await
        .ok_or("connection closed before the data channel opened")?;
    let mut channel = RtcChannel {
        data_channel,
        inbound,
    };
    let nonce = random_hex(NONCE_BYTES)?;
    channel
        .send(auth::challenge_frame(&nonce))
        .await
        .map_err(|_| "cannot send challenge")?;
    let reply = channel
        .recv()
        .await
        .ok_or("connection closed before auth")?;
    if auth::frame_authenticates(&context.token, &nonce, &reply) {
        Ok(channel)
    } else {
        channel.reject().await;
        Err("client failed authentication".to_owned())
    }
}

async fn negotiate(
    connection: &RTCPeerConnection,
    addr: std::net::SocketAddr,
    remote_ufrag: &str,
) -> Result<(), String> {
    let offer = RTCSessionDescription::offer(remote_offer(addr, remote_ufrag))
        .map_err(|error| format!("invalid offer: {error}"))?;
    connection
        .set_remote_description(offer)
        .await
        .map_err(|error| format!("cannot apply offer: {error}"))?;
    let answer = connection
        .create_answer(None)
        .await
        .map_err(|error| format!("cannot create answer: {error}"))?;
    connection
        .set_local_description(answer)
        .await
        .map_err(|error| format!("cannot apply answer: {error}"))
}

/// The offer a browser would have sent, rebuilt from its first binding
/// request (the browser sets its ICE ufrag and pwd to one same string). Its `mid` need not match the browser's: the answer never leaves
/// the desktop.
fn remote_offer(addr: std::net::SocketAddr, remote_ufrag: &str) -> String {
    let ip = addr.ip();
    let version = if ip.is_ipv4() { "IP4" } else { "IP6" };
    [
        "v=0".to_owned(),
        format!("o=- 0 0 IN {version} {ip}"),
        "s=-".to_owned(),
        format!("c=IN {version} {ip}"),
        "t=0 0".to_owned(),
        format!(
            "m=application {} UDP/DTLS/SCTP webrtc-datachannel",
            addr.port()
        ),
        "a=mid:0".to_owned(),
        "a=ice-options:ice2".to_owned(),
        format!("a=ice-ufrag:{remote_ufrag}"),
        // The agent answers every check with a check of its own, signed with
        // this password; the browser only accepts it because it chose the
        // same string for ufrag and pwd.
        format!("a=ice-pwd:{remote_ufrag}"),
        format!("a=fingerprint:sha-256 {DUMMY_FINGERPRINT}"),
        "a=setup:actpass".to_owned(),
        "a=sctp-port:5000".to_owned(),
        format!("a=max-message-size:{MAX_MESSAGE_BYTES}"),
        String::new(),
    ]
    .join("\r\n")
}

async fn build_connection(
    context: &PeerContext,
    udp: Arc<dyn UDPMux + Send + Sync>,
) -> Result<RTCPeerConnection, String> {
    let mut engine = SettingEngine::default();
    engine.set_ice_credentials(context.ice.ufrag.clone(), context.ice.pwd.clone());
    engine.set_lite(true);
    engine.set_udp_network(UDPNetwork::Muxed(udp));
    engine.set_network_types(vec![NetworkType::Udp4]);
    // The browser's ICE consent checks are the liveness signal: silence
    // fails the connection, which ends the peer and frees its slot.
    engine.set_ice_timeouts(
        Some(context.tuning.ice_disconnected),
        Some(context.tuning.ice_failed),
        None,
    );
    // Candidates are never advertised, but the agent needs one to pair with
    // the browser's address, also on a machine without another interface.
    engine.set_include_loopback_candidate(true);
    // The browser's certificate is unknown; it authenticates with the token.
    engine.disable_certificate_fingerprint_verification(true);
    // Without this both sides send a ClientHello and DTLS never completes.
    engine
        .set_answering_dtls_role(DTLSRole::Server)
        .map_err(|error| format!("cannot set DTLS role: {error}"))?;
    // Every candidate shares the one muxed connection, so a single local
    // candidate is enough (webrtc-rs issue 662, same workaround as rust-libp2p).
    let first = AtomicBool::new(true);
    engine.set_ip_filter(Box::new(move |_| first.swap(false, Ordering::Relaxed)));

    let configuration = RTCConfiguration {
        certificates: vec![context.certificate.clone()],
        ..RTCConfiguration::default()
    };
    APIBuilder::new()
        .with_setting_engine(engine)
        .build()
        .new_peer_connection(configuration)
        .await
        .map_err(|error| format!("cannot create peer connection: {error}"))
}

/// Forwards the `kaigai` data channel (its frames and its end) and the end of
/// the connection to the session.
fn watch_connection(
    connection: &RTCPeerConnection,
    inbound: mpsc::Sender<Inbound>,
    link: mpsc::Sender<Arc<RTCDataChannel>>,
) {
    let state_inbound = inbound.clone();
    connection.on_data_channel(Box::new(move |channel| {
        let inbound = inbound.clone();
        let link = link.clone();
        Box::pin(async move {
            if channel.label() != DATA_CHANNEL_LABEL {
                return;
            }
            let frames = inbound.clone();
            channel.on_message(Box::new(move |message| {
                let frames = frames.clone();
                Box::pin(async move {
                    if message.is_string
                        && let Ok(text) = String::from_utf8(message.data.to_vec())
                    {
                        let _ = frames.send(Some(text)).await;
                    }
                })
            }));
            channel.on_close(Box::new(move || {
                let inbound = inbound.clone();
                Box::pin(async move {
                    let _ = inbound.send(None).await;
                })
            }));
            let _ = link.send(channel).await;
        })
    }));
    connection.on_peer_connection_state_change(Box::new(move |state| {
        let inbound = state_inbound.clone();
        Box::pin(async move {
            if matches!(
                state,
                RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed
            ) {
                let _ = inbound.send(None).await;
            }
        })
    }));
}

struct RtcChannel {
    data_channel: Arc<RTCDataChannel>,
    inbound: mpsc::Receiver<Inbound>,
}

impl RtcChannel {
    /// Tells the browser it is unauthorized and waits briefly for it to hang
    /// up, so the message is not lost to an immediate teardown.
    async fn reject(&mut self) {
        if self.send(auth::UNAUTHORIZED_FRAME.to_owned()).await.is_ok() {
            let hang_up = async { while self.recv().await.is_some() {} };
            let _ = tokio::time::timeout(REJECT_GRACE, hang_up).await;
        }
    }
}

impl Channel for RtcChannel {
    async fn recv(&mut self) -> Option<String> {
        self.inbound.recv().await.flatten()
    }

    async fn send(&mut self, text: String) -> Result<(), ChannelClosed> {
        self.data_channel
            .send_text(text)
            .await
            .map(drop)
            .map_err(|_| ChannelClosed)
    }
}
