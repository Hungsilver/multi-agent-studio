//! Tauri shell. Owns windows, native dialogs and the push transport; all
//! application logic lives in the `mas-*` crates behind `Studio::router`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use mas_app::{build_studio, init_tracing, Options};
use mas_core::{AppError, Args, Paths, PushSink, Router, Studio};
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

const PUSH_EVENT: &str = "mas://push";
const NOTE_LABEL: &str = "note";

#[derive(Serialize, Clone)]
struct PushBatch<'a> {
    channel: &'a str,
    items: &'a [Value],
}

struct TauriSink(AppHandle);
impl PushSink for TauriSink {
    fn push(&self, channel: &str, items: &[Value]) {
        // Only the main window consumes pushes; the note window does not need them.
        if let Some(w) = self.0.get_webview_window("main") {
            let _ = w.emit(PUSH_EVENT, PushBatch { channel, items });
        }
    }
}

struct AppState {
    studio: Arc<Studio>,
}

/// The single command the UI calls. Window-scoped methods are handled here
/// because they depend on which window called; everything else goes to the router.
#[tauri::command]
async fn rpc(
    window: WebviewWindow,
    state: tauri::State<'_, AppState>,
    method: String,
    args: Vec<Value>,
) -> Result<Value, AppError> {
    match method.as_str() {
        "windowMinimize" => {
            window.minimize().map_err(win_err)?;
            Ok(Value::Null)
        }
        "windowMaximize" => {
            if window.is_maximized().unwrap_or(false) {
                window.unmaximize().map_err(win_err)?;
            } else {
                window.maximize().map_err(win_err)?;
            }
            Ok(Value::Null)
        }
        "windowClose" => {
            window.close().map_err(win_err)?;
            Ok(Value::Null)
        }
        "desktopNote" => {
            let action: String = Args(args).get(0)?;
            Ok(Value::Bool(desktop_note(&window, &action)?))
        }
        _ => state.studio.router.call(&method, args).await,
    }
}

fn win_err(e: tauri::Error) -> AppError {
    AppError::new("WINDOW", e.to_string())
}

fn focus(w: &WebviewWindow) {
    let _ = w.unminimize();
    let _ = w.show();
    let _ = w.set_focus();
}

fn desktop_note(caller: &WebviewWindow, action: &str) -> Result<bool, AppError> {
    let app = caller.app_handle();
    let existing = app.get_webview_window(NOTE_LABEL);
    match (caller.label(), action) {
        ("main", "focus") => Ok(existing.map(|w| focus(&w)).is_some()),
        ("main", "open") => {
            if let Some(w) = existing {
                focus(&w);
                return Ok(true);
            }
            WebviewWindowBuilder::new(app, NOTE_LABEL, WebviewUrl::App("index.html#desktop-note".into()))
                .title("Ghi chú nhanh")
                .inner_size(280.0, 420.0)
                .min_inner_size(245.0, 200.0)
                .decorations(false)
                .always_on_top(true)
                .maximizable(false)
                .skip_taskbar(false)
                .build()
                .map_err(win_err)?;
            Ok(true)
        }
        (NOTE_LABEL, "close" | "dock") => {
            if action == "dock" {
                if let Some(main) = app.get_webview_window("main") {
                    focus(&main);
                    let _ = main.emit(PUSH_EVENT, PushBatch { channel: "note:docked", items: &[Value::Null] });
                }
            }
            caller.close().map_err(win_err)?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn shell_routes(app: AppHandle) -> impl FnOnce(&mut Router) {
    move |r: &mut Router| {
        let a = app.clone();
        r.add("pickFolder", move |_args: Args| {
            let a = a.clone();
            async move {
                let picked = tokio::task::spawn_blocking(move || a.dialog().file().blocking_pick_folder()).await?;
                Ok(picked.and_then(|p| p.into_path().ok()).map(|p| p.to_string_lossy().to_string()))
            }
        });
        let a = app.clone();
        r.add("openInExplorer", move |args: Args| {
            let a = a.clone();
            async move {
                let p: String = args.get(0)?;
                if !std::path::Path::new(&p).exists() {
                    return Err(AppError::not_found(format!("Không tìm thấy: {p}")));
                }
                a.opener().open_path(p, None::<&str>).map_err(|e| AppError::new("OPEN", e.to_string()))
            }
        });
        let a = app.clone();
        r.add("openExternalUrl", move |args: Args| {
            let a = a.clone();
            async move {
                let url: String = args.get(0)?;
                if !(url.starts_with("http://") || url.starts_with("https://")) {
                    return Err(AppError::invalid("Chỉ mở được liên kết http(s)"));
                }
                a.opener().open_url(url, None::<&str>).map_err(|e| AppError::new("OPEN", e.to_string()))
            }
        });
        let a = app.clone();
        r.add("getAppVersion", move |_args: Args| {
            let version = a.package_info().version.to_string();
            async move {
                Ok(serde_json::json!({
                    "version": version,
                    "installMode": if cfg!(debug_assertions) { "source" } else { "packaged" },
                    "repoUrl": "https://github.com/Hungsilver/multi-agent-studio",
                    "releasesUrl": "https://github.com/Hungsilver/multi-agent-studio/releases"
                }))
            }
        });
    }
}

pub fn run() {
    let paths = Paths::resolve();
    let _log_guard = init_tracing(&paths);
    let shutting_down = Arc::new(AtomicBool::new(false));

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                focus(&w);
            }
        }))
        .plugin(tauri_plugin_window_state::Builder::default().with_denylist(&[NOTE_LABEL]).build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![rpc])
        .setup(move |app| {
            let handle = app.handle().clone();
            let studio = tauri::async_runtime::block_on(build_studio(
                Options { paths: paths.clone(), ..Default::default() },
                shell_routes(handle.clone()),
            ))
            .map_err(|e| anyhow::anyhow!("{}", e.message))?;
            let studio = Arc::new(studio);
            studio.ctx.events.add_sink(Arc::new(TauriSink(handle.clone())));

            #[cfg(all(debug_assertions, feature = "dev-bridge"))]
            {
                let s = studio.clone();
                tauri::async_runtime::spawn(async move {
                    match mas_app::bridge::start(s, 17420, std::env::var("MAS_BRIDGE_TOKEN").ok()).await {
                        Ok(info) => tracing::info!(url = %info.url(), "dev bridge listening"),
                        Err(e) => tracing::warn!("dev bridge not started: {e}"),
                    }
                });
            }

            app.manage(AppState { studio });
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.show();
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to build Tauri application");

    app.run(move |handle, event| {
        if let RunEvent::ExitRequested { api, .. } = event {
            // Give modules a bounded chance to stop child processes and flush data.
            if !shutting_down.swap(true, Ordering::SeqCst) {
                api.prevent_exit();
                let handle = handle.clone();
                let studio = handle.state::<AppState>().studio.clone();
                tauri::async_runtime::spawn(async move {
                    studio.shutdown(Duration::from_secs(3)).await;
                    handle.exit(0);
                });
            }
        }
    });
}
