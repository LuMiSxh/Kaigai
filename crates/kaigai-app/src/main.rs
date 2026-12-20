//! Kaigai native GPUI desktop application entry point.

mod app;
mod companion;
mod hotkeys;
mod platform;
mod theme;
mod tray;
mod views;

use std::sync::Arc;

use kaigai_core::{
    AppServices,
    paths::{APP_IDENTIFIER, AppPaths},
    settings::UiPreferences,
    tracing_setup,
};

fn main() {
    let paths = AppPaths::discover();
    let logs = paths.log_dir();
    let _log_guard = tracing_setup::init(&logs);

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
        config_dir = %paths.config_dir.display(),
        data_dir = %paths.data_dir.display(),
        log_dir = %logs.display(),
        "Kaigai starting"
    );

    if let Err(error) = std::fs::create_dir_all(&paths.data_dir) {
        tracing::warn!(%error, path = %paths.data_dir.display(), "could not create data directory");
    }

    let lock_key = paths
        .data_dir
        .join(APP_IDENTIFIER)
        .to_string_lossy()
        .into_owned();
    let instance = match single_instance::SingleInstance::new(&lock_key) {
        Ok(instance) => instance,
        Err(error) => {
            tracing::error!(%error, "could not acquire single-instance lock");
            return;
        }
    };
    if !instance.is_single() {
        tracing::info!("another Kaigai instance is already running; exiting");
        return;
    }

    let config_dir = paths.config_dir.clone();
    let prefs_path = paths.ui_prefs_path();
    let prefs = UiPreferences::load(&prefs_path);
    let services = AppServices::new(paths);

    let runtime = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("kaigai-backend")
            .build()
            .expect("failed to build Tokio runtime"),
    );
    let backend = runtime.handle().clone();

    {
        let services = services.clone();
        backend.spawn(async move {
            services.maybe_auto_update_yt_dlp().await;
        });
    }

    let app_services = services.clone();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            app::launch(cx, &app_services, &backend, config_dir, prefs, prefs_path);
        });

    // Join any active Whisper worker before exit so GGML Metal contexts drop cleanly.
    services.shutdown();
    drop(instance);
}
