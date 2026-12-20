//! LAN companion server: streams Kaigai's live subtitles to the companion PWA
//! over WebSocket and serves the built PWA over plain HTTP.
//!
//! [`protocol`] holds the wire types and the pure event mapping, independent of
//! the transport. [`server`] is the axum transport; a WebRTC transport can reuse
//! the protocol unchanged.

mod assets;
pub mod config;
pub mod protocol;
pub mod server;

pub use config::CompanionConfig;
pub use server::CompanionServer;
