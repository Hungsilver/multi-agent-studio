//! Self-update: check, download in the background, then install and relaunch on request.
//! Packages are verified against the public key in `tauri.conf.json` before they are staged.

use std::sync::Arc;
use std::time::Duration;

use mas_core::{AppError, Args, Result, Router};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Error, Update, UpdaterExt};
use tauri_plugin_window_state::{AppHandleExt, StateFlags};
use tokio::sync::Mutex;

use crate::AppState;

/// The verified installer waiting for the user to restart.
type Staged = Arc<Mutex<Option<(Update, Vec<u8>)>>>;

fn update_err(e: Error) -> AppError {
    let msg = match &e {
        Error::ReleaseNotFound => "Chưa có thông tin cập nhật trên GitHub Releases.".into(),
        Error::Minisign(_) => "Bản cập nhật có chữ ký không hợp lệ nên đã bị từ chối.".into(),
        _ => format!("Không cập nhật được: {e}"),
    };
    AppError::new("UPDATE", msg)
}

async fn find_update(app: &AppHandle) -> Result<Option<Update>> {
    let updater = app.updater_builder().timeout(Duration::from_secs(20)).build().map_err(update_err)?;
    updater.check().await.map_err(update_err)
}

async fn download(app: &AppHandle, staged: &Staged) -> Result<Value> {
    // Held for the whole download, so a second caller waits and then reuses the result.
    let mut slot = staged.lock().await;
    let Some(mut update) = find_update(app).await? else {
        return Err(AppError::not_found("Không có bản cập nhật mới."));
    };
    let version = update.version.clone();
    if slot.as_ref().is_some_and(|(u, _)| u.version == version) {
        return Ok(json!({ "version": version }));
    }
    update.timeout = Some(Duration::from_secs(600));
    let events = app.state::<AppState>().studio.ctx.events.clone();
    let (mut done, mut last) = (0u64, 0u64);
    let bytes = update
        .download(
            |chunk, total| {
                done += chunk as u64;
                let percent = total.filter(|t| *t > 0).map_or(0, |t| (done * 100 / t).min(100));
                if percent != last {
                    last = percent;
                    events.emit("app:updateProgress", json!({ "percent": percent }));
                }
            },
            || {},
        )
        .await
        .map_err(update_err)?;
    *slot = Some((update, bytes));
    Ok(json!({ "version": version }))
}

/// Does not return on success: the installer starts, this process exits, and the
/// installer opens the new version.
async fn install(app: &AppHandle, staged: &Staged) -> Result<()> {
    let slot = staged.lock().await;
    let Some((update, bytes)) = slot.as_ref() else {
        return Err(AppError::not_found("Bản cập nhật chưa tải xong."));
    };
    // The updater exits the process directly, so the normal exit cleanup has to run here.
    let _ = app.save_window_state(StateFlags::all());
    app.state::<AppState>().studio.shutdown(Duration::from_secs(3)).await;
    update.install(bytes).map_err(update_err)
}

pub fn routes(app: AppHandle, r: &mut Router) {
    let staged = Staged::default();
    let a = app.clone();
    r.add("checkAppUpdate", move |_: Args| {
        let a = a.clone();
        async move {
            let found = find_update(&a).await?;
            Ok(found.map(|u| json!({ "version": u.version, "notes": u.body })))
        }
    });
    let (a, s) = (app.clone(), staged.clone());
    r.add("downloadAppUpdate", move |_: Args| {
        let (a, s) = (a.clone(), s.clone());
        async move { download(&a, &s).await }
    });
    r.add("installAppUpdate", move |_: Args| {
        let (a, s) = (app.clone(), staged.clone());
        async move { install(&a, &s).await }
    });
}
