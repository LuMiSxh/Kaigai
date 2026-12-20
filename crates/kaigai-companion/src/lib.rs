//! LAN companion server: streams Kaigai's live subtitles to the companion PWA
//! over a relay-less WebRTC `DataChannel` (or WebSocket) and serves the built PWA
//! over plain HTTP.
//!
//! [`protocol`] holds the wire types and the pure event mapping, independent of
//! the transport; `session` runs one client over any transport. [`server`] owns
//! the axum WebSocket transport and starts the WebRTC one (see `rtc` for the
//! pairing contract).

mod assets;
pub mod config;
mod pairing;
pub mod protocol;
mod random;
mod rtc;
pub mod server;
mod session;

pub use config::CompanionConfig;
pub use server::CompanionServer;
