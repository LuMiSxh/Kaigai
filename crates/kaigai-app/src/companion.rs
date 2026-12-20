//! Owns the LAN companion server, its persisted config and the last start error.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use kaigai_companion::{CompanionConfig, CompanionServer};
use kaigai_core::AppServices;
use tokio::runtime::Handle;

pub(crate) struct Companion {
    config: CompanionConfig,
    config_dir: PathBuf,
    services: AppServices,
    backend: Handle,
    server: Option<CompanionServer>,
    error: Option<String>,
    restarting: bool,
    /// Set by [`Self::stop`]; shared with in-flight restarts so they never bind afterwards.
    stopped: Arc<AtomicBool>,
}

/// A server change to run on the backend runtime; hand its outcome to
/// [`Companion::finish`].
pub(crate) struct Restart {
    old: Option<CompanionServer>,
    next: Option<(AppServices, CompanionConfig, Handle)>,
    stopped: Arc<AtomicBool>,
}

impl Restart {
    /// Waits for the old server to release its port, then starts the new one
    /// unless the app has been stopped meanwhile.
    pub(crate) async fn run(self) -> Result<Option<CompanionServer>, String> {
        if let Some(old) = self.old {
            old.shutdown().await;
        }
        if self.stopped.load(Ordering::Acquire) {
            return Ok(None);
        }
        self.next
            .map(|(services, config, backend)| CompanionServer::start(services, &config, &backend))
            .transpose()
    }
}

impl Companion {
    /// Loads the config and starts the server when it is enabled. Failures are
    /// logged and kept in [`Self::error`]; they never stop the app.
    pub(crate) fn launch(config_dir: PathBuf, services: AppServices, backend: Handle) -> Self {
        let (config, load_error) = match CompanionConfig::load(&config_dir) {
            Ok(config) => (config, None),
            Err(error) => {
                let mut config = CompanionConfig::default();
                let regenerated = config.regenerate_token();
                (config, Some(error).or(regenerated.err()))
            }
        };
        let started = if config.enabled {
            CompanionServer::start(services.clone(), &config, &backend).map(Some)
        } else {
            Ok(None)
        };
        let (server, start_error) = match started {
            Ok(server) => (server, None),
            Err(error) => (None, Some(error)),
        };
        let error = load_error.or(start_error);
        log_error(error.as_deref());
        Self {
            config,
            config_dir,
            services,
            backend,
            server,
            error,
            restarting: false,
            stopped: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(crate) const fn enabled(&self) -> bool {
        self.config.enabled
    }

    pub(crate) const fn restarting(&self) -> bool {
        self.restarting
    }

    pub(crate) const fn running(&self) -> bool {
        self.server.is_some()
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The HTTPS link the pairing QR code encodes; `None` when the server is
    /// stopped or no LAN address was found.
    pub(crate) fn pairing_link(&self) -> Option<String> {
        self.server.as_ref()?.pairing_link()
    }

    /// Plain-HTTP address of the same-Wi-Fi fallback.
    pub(crate) fn lan_url(&self) -> Option<String> {
        self.server.as_ref()?.lan_urls().into_iter().next()
    }

    /// Persists the choice; returns the server change to run, or `None` when
    /// another change is in flight or the config could not be saved.
    pub(crate) fn set_enabled(&mut self, enabled: bool) -> Option<Restart> {
        self.commit(CompanionConfig {
            enabled,
            ..self.config.clone()
        })
    }

    /// Invalidates every paired phone by issuing a new token. The old token
    /// stays in force if the new one cannot be saved.
    pub(crate) fn regenerate_token(&mut self) -> Option<Restart> {
        let mut next = self.config.clone();
        if let Err(error) = next.regenerate_token() {
            self.fail(error);
            return None;
        }
        self.commit(next)
    }

    /// Applies the outcome of a [`Restart`]; `None` means the backend dropped it.
    pub(crate) fn finish(&mut self, outcome: Option<Result<Option<CompanionServer>, String>>) {
        self.restarting = false;
        match outcome {
            Some(Ok(server)) => self.server = server.filter(|_| !self.is_stopped()),
            Some(Err(error)) => self.fail(error),
            None => self.fail("companion restart was interrupted".into()),
        }
    }

    /// Stops the server and cancels any restart still in flight.
    pub(crate) fn stop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.server = None;
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    fn commit(&mut self, next: CompanionConfig) -> Option<Restart> {
        if self.restarting || self.is_stopped() {
            return None;
        }
        if let Err(error) = next.save(&self.config_dir) {
            self.fail(error);
            return None;
        }
        self.config = next;
        self.error = None;
        self.restarting = true;
        Some(Restart {
            old: self.server.take(),
            next: self.config.enabled.then(|| {
                (
                    self.services.clone(),
                    self.config.clone(),
                    self.backend.clone(),
                )
            }),
            stopped: Arc::clone(&self.stopped),
        })
    }

    fn fail(&mut self, error: String) {
        log_error(Some(&error));
        self.error.get_or_insert(error);
    }
}

fn log_error(error: Option<&str>) {
    if let Some(error) = error {
        tracing::warn!(%error, "companion update failed");
    }
}
