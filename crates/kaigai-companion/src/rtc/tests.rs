//! End to end over loopback: a webrtc-rs client plays the browser.

use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use kaigai_core::{paths::AppPaths, runtime::AppServices};
use serde_json::Value;
use sha2::Sha256;
use tokio::{net::UdpSocket, runtime::Handle, sync::mpsc, time::timeout};
use webrtc::{
    api::{APIBuilder, setting_engine::SettingEngine},
    data_channel::RTCDataChannel,
    peer_connection::{
        RTCPeerConnection, configuration::RTCConfiguration,
        sdp::session_description::RTCSessionDescription,
    },
    stun::{
        agent::TransactionId,
        attributes::ATTR_USERNAME,
        integrity::MessageIntegrity,
        message::{BINDING_REQUEST, Message},
        textattrs::TextAttribute,
    },
};

use super::RtcTuning;
use crate::{CompanionConfig, CompanionServer, random::hex};

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const BROWSER_A: &str = "browserCredentialsA0123456789";
const BROWSER_B: &str = "browserCredentialsB0123456789";
const WAIT: Duration = Duration::from_secs(20);

fn start_server(root: &std::path::Path) -> CompanionServer {
    start_tuned_server(root, RtcTuning::default())
}

fn start_tuned_server(root: &std::path::Path, tuning: RtcTuning) -> CompanionServer {
    start_server_with(AppServices::new(AppPaths::from_root(root)), root, tuning)
}

fn start_server_with(
    services: AppServices,
    root: &std::path::Path,
    tuning: RtcTuning,
) -> CompanionServer {
    let config = CompanionConfig {
        token: TOKEN.into(),
        ..CompanionConfig::load(root).unwrap()
    };
    CompanionServer::start_tuned(
        services,
        &config,
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        tuning,
        &Handle::current(),
    )
    .unwrap()
}

/// The pairing payload as the browser decodes it from the link.
fn payload_of(server: &CompanionServer) -> Value {
    let link = server.pairing_link_via(vec![Ipv4Addr::LOCALHOST]).unwrap();
    let encoded = link
        .strip_prefix("https://lumisxh.github.io/Kaigai/#pair=")
        .unwrap();
    let mut payload: Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(encoded).unwrap()).unwrap();
    // The test server listens on an ephemeral port, which the link already carries.
    assert_eq!(payload["p"], server.rtc_local_addr().unwrap().port());
    payload["h"] = serde_json::json!(["127.0.0.1"]);
    payload
}

/// Steps 3 of the browser contract: the answer synthesized from the payload.
fn synthesized_answer(payload: &Value, mid: &str) -> String {
    let host = payload["h"][0].as_str().unwrap();
    let port = payload["p"].as_u64().unwrap();
    [
        "v=0".to_owned(),
        "o=- 0 0 IN IP4 0.0.0.0".to_owned(),
        "s=-".to_owned(),
        "t=0 0".to_owned(),
        format!("a=group:BUNDLE {mid}"),
        "a=ice-lite".to_owned(),
        format!("m=application {port} UDP/DTLS/SCTP webrtc-datachannel"),
        format!("c=IN IP4 {host}"),
        format!("a=mid:{mid}"),
        format!("a=ice-ufrag:{}", payload["u"].as_str().unwrap()),
        format!("a=ice-pwd:{}", payload["w"].as_str().unwrap()),
        format!("a=fingerprint:sha-256 {}", payload["f"].as_str().unwrap()),
        "a=setup:passive".to_owned(),
        "a=sctp-port:5000".to_owned(),
        "a=max-message-size:16384".to_owned(),
        format!("a=candidate:1 1 UDP 2130706431 {host} {port} typ host"),
        "a=end-of-candidates".to_owned(),
        String::new(),
    ]
    .join("\r\n")
}

struct Browser {
    connection: RTCPeerConnection,
    channel: Arc<RTCDataChannel>,
    messages: mpsc::UnboundedReceiver<String>,
}

impl Browser {
    /// `credentials` is the browser's ICE ufrag and pwd; it identifies the browser.
    async fn connect(payload: &Value, credentials: &str) -> Self {
        let mut engine = SettingEngine::default();
        engine.set_include_loopback_candidate(true);
        // The browser sets its ICE ufrag and pwd to one same string.
        engine.set_ice_credentials(credentials.into(), credentials.into());
        let connection = APIBuilder::new()
            .with_setting_engine(engine)
            .build()
            .new_peer_connection(RTCConfiguration::default())
            .await
            .unwrap();
        let channel = connection
            .create_data_channel("kaigai", None)
            .await
            .unwrap();
        let (tx, messages) = mpsc::unbounded_channel();
        channel.on_message(Box::new(move |message| {
            let _ = tx.send(String::from_utf8(message.data.to_vec()).unwrap());
            Box::pin(async {})
        }));
        let offer = connection.create_offer(None).await.unwrap();
        connection
            .set_local_description(offer.clone())
            .await
            .unwrap();
        let mid = offer
            .sdp
            .lines()
            .find_map(|line| line.strip_prefix("a=mid:"))
            .unwrap();
        let answer = RTCSessionDescription::answer(synthesized_answer(payload, mid)).unwrap();
        connection.set_remote_description(answer).await.unwrap();
        Self {
            connection,
            channel,
            messages,
        }
    }

    async fn next(&mut self) -> Value {
        let text = tokio::time::timeout(WAIT, self.messages.recv())
            .await
            .expect("timed out waiting for the desktop")
            .expect("data channel closed");
        serde_json::from_str(&text).unwrap()
    }

    async fn answer_challenge(&mut self, key: &str) {
        let challenge = self.next().await;
        assert_eq!(challenge["type"], "challenge");
        let nonce = challenge["nonce"].as_str().unwrap();
        assert_eq!(nonce.len(), 64);
        let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).unwrap();
        mac.update(nonce.as_bytes());
        let hex = hex(&mac.finalize().into_bytes());
        self.channel
            .send_text(format!(r#"{{"type":"auth","mac":"{hex}"}}"#))
            .await
            .unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn correct_hmac_receives_hello() {
    let dir = tempfile::tempdir().unwrap();
    let server = start_server(dir.path());
    let mut browser = Browser::connect(&payload_of(&server), BROWSER_A).await;
    browser.answer_challenge(TOKEN).await;
    let hello = browser.next().await;
    assert_eq!(hello["type"], "hello");
    assert_eq!(hello["protocol"], 1);
    assert_eq!(hello["history"], serde_json::json!([]));
    browser.connection.close().await.unwrap();
    server.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_transcript_far_over_one_message_arrives_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let captions: Vec<_> = (0..200_u64)
        .map(|i| (i * 1_000, i * 1_000 + 500, "あ".repeat(100)))
        .collect();
    let services = AppServices::with_captions(AppPaths::from_root(dir.path()), &captions);
    let server = start_server_with(services, dir.path(), RtcTuning::default());
    let mut browser = Browser::connect(&payload_of(&server), BROWSER_A).await;
    browser.answer_challenge(TOKEN).await;
    assert_eq!(browser.next().await["type"], "hello");
    let mut starts = Vec::new();
    while starts.len() < captions.len() {
        let history = browser.next().await;
        assert_eq!(history["type"], "history");
        starts.extend(
            history["cues"]
                .as_array()
                .unwrap()
                .iter()
                .map(|cue| cue["startMs"].as_u64().unwrap()),
        );
    }
    assert_eq!(starts, (0..200).map(|i| i * 1_000).collect::<Vec<u64>>());
    browser.connection.close().await.unwrap();
    server.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_hmac_is_told_unauthorized() {
    let dir = tempfile::tempdir().unwrap();
    let server = start_server(dir.path());
    let mut browser = Browser::connect(&payload_of(&server), BROWSER_A).await;
    browser.answer_challenge("not-the-token").await;
    assert_eq!(
        browser.next().await,
        serde_json::json!({"type": "unauthorized"})
    );
    browser.connection.close().await.unwrap();
    server.shutdown().await;
}

/// A binding request as a browser sends it: `<our ufrag>:<remote ufrag>`, signed with our password.
pub(super) fn binding_request(local_ufrag: &str, remote_ufrag: &str, pwd: &str) -> Vec<u8> {
    let mut message = Message::new();
    message
        .build(&[
            Box::new(BINDING_REQUEST),
            Box::new(TransactionId::new()),
            Box::new(TextAttribute::new(
                ATTR_USERNAME,
                format!("{local_ufrag}:{remote_ufrag}"),
            )),
            Box::new(MessageIntegrity::new_short_term_integrity(pwd.to_owned())),
        ])
        .unwrap();
    message.raw
}

/// A browser reduced to its ICE binding request: the desktop answers it only
/// while the peer holds a slot.
struct RawPeer {
    socket: UdpSocket,
    request: Vec<u8>,
}

impl RawPeer {
    async fn new(payload: &Value, remote_ufrag: &str) -> Self {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = payload["p"].as_u64().unwrap();
        socket
            .connect((Ipv4Addr::LOCALHOST, u16::try_from(port).unwrap()))
            .await
            .unwrap();
        let request = binding_request(
            payload["u"].as_str().unwrap(),
            remote_ufrag,
            payload["w"].as_str().unwrap(),
        );
        Self { socket, request }
    }

    async fn answered_within(&self, window: Duration) -> bool {
        self.socket.send(&self.request).await.unwrap();
        timeout(window, self.socket.recv(&mut [0_u8; 1500]))
            .await
            .is_ok()
    }

    async fn wait_until_answered(&self) {
        timeout(WAIT, async {
            while !self.answered_within(Duration::from_millis(200)).await {}
        })
        .await
        .expect("the desktop never answered");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fifth_peer_is_refused_while_four_hold_slots() {
    let dir = tempfile::tempdir().unwrap();
    let server = start_tuned_server(
        dir.path(),
        RtcTuning {
            handshake_timeout: Duration::from_secs(5),
            ..RtcTuning::default()
        },
    );
    let payload = payload_of(&server);
    let mut holders = Vec::new();
    for index in 0..4 {
        let peer = RawPeer::new(&payload, &format!("holder{index}")).await;
        peer.wait_until_answered().await;
        holders.push(peer);
    }
    let fifth = RawPeer::new(&payload, "fifth").await;
    // Silence for 2 s of repeated requests is refusal, not a slow peer setup:
    // the holders only lose their slots when the handshake timeout ends.
    for _ in 0..20 {
        assert!(!fifth.answered_within(Duration::from_millis(100)).await);
    }
    fifth.wait_until_answered().await;
    server.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unauthenticated_peer_loses_its_slot_after_the_handshake_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let server = start_tuned_server(
        dir.path(),
        RtcTuning {
            max_peers: 1,
            handshake_timeout: Duration::from_millis(300),
            ..RtcTuning::default()
        },
    );
    let payload = payload_of(&server);
    RawPeer::new(&payload, "stalled")
        .await
        .wait_until_answered()
        .await;
    RawPeer::new(&payload, "next")
        .await
        .wait_until_answered()
        .await;
    server.shutdown().await;
}

/// Relays UDP between a browser and the desktop until `cut` is set, like a
/// phone that drops off the Wi-Fi without closing anything. Returns the port
/// the browser must connect to.
async fn lossy_relay(desktop: SocketAddr, cut: Arc<AtomicBool>) -> u16 {
    let front = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let back = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    back.connect(desktop).await.unwrap();
    let port = front.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut from_browser, mut from_desktop) = (vec![0_u8; 2048], vec![0_u8; 2048]);
        let mut browser = None;
        loop {
            tokio::select! {
                Ok((len, from)) = front.recv_from(&mut from_browser) => {
                    browser = Some(from);
                    if !cut.load(Ordering::SeqCst) {
                        let _ = back.send(&from_browser[..len]).await;
                    }
                }
                Ok(len) = back.recv(&mut from_desktop) => {
                    if let (false, Some(browser)) = (cut.load(Ordering::SeqCst), browser) {
                        let _ = front.send_to(&from_desktop[..len], browser).await;
                    }
                }
            }
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_goes_silent_after_authenticating_loses_its_slot() {
    let dir = tempfile::tempdir().unwrap();
    let server = start_tuned_server(
        dir.path(),
        RtcTuning {
            max_peers: 1,
            ice_disconnected: Duration::from_millis(100),
            ice_failed: Duration::from_millis(200),
            ..RtcTuning::default()
        },
    );
    let cut = Arc::new(AtomicBool::new(false));
    let mut relayed = payload_of(&server);
    relayed["p"] = lossy_relay(server.rtc_local_addr().unwrap(), Arc::clone(&cut))
        .await
        .into();
    let mut stale = Browser::connect(&relayed, BROWSER_A).await;
    stale.answer_challenge(TOKEN).await;
    assert_eq!(stale.next().await["type"], "hello");

    // Short ICE timeouts keep the test fast; the ICE loop ticks at the
    // smallest of them.
    cut.store(true, Ordering::SeqCst);

    let mut next = Browser::connect(&payload_of(&server), BROWSER_B).await;
    next.answer_challenge(TOKEN).await;
    assert_eq!(next.next().await["type"], "hello");
    server.shutdown().await;
}
