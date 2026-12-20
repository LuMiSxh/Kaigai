//! axum transport: `/ws` WebSocket plus the embedded PWA over HTTP.

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};

use axum::{
    Router,
    extract::{
        Query, State,
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
    },
    response::Response,
    routing::get,
};
use kaigai_core::{events::AppEvent, runtime::AppServices};
use serde::Deserialize;
use tokio::{
    runtime::Handle,
    sync::{
        broadcast::error::RecvError,
        mpsc::{self, UnboundedSender},
        watch,
    },
    task::JoinHandle,
};

use crate::{
    assets,
    config::CompanionConfig,
    protocol::{Appearance, ClientMessage, ServerMessage, hello, map_event},
};

/// WebSocket close code for a missing or wrong pairing token.
pub const CLOSE_UNAUTHORIZED: u16 = 4401;

#[derive(Clone)]
struct AppState {
    services: AppServices,
    token: String,
    shutdown: watch::Receiver<bool>,
}

/// Running companion server; stops on [`Self::stop`], [`Self::shutdown`] or drop.
pub struct CompanionServer {
    addr: SocketAddr,
    token: String,
    shutdown: watch::Sender<bool>,
    task: Option<JoinHandle<()>>,
}

impl CompanionServer {
    /// Binds `0.0.0.0:<config.port>` and serves on `runtime`.
    ///
    /// # Errors
    /// Returns an error if the port cannot be bound.
    pub fn start(
        services: AppServices,
        config: &CompanionConfig,
        runtime: &Handle,
    ) -> Result<Self, String> {
        Self::start_on(
            services,
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, config.port)),
            config.token.clone(),
            runtime,
        )
    }

    /// Like [`Self::start`] with an explicit bind address (port 0 picks a free port).
    ///
    /// # Errors
    /// Returns an error if the address cannot be bound.
    pub fn start_on(
        services: AppServices,
        bind: SocketAddr,
        token: String,
        runtime: &Handle,
    ) -> Result<Self, String> {
        let listener = std::net::TcpListener::bind(bind).map_err(|error| {
            if error.kind() == std::io::ErrorKind::AddrInUse {
                format!("companion port {} is already in use", bind.port())
            } else {
                format!("cannot bind companion server to {bind}: {error}")
            }
        })?;
        listener
            .set_nonblocking(true)
            .map_err(|error| format!("cannot configure companion socket: {error}"))?;
        let addr = listener
            .local_addr()
            .map_err(|error| format!("cannot read companion address: {error}"))?;

        let (shutdown, shutdown_rx) = watch::channel(false);
        let state = AppState {
            services,
            token: token.clone(),
            shutdown: shutdown_rx.clone(),
        };
        let app = Router::new()
            .route("/ws", get(ws_handler))
            .fallback(assets::serve)
            .with_state(state);

        let _guard = runtime.enter();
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
            token,
            shutdown,
            task: Some(task),
        })
    }

    #[must_use]
    pub const fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// URLs to open on a phone; empty when no LAN address is found, since
    /// loopback would be unreachable from the phone.
    #[must_use]
    pub fn pairing_urls(&self) -> Vec<String> {
        self.pairing_urls_via(lan_ipv4())
    }

    fn pairing_urls_via(&self, lan: Option<Ipv4Addr>) -> Vec<String> {
        lan.map(|ip| format!("http://{ip}:{}/#token={}", self.addr.port(), self.token))
            .into_iter()
            .collect()
    }

    /// Signals shutdown to the listener and every open socket.
    pub fn stop(&self) {
        self.shutdown.send_replace(true);
    }

    /// Stops the server and waits until the listener is released, so the port
    /// can be bound again as soon as this returns.
    pub async fn shutdown(mut self) {
        self.stop();
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }
}

impl Drop for CompanionServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Address of the interface that routes to the LAN; connecting a UDP socket
/// selects a route without sending any packet.
fn lan_ipv4() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

async fn wait_for_stop(shutdown: &mut watch::Receiver<bool>) {
    let _ = shutdown.wait_for(|stop| *stop).await;
}

fn tokens_match(expected: &str, given: &str) -> bool {
    let (expected, given) = (expected.as_bytes(), given.as_bytes());
    expected.len() == given.len()
        && expected
            .iter()
            .zip(given)
            .fold(0_u8, |diff, (a, b)| diff | (a ^ b))
            == 0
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
            serve_client(&mut socket, state).await;
        } else {
            let frame = CloseFrame {
                code: CLOSE_UNAUTHORIZED,
                reason: "unauthorized".into(),
            };
            let _ = socket.send(Message::Close(Some(frame))).await;
        }
    })
}

/// Sends one message; `Err` means the client is gone.
async fn send(socket: &mut WebSocket, message: &ServerMessage) -> Result<(), ()> {
    let text = serde_json::to_string(message).map_err(|error| {
        tracing::error!(%error, "cannot encode companion message");
    })?;
    socket.send(Message::text(text)).await.map_err(|_| ())
}

/// Builds a fresh hello and returns it with the appearance it announces.
fn fresh_hello(services: &AppServices) -> (ServerMessage, Appearance) {
    let snapshot = services.snapshot();
    let message = hello(&snapshot, &services.transcript_entries());
    (message, Appearance::from(&snapshot.settings))
}

async fn serve_client(socket: &mut WebSocket, state: AppState) {
    let AppState {
        services,
        mut shutdown,
        ..
    } = state;
    // Subscribe before the snapshot so no event falls between the two.
    let mut events = services.subscribe();
    let (first, mut appearance) = fresh_hello(&services);
    if send(socket, &first).await.is_err() {
        return;
    }
    let (replies, mut replies_rx) = mpsc::unbounded_channel();
    loop {
        let outgoing = tokio::select! {
            () = wait_for_stop(&mut shutdown) => return,
            event = events.recv() => match event {
                Ok(event) => map_for_client(&services, &event, &mut appearance),
                Err(RecvError::Lagged(skipped)) => {
                    tracing::warn!(skipped, "companion client lagged; resending hello");
                    let (message, current) = fresh_hello(&services);
                    appearance = current;
                    Some(message)
                }
                Err(RecvError::Closed) => return,
            },
            reply = replies_rx.recv() => reply,
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(text))) => {
                    spawn_client_command(&services, text.as_str(), &replies);
                    None
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => None,
            },
        };
        if let Some(message) = outgoing
            && send(socket, &message).await.is_err()
        {
            return;
        }
    }
}

fn map_for_client(
    services: &AppServices,
    event: &AppEvent,
    appearance: &mut Appearance,
) -> Option<ServerMessage> {
    let stream_url = services.snapshot().stream_url;
    let message = map_event(event, stream_url.as_deref(), appearance)?;
    if let ServerMessage::Appearance { appearance: next } = &message {
        appearance.clone_from(next);
    }
    Some(message)
}

/// Runs a client command off the connection loop, so a slow command never
/// delays event forwarding or shutdown; a failure comes back on `replies`
/// as an `error` message for the sender.
fn spawn_client_command(
    services: &AppServices,
    text: &str,
    replies: &UnboundedSender<ServerMessage>,
) {
    let command = match serde_json::from_str::<ClientMessage>(text) {
        Ok(command) => command,
        Err(error) => {
            tracing::warn!(%error, "ignoring malformed companion message");
            return;
        }
    };
    let services = services.clone();
    let replies = replies.clone();
    tokio::spawn(async move {
        let result = tokio::task::spawn_blocking(move || match command {
            ClientMessage::Start { url } => services.start_session(&url),
            ClientMessage::StartSystemAudio => services.start_system_audio_session(),
            ClientMessage::Stop => {
                services.stop_session();
                Ok(())
            }
        })
        .await
        .unwrap_or_else(|error| Err(format!("command failed: {error}")));
        if let Err(message) = result {
            let _ = replies.send(ServerMessage::Error { message });
        }
    });
}

#[cfg(test)]
mod tests {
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

    fn server_with(services: AppServices) -> CompanionServer {
        CompanionServer::start_on(
            services,
            SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            "secret".into(),
            &Handle::current(),
        )
        .unwrap()
    }

    #[test]
    fn token_comparison() {
        assert!(tokens_match("abc", "abc"));
        assert!(!tokens_match("abc", "abd"));
        assert!(!tokens_match("abc", "abcd"));
        assert!(!tokens_match("abc", ""));
    }

    #[tokio::test]
    async fn port_is_free_as_soon_as_shutdown_returns() {
        let dir = tempfile::tempdir().unwrap();
        let first = server(dir.path());
        let bind = first.local_addr();
        first.shutdown().await;
        let second = CompanionServer::start_on(
            services(dir.path()),
            bind,
            "secret".into(),
            &Handle::current(),
        )
        .unwrap();
        assert_eq!(second.local_addr(), bind);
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
    async fn pairing_url_needs_a_lan_address() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let port = server.local_addr().port();
        assert_eq!(server.pairing_urls_via(None), Vec::<String>::new());
        assert_eq!(
            server.pairing_urls_via(Some(Ipv4Addr::new(192, 168, 1, 5))),
            vec![format!("http://192.168.1.5:{port}/#token=secret")]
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
            server.local_addr(),
            "secret".into(),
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
