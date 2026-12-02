//! Builds the Studio from all modules. Shared by the Tauri shell and the
//! headless dev server, so both run exactly the same core.

pub mod bridge;

use std::sync::Arc;

use mas_core::{Ctx, Events, Paths, Router, Secrets, Storage, Studio};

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
        .module(mas_ai::AiModule::new(ctx.clone()))?
        .module(mas_apps::AppsModule::new(ctx.clone()))?;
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
