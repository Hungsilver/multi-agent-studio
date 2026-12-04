//! OS integration that is not tied to a window: VS Code, update checks.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use mas_core::contracts::{TerminalSpec, Terminals};
use mas_core::{fail, route, AppError, Ctx, Module, Result, Router};
use serde::Serialize;

pub const REPO_OWNER: &str = "Hungsilver";
pub const REPO_NAME: &str = "multi-agent-studio";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const ALLOWED_DOWNLOAD_PREFIX: &str = "https://github.com/Hungsilver/multi-agent-studio/releases/download/";

pub fn repo_url() -> String {
    format!("https://github.com/{REPO_OWNER}/{REPO_NAME}")
}
pub fn releases_url() -> String {
    format!("{}/releases", repo_url())
}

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

pub fn compare_semver(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |v: &str| -> Vec<u64> {
        v.trim().trim_start_matches(['v', 'V']).split('-').next().unwrap_or("").split('.').map(|n| n.parse().unwrap_or(0)).collect()
    };
    let (pa, pb) = (parse(a), parse(b));
    for i in 0..pa.len().max(pb.len()).max(3) {
        let o = pa.get(i).unwrap_or(&0).cmp(pb.get(i).unwrap_or(&0));
        if o.is_ne() {
            return o;
        }
    }
    std::cmp::Ordering::Equal
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub install_mode: &'static str,
    pub repo_url: String,
    pub releases_url: String,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installer_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installer_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installer_size: Option<u64>,
    pub message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallUpdateResult {
    pub version: String,
    pub file_name: String,
    pub path: String,
    pub message: String,
}

fn install_mode() -> &'static str {
    if cfg!(debug_assertions) {
        "source"
    } else {
        "packaged"
    }
}

fn info(status: &'static str, message: String) -> UpdateInfo {
    UpdateInfo {
        current_version: VERSION.into(),
        install_mode: install_mode(),
        repo_url: repo_url(),
        releases_url: releases_url(),
        status,
        latest_version: None,
        release_url: Some(releases_url()),
        release_notes: None,
        installer_name: None,
        installer_url: None,
        installer_size: None,
        message,
    }
}

fn sanitize_installer_name(raw: &str) -> Option<String> {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let cleaned: String = base
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' })
        .collect();
    if cleaned.is_empty() || cleaned.starts_with('.') || !cleaned.to_ascii_lowercase().ends_with(".exe") {
        return None;
    }
    Some(cleaned)
}

/// Picks the best Windows `.exe` installer asset from a GitHub release payload,
/// accepting only downloads hosted under this repository's official releases path.
pub(crate) fn pick_windows_installer(assets: &[serde_json::Value]) -> Option<(String, String, Option<u64>)> {
    let mut best: Option<(u8, String, String, Option<u64>)> = None;
    for asset in assets {
        let Some(url) = asset["browser_download_url"].as_str() else { continue };
        if !url.starts_with(ALLOWED_DOWNLOAD_PREFIX) {
            continue;
        }
        let raw_name = asset["name"].as_str().unwrap_or("");
        let Some(safe_name) = sanitize_installer_name(raw_name) else { continue };
        let lower = safe_name.to_ascii_lowercase();
        let score = if lower.ends_with("x64-setup.exe") {
            3
        } else if lower.ends_with("-setup.exe") {
            2
        } else {
            1
        };
        let size = asset["size"].as_u64();
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, safe_name, url.to_string(), size));
        }
    }
    best.map(|(_, name, url, size)| (name, url, size))
}

fn github_client(timeout_secs: u64) -> std::result::Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| format!("Lỗi khởi tạo HTTP client: {e}"))
}

fn github_release_request(client: &reqwest::Client) -> reqwest::RequestBuilder {
    let mut req = client
        .get(format!("https://api.github.com/repos/{REPO_OWNER}/{REPO_NAME}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "Multi-Agent-Studio");
    if let Ok(t) = std::env::var("GITHUB_TOKEN").or_else(|_| std::env::var("GH_TOKEN")) {
        req = req.bearer_auth(t);
    }
    req
}

pub async fn check_update() -> UpdateInfo {
    let client = match github_client(8) {
        Ok(c) => c,
        Err(e) => return info("error", e),
    };
    let res = match github_release_request(&client).send().await {
        Ok(r) => r,
        Err(e) => return info("error", format!("Lỗi kết nối khi kiểm tra cập nhật: {e}")),
    };
    let status = res.status().as_u16();
    if matches!(status, 401 | 403 | 404) {
        return info(
            "private-or-unreachable",
            "Repository đang ở chế độ Private (hoặc chưa có bản Release). Hãy mở trang GitHub Releases trên trình duyệt đã đăng nhập để tải bản mới nhất.".into(),
        );
    }
    if !res.status().is_success() {
        return info("error", format!("Không thể kiểm tra cập nhật (HTTP {status})."));
    }
    let data: serde_json::Value = match res.json().await {
        Ok(v) => v,
        Err(e) => return info("error", format!("Phản hồi không hợp lệ: {e}")),
    };
    let latest = data["tag_name"].as_str().unwrap_or("").trim().trim_start_matches(['v', 'V']).to_string();
    let release_url = data["html_url"].as_str().map(String::from).unwrap_or_else(releases_url);
    let installer = data["assets"].as_array().and_then(|a| pick_windows_installer(a));
    if !latest.is_empty() && compare_semver(&latest, VERSION).is_gt() {
        let notes = release_notes_excerpt(data["body"].as_str().unwrap_or(""));
        let (installer_name, installer_url, installer_size) = match installer {
            Some((n, u, s)) => (Some(n), Some(u), s),
            None => (None, None, None),
        };
        let message = if installer_url.is_some() {
            format!("Đã có phiên bản mới v{latest} (bạn đang dùng v{VERSION}). Bấm \"Tải & cài đặt\" để cập nhật ngay.")
        } else {
            format!("Đã có phiên bản mới v{latest} (bạn đang dùng v{VERSION}). Mở Releases để tải bộ cài mới.")
        };
        return UpdateInfo {
            status: "update-available",
            latest_version: Some(latest.clone()),
            release_url: Some(release_url),
            release_notes: (!notes.is_empty()).then_some(notes),
            installer_name,
            installer_url,
            installer_size,
            message,
            ..info("update-available", String::new())
        };
    }
    UpdateInfo {
        latest_version: Some(if latest.is_empty() { VERSION.into() } else { latest }),
        release_url: Some(release_url),
        ..info("up-to-date", format!("Bạn đang dùng phiên bản mới nhất (v{VERSION})."))
    }
}

/// Downloads the latest Windows NSIS `.exe` installer from GitHub Releases into a temp
/// directory and launches it detached so the user can upgrade without opening a browser.
pub async fn download_and_install_update() -> Result<InstallUpdateResult> {
    let client = github_client(180).map_err(AppError::internal)?;
    let res = github_release_request(&client)
        .send()
        .await
        .map_err(|e| AppError::new("NET_ERROR", format!("Không thể kết nối GitHub Releases: {e}")))?;
    let status = res.status().as_u16();
    if !res.status().is_success() {
        fail!("HTTP_ERROR", "Không lấy được thông tin bản Release mới nhất (HTTP {status}).");
    }
    let data: serde_json::Value = res.json().await.map_err(|e| AppError::internal(format!("Phản hồi không hợp lệ: {e}")))?;
    let latest = data["tag_name"].as_str().unwrap_or("").trim().trim_start_matches(['v', 'V']).to_string();
    let (file_name, url, expected_size) = data["assets"]
        .as_array()
        .and_then(|a| pick_windows_installer(a))
        .ok_or_else(|| AppError::new("NOT_FOUND", "Không tìm thấy tệp bộ cài Windows (.exe) trong bản Release mới nhất."))?;

    let mut req = client.get(&url).header("User-Agent", "Multi-Agent-Studio");
    if let Ok(t) = std::env::var("GITHUB_TOKEN").or_else(|_| std::env::var("GH_TOKEN")) {
        req = req.bearer_auth(t);
    }
    let dl = req
        .send()
        .await
        .map_err(|e| AppError::new("DOWNLOAD_FAILED", format!("Tải bộ cài thất bại: {e}")))?;
    if !dl.status().is_success() {
        fail!("DOWNLOAD_FAILED", "Không tải được bộ cài (HTTP {}).", dl.status().as_u16());
    }
    let bytes = dl
        .bytes()
        .await
        .map_err(|e| AppError::new("DOWNLOAD_FAILED", format!("Lỗi đọc dữ liệu bộ cài: {e}")))?;
    if bytes.is_empty() {
        fail!("DOWNLOAD_FAILED", "Tệp bộ cài tải về bị rỗng.");
    }
    if let Some(exp) = expected_size {
        if bytes.len() as u64 != exp {
            fail!(
                "DOWNLOAD_FAILED",
                "Kích thước tệp tải về ({} bytes) không khớp bản phát hành ({exp} bytes).",
                bytes.len()
            );
        }
    }

    let update_dir = std::env::temp_dir().join("MultiAgentStudio-updates");
    std::fs::create_dir_all(&update_dir)?;
    let part_path = update_dir.join(format!("{file_name}.part"));
    let final_path = update_dir.join(&file_name);
    std::fs::write(&part_path, &bytes)?;
    let _ = std::fs::remove_file(&final_path);
    std::fs::rename(&part_path, &final_path)?;

    let mut cmd = std::process::Command::new(&final_path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn()
        .map_err(|e| AppError::new("LAUNCH_FAILED", format!("Đã tải xong nhưng không mở được trình cài đặt: {e}")))?;

    let ver_label = if latest.is_empty() { VERSION.to_string() } else { latest };
    Ok(InstallUpdateResult {
        version: ver_label.clone(),
        file_name,
        path: final_path.to_string_lossy().into_owned(),
        message: format!("Đã tải xong bộ cài v{ver_label}. Đang mở trình cài đặt…"),
    })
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
        r.add("openInVsCode", |a: mas_core::Args| async move {
            let p: String = a.get(0)?;
            tokio::task::spawn_blocking(move || open_in_vscode(&p)).await?
        });
        r.add("checkAppUpdate", |_a: mas_core::Args| async move { Ok(check_update().await) });
        r.add("installAppUpdate", |_a: mas_core::Args| async move { download_and_install_update().await });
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

/// Release notes for the update panel: whole lines only (never cut mid-word),
/// up to ~4000 characters, minus the bot attribution footer.
fn release_notes_excerpt(body: &str) -> String {
    let mut out = String::new();
    for line in body.lines().filter(|l| !l.contains("Generated with [Claude Code]")) {
        if out.chars().count() + line.chars().count() > 4000 {
            out.push_str("\n…");
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_notes_keep_whole_lines_and_drop_footer() {
        let body = format!("**Fixes**
- a
{}

🤖 Generated with [Claude Code](https://claude.com/claude-code)", "x".repeat(5000));
        let n = release_notes_excerpt(&body);
        assert!(n.starts_with("**Fixes**
- a"));
        assert!(n.ends_with('…') && !n.contains("Claude Code"));
    }

    #[test]
    fn semver_compare() {
        assert!(compare_semver("2.1.0", "2.0.9").is_gt());
        assert!(compare_semver("v2.0.0", "2.0.0").is_eq());
        assert!(compare_semver("2.0.0-beta", "2.0.1").is_lt());
    }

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

    #[test]
    fn picks_only_official_windows_installer_and_sanitizes_name() {
        let assets = vec![
            serde_json::json!({
                "name": "evil.exe",
                "browser_download_url": "https://evil.example.com/evil.exe",
                "size": 100
            }),
            serde_json::json!({
                "name": "Multi Agent_1.1.0_x64-setup.exe",
                "browser_download_url": "https://github.com/Hungsilver/multi-agent-studio/releases/download/v1.1.0/Multi-Agent-Studio_1.1.0_x64-setup.exe",
                "size": 9613691
            }),
        ];
        let picked = pick_windows_installer(&assets).unwrap();
        assert_eq!(picked.0, "Multi-Agent_1.1.0_x64-setup.exe");
        assert_eq!(picked.2, Some(9613691));
        assert!(sanitize_installer_name("../bad.txt").is_none());
    }
}
