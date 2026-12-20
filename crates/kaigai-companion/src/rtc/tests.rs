//! End to end over loopback: a webrtc-rs client plays the browser.

use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use kaigai_core::{paths::AppPaths, runtime::AppServices};
use serde_json::Value;
use sha2::Sha256;
use tokio::{runtime::Handle, sync::mpsc};
use webrtc::{
    api::{APIBuilder, setting_engine::SettingEngine},
    data_channel::RTCDataChannel,
    peer_connection::{
        RTCPeerConnection, configuration::RTCConfiguration,
        sdp::session_description::RTCSessionDescription,
    },
};

use crate::{CompanionConfig, CompanionServer, random::hex};

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const WAIT: Duration = Duration::from_secs(20);

fn start_server(root: &std::path::Path) -> CompanionServer {
    let config = CompanionConfig {
        token: TOKEN.into(),
        ..CompanionConfig::load(root).unwrap()
    };
    CompanionServer::start_on(
        AppServices::new(AppPaths::from_root(root)),
        &config,
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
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
    async fn connect(payload: &Value) -> Self {
        let mut engine = SettingEngine::default();
        engine.set_include_loopback_candidate(true);
        // The browser sets its ICE ufrag and pwd to one same string.
        engine.set_ice_credentials(
            "browserCredentials0123456789".into(),
            "browserCredentials0123456789".into(),
        );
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
    let mut browser = Browser::connect(&payload_of(&server)).await;
    browser.answer_challenge(TOKEN).await;
    let hello = browser.next().await;
    assert_eq!(hello["type"], "hello");
    assert_eq!(hello["protocol"], 1);
    assert_eq!(hello["history"], serde_json::json!([]));
    browser.connection.close().await.unwrap();
    server.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_hmac_is_told_unauthorized() {
    let dir = tempfile::tempdir().unwrap();
    let server = start_server(dir.path());
    let mut browser = Browser::connect(&payload_of(&server)).await;
    browser.answer_challenge("not-the-token").await;
    assert_eq!(
        browser.next().await,
        serde_json::json!({"type": "unauthorized"})
    );
    browser.connection.close().await.unwrap();
    server.shutdown().await;
}
