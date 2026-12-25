//! OS integration that is not tied to a window: VS Code, source updates.

mod folders;
mod health;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use mas_core::contracts::{TerminalSpec, Terminals};
use mas_core::{fail, route, AppError, Ctx, Module, Result, Router};

/// Locate `Code.exe` directly (no `code.cmd` + shell). `AICT_VSCODE_PATH` overrides.
pub fn find_vscode(env: &dyn Fn(&str) -> Option<String>, exists: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = Vec::new();
    if let Some(p) = env("AICT_VSCODE_PATH") {
        c.push(PathBuf::from(p));
    }
    if let Some(l) = env("LOCALAPPDATA") {
        c.push(Path::new(&l).join("Programs").join("Microsoft VS Code").join("Code.exe"));
    }
    for base in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(b) = env(base) {
            c.push(Path::new(&b).join("Microsoft VS Code").join("Code.exe"));
        }
    }
    for dir in mas_proc::enriched_path().split(';').filter(|d| !d.is_empty()) {
        if exists(&Path::new(dir).join("code.cmd")) {
            c.push(Path::new(dir).join("..").join("Code.exe"));
        }
    }
    c.into_iter().find(|p| exists(p))
}

pub fn open_in_vscode(target: &str) -> Result<()> {
    let p = Path::new(target);
    if target.is_empty() || !p.is_absolute() || !p.exists() {
        fail!("INVALID_INPUT", "Đường dẫn không hợp lệ hoặc không tồn tại: {}", if target.is_empty() { "(trống)" } else { target });
    }
    let launcher = find_vscode(&|k| std::env::var(k).ok(), &|p| p.exists()).ok_or_else(|| {
        AppError::new("NOT_INSTALLED", "Không tìm thấy VS Code (Code.exe). Hãy cài VS Code hoặc đặt biến môi trường AICT_VSCODE_PATH.")
    })?;
    // Detached: VS Code outlives the studio; the path is a separate argument, never shell-parsed.
    std::process::Command::new(&launcher)
        .arg(target)
        .envs(mas_proc::enriched_env(&["ELECTRON_RUN_AS_NODE"]))
        .spawn()
        .map_err(|e| AppError::new("SPAWN", format!("Không khởi chạy được VS Code: {e}")))?;
    Ok(())
}

/// Repository root when running from a source checkout (debug builds only).
fn source_root() -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    root.join(".git").exists().then(|| mas_core::paths::normalize(&root))
}

pub struct SystemModule {
    ctx: Arc<Ctx>,
}

impl SystemModule {
    pub fn new(ctx: Arc<Ctx>) -> Arc<Self> {
        Arc::new(Self { ctx })
    }
}

impl Module for SystemModule {
    fn id(&self) -> &'static str {
        "system"
    }
    fn routes(self: Arc<Self>, r: &mut Router) {
        health::routes(r);
        r.add("openInVsCode", |a: mas_core::Args| async move {
            let p: String = a.get(0)?;
            tokio::task::spawn_blocking(move || open_in_vscode(&p)).await?
        });
        route!(r, self, "runSourceUpdate", |s, _a| {
            let Some(root) = source_root() else {
                return Err(AppError::new(
                    "UNSUPPORTED",
                    "Bản cài đặt dùng trình cập nhật tích hợp. Cập nhật từ Git chỉ dành cho bản chạy từ mã nguồn.",
                ));
            };
            let term = s.ctx.get::<dyn Terminals>().ok_or_else(|| AppError::internal("Terminal chưa sẵn sàng"))?;
            let info = term.spawn(TerminalSpec {
                cwd: root,
                title: "Cập nhật từ Git".into(),
                program: Some("powershell.exe".into()),
                args: vec![
                    "-NoLogo".into(),
                    "-NoExit".into(),
                    "-Command".into(),
                    "git pull --ff-only origin main; cd ui; npm install; cd ..; cargo build -p app-tauri".into(),
                ],
                ..Default::default()
            })?;
            Ok(serde_json::json!({ "ptyId": info.id }))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_vscode_via_override() {
        let found = find_vscode(
            &|k| (k == "AICT_VSCODE_PATH").then(|| "C:/fake/Code.exe".to_string()),
            &|p| p == Path::new("C:/fake/Code.exe"),
        );
        assert_eq!(found, Some(PathBuf::from("C:/fake/Code.exe")));
    }

    #[test]
    fn vscode_rejects_bad_paths() {
        assert_eq!(open_in_vscode("").unwrap_err().code, "INVALID_INPUT");
        assert_eq!(open_in_vscode("relative/x").unwrap_err().code, "INVALID_INPUT");
    }
}
