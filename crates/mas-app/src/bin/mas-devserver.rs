//! Headless core + dev bridge, for running the UI in a browser during
//! development and automated UI testing:
//!
//!   cargo run -p mas-app --bin mas-devserver
//!   (cd ui && npm run dev)  then open http://localhost:1420/?bridge=<printed url>
//!
//! Window-only methods (minimize, folder picker, ...) are stubbed here.

use std::sync::Arc;
use std::time::Duration;

use mas_app::{build_studio, devserver_shell_routes, init_tracing, Options};
use mas_core::Paths;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Own data folder by default: never share a live SQLite file with the desktop app.
    let paths = match std::env::var_os("MAS_DATA_DIR") {
        Some(_) => Paths::resolve(),
        None => Paths::at(Paths::resolve().data_dir.with_file_name("MultiAgentStudio2-dev")),
    };
    let _guard = init_tracing(&paths);
    let port: u16 = std::env::var("MAS_BRIDGE_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(17420);
    let token = std::env::var("MAS_BRIDGE_TOKEN").ok();
    let studio = Arc::new(build_studio(Options { paths, ..Default::default() }, devserver_shell_routes).await?);
    studio.ctx.provide::<dyn mas_core::contracts::Dialogs>(Arc::new(mas_app::EnvDialogs));
    let info = mas_app::bridge::start(studio.clone(), port, token).await?;
    println!("MAS_BRIDGE_URL={}", info.url());
    println!("UI: http://localhost:1420/?bridge={}", urlencode(&info.url()));
    tokio::signal::ctrl_c().await?;
    studio.shutdown(Duration::from_secs(3)).await;
    Ok(())
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}
