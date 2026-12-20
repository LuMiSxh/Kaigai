//! The per-client session, independent of the transport that carries it.

use kaigai_core::{events::AppEvent, runtime::AppServices};
use tokio::sync::{
    broadcast::error::RecvError,
    mpsc::{self, UnboundedSender},
    watch,
};

use crate::protocol::{
    Appearance, ClientMessage, ServerMessage, hello, history_messages, map_event,
};

/// The peer is gone or the transport failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ChannelClosed;

/// A bidirectional stream of text messages to one client.
pub(crate) trait Channel {
    /// Next text message; `None` once the client is gone. Must be cancel safe.
    async fn recv(&mut self) -> Option<String>;

    async fn send(&mut self, text: String) -> Result<(), ChannelClosed>;
}

pub(crate) async fn wait_for_stop(shutdown: &mut watch::Receiver<bool>) {
    let _ = shutdown.wait_for(|stop| *stop).await;
}

/// Compares secrets without exiting at the first differing byte.
pub(crate) fn tokens_match(expected: &str, given: &str) -> bool {
    let (expected, given) = (expected.as_bytes(), given.as_bytes());
    expected.len() == given.len()
        && expected
            .iter()
            .zip(given)
            .fold(0_u8, |diff, (a, b)| diff | (a ^ b))
            == 0
}

async fn send_message(
    channel: &mut impl Channel,
    message: &ServerMessage,
) -> Result<(), ChannelClosed> {
    let text = serde_json::to_string(message).map_err(|error| {
        tracing::error!(%error, "cannot encode companion message");
        ChannelClosed
    })?;
    channel.send(text).await
}

/// Messages that bring a client up to date: `hello`, then the transcript in
/// chunks, plus the appearance `hello` announces.
fn introduction(services: &AppServices) -> (Vec<ServerMessage>, Appearance) {
    let snapshot = services.snapshot();
    let mut messages = vec![hello(&snapshot)];
    messages.extend(history_messages(&services.transcript_entries()));
    (messages, Appearance::from(&snapshot.settings))
}

async fn send_all(
    channel: &mut impl Channel,
    messages: &[ServerMessage],
) -> Result<(), ChannelClosed> {
    for message in messages {
        send_message(channel, message).await?;
    }
    Ok(())
}

/// Serves one authenticated client until it leaves or `shutdown` fires.
pub(crate) async fn serve_client(
    channel: &mut impl Channel,
    services: AppServices,
    mut shutdown: watch::Receiver<bool>,
) {
    // Subscribe before the snapshot so no event falls between the two.
    let mut events = services.subscribe();
    let (first, mut appearance) = introduction(&services);
    if send_all(channel, &first).await.is_err() {
        return;
    }
    let (replies, mut replies_rx) = mpsc::unbounded_channel();
    loop {
        let outgoing = tokio::select! {
            () = wait_for_stop(&mut shutdown) => return,
            event = events.recv() => match event {
                Ok(event) => map_for_client(&services, &event, &mut appearance).into_iter().collect(),
                Err(RecvError::Lagged(skipped)) => {
                    tracing::warn!(skipped, "companion client lagged; resending hello");
                    let (messages, current) = introduction(&services);
                    appearance = current;
                    messages
                }
                Err(RecvError::Closed) => return,
            },
            reply = replies_rx.recv() => reply.into_iter().collect(),
            incoming = channel.recv() => match incoming {
                Some(text) => {
                    spawn_client_command(&services, &text, &replies);
                    Vec::new()
                }
                None => return,
            },
        };
        if send_all(channel, &outgoing).await.is_err() {
            return;
        }
    }
}

fn map_for_client(
    services: &AppServices,
    event: &AppEvent,
    appearance: &mut Appearance,
) -> Option<ServerMessage> {
    let snapshot = services.snapshot();
    let message = map_event(
        event,
        snapshot.stream_url.as_deref(),
        snapshot.start_ms,
        appearance,
    )?;
    if let ServerMessage::Appearance { appearance: next } = &message {
        appearance.clone_from(next);
    }
    Some(message)
}

/// Runs a client command off the session loop, so a slow command never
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
            ClientMessage::Seek { url, from_ms } => services.restart_session_at(&url, from_ms),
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
    use super::*;

    #[test]
    fn token_comparison() {
        assert!(tokens_match("abc", "abc"));
        assert!(!tokens_match("abc", "abd"));
        assert!(!tokens_match("abc", "abcd"));
        assert!(!tokens_match("abc", ""));
    }
}
