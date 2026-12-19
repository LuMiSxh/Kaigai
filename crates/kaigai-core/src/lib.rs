//! Core runtime, media capture, VAD, Whisper inference, and model management for Kaigai.

#[cfg(feature = "benchmark")]
pub mod benchmark;
pub mod cookies;
pub mod download;
pub mod events;
pub mod models;
pub mod paths;
pub mod pipeline;
pub mod runtime;
pub mod settings;
pub mod tools;
pub mod tracing_setup;
pub mod transcript;
pub mod updates;

pub use runtime::AppServices;
