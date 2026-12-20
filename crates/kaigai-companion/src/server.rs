//! axum transport: `/ws` WebSocket plus the embedded PWA over HTTP, and the
//! lifecycle of both this and the WebRTC transport.

use std::net::{Ipv4Addr, SocketAddr};

use axum::{
    Router,
    extract::{
        Query, State,
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
    },
    response::Response,
    routing::get,
};
use kaigai_core::runtime::AppServices;
use serde::Deserialize;
use tokio::{runtime::Handle, sync::watch, task::JoinHandle};

use crate::{
    assets,
    config::CompanionConfig,
    pairing::{lan_ipv4, lan_ipv4s, mdns_hostname},
    rtc::{RtcTransport, RtcTuning},
    session::{Channel, ChannelClosed, serve_client, tokens_match},
};

/// WebSocket close code for a missing or wrong pairing token.
pub const CLOSE_UNAUTHORIZED: u16 = 4401;

#[derive(Clone)]
struct AppState {
    services: AppServices,
    token: String,
    shutdown: watch::Receiver<bool>,
}

/// Running companion server (WebSocket and WebRTC); stops on [`Self::stop`],
/// [`Self::shutdown`] or drop.
pub struct CompanionServer {
    addr: SocketAddr,
    token: String,
    rtc: Option<RtcTransport>,
    shutdown: watch::Sender<bool>,
    task: Option<JoinHandle<()>>,
}

impl CompanionServer {
    /// Binds TCP `0.0.0.0:<config.port>` and UDP `0.0.0.0:<config.rtc_port>` and
    /// serves on `runtime`.
    ///
    /// # Errors
    /// Returns an error if a port cannot be bound.
    pub fn start(
        services: AppServices,
        config: &CompanionConfig,
        runtime: &Handle,
    ) -> Result<Self, String> {
        Self::start_on(
            services,
            config,
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, config.port)),
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, config.rtc_port)),
            runtime,
        )
    }

    /// Like [`Self::start`] with explicit bind addresses (port 0 picks a free port).
    ///
    /// # Errors
    /// Returns an error if an address cannot be bound.
    pub fn start_on(
        services: AppServices,
        config: &CompanionConfig,
        ws_bind: SocketAddr,
        rtc_bind: SocketAddr,
        runtime: &Handle,
    ) -> Result<Self, String> {
        Self::start_tuned(
            services,
            config,
            ws_bind,
            rtc_bind,
            RtcTuning::default(),
            runtime,
        )
    }

    pub(crate) fn start_tuned(
        services: AppServices,
        config: &CompanionConfig,
        ws_bind: SocketAddr,
        rtc_bind: SocketAddr,
        tuning: RtcTuning,
        runtime: &Handle,
    ) -> Result<Self, String> {
        let listener = std::net::TcpListener::bind(ws_bind).map_err(|error| {
            if error.kind() == std::io::ErrorKind::AddrInUse {
                format!("companion port {} is already in use", ws_bind.port())
            } else {
                format!("cannot bind companion server to {ws_bind}: {error}")
            }
        })?;
        listener
            .set_nonblocking(true)
            .map_err(|error| format!("cannot configure companion socket: {error}"))?;
        let addr = listener
            .local_addr()
            .map_err(|error| format!("cannot read companion address: {error}"))?;

        let _guard = runtime.enter();
        let (shutdown, shutdown_rx) = watch::channel(false);
        let rtc = RtcTransport::start(
            services.clone(),
            config,
            rtc_bind,
            tuning,
            mdns_hostname(),
            shutdown_rx.clone(),
        )?;
        let state = AppState {
            services,
            token: config.token.clone(),
            shutdown: shutdown_rx.clone(),
        };
        let app = Router::new()
            .route("/ws", get(ws_handler))
            .fallback(assets::serve)
            .with_state(state);

        let listener = tokio::net::TcpListener::from_std(listener)
            .map_err(|error| format!("cannot register companion socket: {error}"))?;
        let task = runtime.spawn(async move {
            let mut shutdown_rx = shutdown_rx;
            let served = axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = shutdown_rx.wait_for(|stop| *stop).await;
                })
                .await;
            if let Err(error) = served {
                tracing::error!(%error, "companion server stopped");
            }
        });
        tracing::info!(%addr, "companion server listening");
        Ok(Self {
            addr,
            token: config.token.clone(),
            rtc: Some(rtc),
            shutdown,
            task: Some(task),
        })
    }

    #[must_use]
    pub const fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Address of the WebRTC UDP socket.
    #[must_use]
    pub fn rtc_local_addr(&self) -> Option<SocketAddr> {
        self.rtc.as_ref().map(RtcTransport::local_addr)
    }

    /// The HTTPS link the QR code encodes (see [`crate::rtc`]); `None` when no
    /// LAN address is found, since loopback would be unreachable from the phone.
    #[must_use]
    pub fn pairing_link(&self) -> Option<String> {
        self.pairing_link_via(lan_ipv4s())
    }

    pub(crate) fn pairing_link_via(&self, hosts: Vec<Ipv4Addr>) -> Option<String> {
        if hosts.is_empty() {
            return None;
        }
        Some(self.rtc.as_ref()?.pairing(hosts).link())
    }

    /// Plain-HTTP URLs served by this machine for the same-Wi-Fi fallback;
    /// empty when no LAN address is found.
    #[must_use]
    pub fn lan_urls(&self) -> Vec<String> {
        self.lan_urls_via(lan_ipv4())
    }

    fn lan_urls_via(&self, lan: Option<Ipv4Addr>) -> Vec<String> {
        lan.map(|ip| format!("http://{ip}:{}/#token={}", self.addr.port(), self.token))
            .into_iter()
            .collect()
    }

    /// Signals shutdown to both transports and every open client.
    pub fn stop(&self) {
        self.shutdown.send_replace(true);
    }

    /// Stops the server and waits until both ports are released, so they can
    /// be bound again as soon as this returns.
    pub async fn shutdown(mut self) {
        self.stop();
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
        if let Some(rtc) = self.rtc.take() {
            rtc.closed().await;
        }
    }
}

impl Drop for CompanionServer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Deserialize)]
struct WsQuery {
    #[serde(default)]
    token: String,
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    Query(query): Query<WsQuery>,
    State(state): State<AppState>,
) -> Response {
    ws.on_upgrade(move |mut socket| async move {
        if tokens_match(&state.token, &query.token) {
            serve_client(&mut WsChannel(socket), state.services, state.shutdown).await;
        } else {
            let frame = CloseFrame {
                code: CLOSE_UNAUTHORIZED,
                reason: "unauthorized".into(),
            };
            let _ = socket.send(Message::Close(Some(frame))).await;
        }
    })
}

struct WsChannel(WebSocket);

impl Channel for WsChannel {
    async fn recv(&mut self) -> Option<String> {
        loop {
            match self.0.recv().await {
                Some(Ok(Message::Text(text))) => return Some(text.as_str().to_owned()),
                Some(Ok(Message::Close(_)) | Err(_)) | None => return None,
                Some(Ok(_)) => {}
            }
        }
    }

    async fn send(&mut self, text: String) -> Result<(), ChannelClosed> {
        self.0
            .send(Message::text(text))
            .await
            .map_err(|_| ChannelClosed)
    }
}

#[cfg(test)]
mod tests {
    use crate::protocol::{Appearance, ServerMessage};
    use futures_util::{SinkExt, StreamExt};
    use kaigai_core::{paths::AppPaths, settings::AppSettings};
    use tokio_tungstenite::tungstenite::Message as ClientFrame;

    use super::*;

    fn services(root: &std::path::Path) -> AppServices {
        AppServices::new(AppPaths::from_root(root))
    }

    fn server(root: &std::path::Path) -> CompanionServer {
        server_with(services(root))
    }

    fn config(root: &std::path::Path) -> CompanionConfig {
        CompanionConfig {
            token: "secret".into(),
            ..CompanionConfig::load(root).unwrap()
        }
    }

    fn loopback(port: u16) -> SocketAddr {
        SocketAddr::from((Ipv4Addr::LOCALHOST, port))
    }

    fn server_with(services: AppServices) -> CompanionServer {
        let dir = tempfile::tempdir().unwrap();
        CompanionServer::start_on(
            services,
            &config(dir.path()),
            loopback(0),
            loopback(0),
            &Handle::current(),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn port_is_free_as_soon_as_shutdown_returns() {
        let dir = tempfile::tempdir().unwrap();
        let first = server(dir.path());
        let bind = first.local_addr();
        let rtc_bind = first.rtc_local_addr().unwrap();
        first.shutdown().await;
        let second = CompanionServer::start_on(
            services(dir.path()),
            &config(dir.path()),
            bind,
            rtc_bind,
            &Handle::current(),
        )
        .unwrap();
        assert_eq!(second.local_addr(), bind);
        assert_eq!(second.rtc_local_addr(), Some(rtc_bind));
    }

    type Client = tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >;

    async fn connect(server: &CompanionServer) -> Client {
        let url = format!("ws://{}/ws?token=secret", server.local_addr());
        tokio_tungstenite::connect_async(url).await.unwrap().0
    }

    async fn next_message(client: &mut Client) -> ServerMessage {
        let ClientFrame::Text(text) = client.next().await.unwrap().unwrap() else {
            panic!("expected text frame");
        };
        serde_json::from_str(text.as_str()).unwrap()
    }

    #[tokio::test]
    async fn pairing_needs_a_lan_address() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let port = server.local_addr().port();
        assert_eq!(server.lan_urls_via(None), Vec::<String>::new());
        assert_eq!(
            server.lan_urls_via(Some(Ipv4Addr::new(192, 168, 1, 5))),
            vec![format!("http://192.168.1.5:{port}/#token=secret")]
        );
        assert_eq!(server.pairing_link_via(Vec::new()), None);
        assert!(
            server
                .pairing_link_via(vec![Ipv4Addr::new(192, 168, 1, 5)])
                .unwrap()
                .starts_with("https://lumisxh.github.io/Kaigai/#pair=")
        );
    }

    #[tokio::test]
    async fn settings_change_is_forwarded_after_hello() {
        let dir = tempfile::tempdir().unwrap();
        let services = services(dir.path());
        let server = server_with(services.clone());
        let mut client = connect(&server).await;
        assert!(matches!(
            next_message(&mut client).await,
            ServerMessage::Hello { .. }
        ));
        let next = AppSettings {
            font_size_px: 48,
            ..services.settings()
        };
        services.update_settings(next.clone()).unwrap();
        assert_eq!(
            next_message(&mut client).await,
            ServerMessage::Appearance {
                appearance: Appearance::from(&next)
            }
        );
    }

    #[tokio::test]
    async fn failed_start_command_replies_with_error() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let mut client = connect(&server).await;
        next_message(&mut client).await;
        client
            .send(ClientFrame::text(r#"{"type":"start","url":"  "}"#))
            .await
            .unwrap();
        assert_eq!(
            next_message(&mut client).await,
            ServerMessage::Error {
                message: "stream URL cannot be empty".into()
            }
        );
    }

    #[tokio::test]
    async fn shutdown_completes_while_a_client_is_connected() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let mut client = connect(&server).await;
        next_message(&mut client).await;
        tokio::time::timeout(std::time::Duration::from_secs(10), server.shutdown())
            .await
            .expect("shutdown must not wait for the connected client");
    }

    #[tokio::test]
    async fn wrong_token_is_closed_with_4401() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let url = format!("ws://{}/ws?token=nope", server.local_addr());
        let (mut client, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        let ClientFrame::Close(Some(frame)) = client.next().await.unwrap().unwrap() else {
            panic!("expected close frame");
        };
        assert_eq!(u16::from(frame.code), 4401);
    }

    #[tokio::test]
    async fn right_token_receives_hello_first() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let url = format!("ws://{}/ws?token=secret", server.local_addr());
        let (mut client, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        let ClientFrame::Text(text) = client.next().await.unwrap().unwrap() else {
            panic!("expected text frame");
        };
        let ServerMessage::Hello {
            protocol,
            status,
            stream_url,
            history,
            ..
        } = serde_json::from_str(text.as_str()).unwrap()
        else {
            panic!("expected hello");
        };
        assert_eq!(protocol, 1);
        assert_eq!(status, kaigai_core::events::SessionStatus::Idle);
        assert_eq!(stream_url, None);
        assert_eq!(history, Vec::new());
    }

    #[tokio::test]
    async fn taken_port_reports_clear_error() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let error = CompanionServer::start_on(
            services(dir.path()),
            &config(dir.path()),
            server.local_addr(),
            loopback(0),
            &Handle::current(),
        )
        .err()
        .unwrap();
        assert_eq!(
            error,
            format!(
                "companion port {} is already in use",
                server.local_addr().port()
            )
        );
    }
}
