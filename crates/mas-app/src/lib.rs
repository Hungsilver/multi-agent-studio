//! Builds the Studio from all modules. Shared by the Tauri shell and the
//! headless dev server, so both run exactly the same core.

pub mod bridge;

use std::sync::Arc;

use mas_core::{AppError, Args, Ctx, Events, Paths, Router, Secrets, Storage, Studio};

pub struct Options {
    pub paths: Paths,
    pub secrets: Secrets,
}

impl Default for Options {
    fn default() -> Self {
        Self { paths: Paths::resolve(), secrets: Secrets::os() }
    }
}

/// Must run inside a Tokio runtime. `shell_routes` lets the host add methods
/// that need the window system (window controls, dialogs, ...).
pub async fn build_studio(opts: Options, shell_routes: impl FnOnce(&mut Router)) -> mas_core::Result<Studio> {
    std::fs::create_dir_all(&opts.paths.data_dir)?;
    let storage = Storage::open(&opts.paths.db_file())?;
    let ctx = Ctx::new(storage, Events::new(), opts.secrets, opts.paths);
    // Order matters only for services: providers before consumers.
    let b = Studio::builder(ctx.clone())
        .module(mas_core::studio::StudioModule::new(ctx.clone()))?
        .module(mas_pty::PtyModule::new(ctx.clone()))?
        .module(mas_fs::FsModule::new(ctx.clone()))?
        .module(mas_system::SystemModule::new(ctx.clone()))?
        .module(mas_git::GitModule::new())?
        .module(mas_gov::GovModule::new(ctx.clone()))?
        .module(mas_ai::AiModule::new(ctx.clone()))?
        .module(mas_apps::AppsModule::new(ctx.clone()))?
        .module(mas_db::DbModule::new(ctx.clone()))?;
    b.routes(shell_routes).start().await
}

/// Logs to stderr and to a daily rolling file in the data dir. Keep the guard alive.
pub fn init_tracing(paths: &Paths) -> tracing_appender::non_blocking::WorkerGuard {
    use tracing_subscriber::{fmt, prelude::*, EnvFilter};
    let file = tracing_appender::rolling::daily(paths.logs_dir(), "studio.log");
    let (writer, guard) = tracing_appender::non_blocking(file);
    let filter = EnvFilter::try_from_env("MAS_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_writer(std::io::stderr))
        .with(fmt::layer().with_ansi(false).with_writer(writer))
        .try_init();
    guard
}

pub type SharedStudio = Arc<Studio>;

/// Window-only methods, stubbed for the headless dev server and tests.
pub fn devserver_shell_routes(r: &mut Router) {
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
    r.add("checkAppUpdate", |_a: Args| async { Ok(None::<()>) });
    for name in ["downloadAppUpdate", "installAppUpdate"] {
        r.add(name, |_a: Args| async { Err::<(), _>(AppError::new("UNSUPPORTED", "Chỉ cập nhật được từ bản cài đặt.")) });
    }
    r.add("openInExplorer", |a: Args| async move {
        let p: String = a.get(0)?;
        if !std::path::Path::new(&p).exists() {
            return Err(AppError::not_found(format!("Không tìm thấy: {p}")));
        }
        tracing::info!(p, "openInExplorer (devserver: not opened)");
        Ok(())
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


/// File dialogs for the dev server: paths come from `MAS_SAVE_FILE` / `MAS_OPEN_FILE`.
pub struct EnvDialogs;

#[mas_core::async_trait]
impl mas_core::contracts::Dialogs for EnvDialogs {
    async fn save_file(&self, _title: &str, _default_name: &str, _ext: &str) -> Option<std::path::PathBuf> {
        std::env::var_os("MAS_SAVE_FILE").map(Into::into)
    }
    async fn open_file(&self, _title: &str, _ext: &str) -> Option<std::path::PathBuf> {
        std::env::var_os("MAS_OPEN_FILE").map(Into::into)
    }
}
