//! Headless core + dev bridge, for running the UI in a browser during
//! development and automated UI testing:
//!
//!   cargo run -p mas-app --bin mas-devserver
//!   (cd ui && npm run dev)  then open http://localhost:1420/?bridge=<printed url>
//!
//! Window-only methods (minimize, folder picker, ...) are stubbed here.

use std::sync::Arc;
use std::time::Duration;

use mas_app::{build_studio, init_tracing, Options};
use mas_core::{AppError, Args, Paths, Router};

fn shell_stubs(r: &mut Router) {
    for name in ["windowMinimize", "windowMaximize", "windowClose"] {
        r.add(name, |_a: Args| async { Ok(()) });
    }
    r.add("desktopNote", |_a: Args| async { Ok(false) });
    // Lets automated tests "pick" a folder: MAS_PICK_FOLDER=<path>.
    r.add("pickFolder", |_a: Args| async { Ok(std::env::var("MAS_PICK_FOLDER").ok()) });
    r.add("getAppVersion", |_a: Args| async {
        Ok(serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "installMode": "source",
            "repoUrl": "https://github.com/Hungsilver/multi-agent-studio",
            "releasesUrl": "https://github.com/Hungsilver/multi-agent-studio/releases"
        }))
    });
    r.add("openExternalUrl", |a: Args| async move {
        let url: String = a.get(0)?;
        tracing::info!(url, "openExternalUrl (devserver: not opened)");
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(AppError::invalid("Chỉ mở được liên kết http(s)"));
        }
        Ok(())
    });
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let paths = Paths::resolve();
    let _guard = init_tracing(&paths);
    let port: u16 = std::env::var("MAS_BRIDGE_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(17420);
    let token = std::env::var("MAS_BRIDGE_TOKEN").ok();
    let studio = Arc::new(build_studio(Options { paths, ..Default::default() }, shell_stubs).await?);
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
