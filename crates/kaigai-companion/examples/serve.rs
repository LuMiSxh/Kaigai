//! Runs the companion server without the desktop UI, for PWA development:
//! `cargo run -p kaigai-companion --example serve`, then open the printed link.

use kaigai_companion::{CompanionConfig, CompanionServer};
use kaigai_core::{AppServices, paths::AppPaths};

#[tokio::main]
async fn main() -> Result<(), String> {
    let services = AppServices::new(AppPaths::discover());
    let config = CompanionConfig::load(&services.paths().config_dir)?;
    let server = CompanionServer::start(
        services.clone(),
        &config,
        &tokio::runtime::Handle::current(),
    )?;
    println!(
        "pairing link: {}",
        server
            .pairing_link()
            .unwrap_or_else(|| "none (no LAN address)".into())
    );
    for url in server.lan_urls() {
        println!("local network: {url}");
    }
    tokio::signal::ctrl_c()
        .await
        .map_err(|error| error.to_string())?;
    server.shutdown().await;
    services.shutdown();
    Ok(())
}
