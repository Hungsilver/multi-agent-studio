//! Locating AI CLIs and inspecting them (version, default model, model list).
//! Port of v1 `cli-locator.ts`: prefers direct executables over `.ps1`/`.cmd`
//! shims, and runs Codex as `node.exe codex.js` so fnm aliases keep working.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde::Serialize;
use serde_json::Value;

use crate::providers::{ProviderId, ALL};

#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub file: String,
    pub args_prefix: Vec<String>,
    pub resolved_via: &'static str,
    pub executable_path: String,
    pub entry_script: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliStatus {
    pub provider: ProviderId,
    pub name: &'static str,
    pub installed: bool,
    pub executable_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entry_script_path: Option<String>,
    pub resolved_via: &'static str,
    pub version: Option<String>,
    pub default_model: Option<String>,
    pub default_model_source: Option<String>,
    pub models: Vec<String>,
    pub install_command: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}
fn env_dir(k: &str, f: impl FnOnce() -> PathBuf) -> PathBuf {
    std::env::var_os(k).map(PathBuf::from).unwrap_or_else(f)
}
fn comspec() -> String {
    std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into())
}

pub fn codex_home() -> PathBuf {
    home().join(".codex")
}

static CODEX_MODEL: Lazy<Regex> = Lazy::new(|| Regex::new(r#"(?m)^\s*model\s*=\s*["']([^"']+)["']"#).unwrap());

pub fn codex_config_model(codex_home: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(codex_home.join("config.toml")).ok()?;
    CODEX_MODEL.captures(&raw).map(|c| c[1].trim().to_string())
}

pub fn codex_cached_models(codex_home: &Path) -> Vec<String> {
    let Ok(raw) = std::fs::read_to_string(codex_home.join("models_cache.json")) else { return vec![] };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else { return vec![] };
    let models = v.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    let vis = |m: &Value| m.get("visibility").and_then(Value::as_str).map(String::from);
    let mut listed: Vec<&Value> = models.iter().filter(|m| vis(m).as_deref() == Some("list")).collect();
    listed.sort_by_key(|m| m.get("priority").and_then(Value::as_i64).unwrap_or(999));
    let pool: Vec<&Value> = if !listed.is_empty() {
        listed
    } else {
        models.iter().filter(|m| !matches!(vis(m).as_deref(), Some("hide") | Some("hidden"))).collect()
    };
    let mut out: Vec<String> = Vec::new();
    for m in pool {
        let slug = m.get("slug").and_then(Value::as_str).or_else(|| m.get("id").and_then(Value::as_str)).unwrap_or("");
        if !slug.is_empty() && !out.iter().any(|x| x == slug) {
            out.push(slug.into());
        }
    }
    out.truncate(20);
    out
}

/// If the user left the model empty and config.toml names a model the account
/// cannot use, fall back to the first available one.
pub fn effective_codex_model(selected: &str, codex_home: &Path) -> (String, Option<String>) {
    let clean = selected.trim();
    if !clean.is_empty() {
        return (clean.into(), None);
    }
    let cfg = codex_config_model(codex_home);
    let cached = codex_cached_models(codex_home);
    if let Some(c) = cfg {
        if !cached.is_empty() && !cached.contains(&c) {
            let first = cached[0].clone();
            return (
                first.clone(),
                Some(format!("Model \"{c}\" trong ~/.codex/config.toml không nằm trong danh sách khả dụng — tự động chuyển sang \"{first}\".")),
            );
        }
    }
    (String::new(), None)
}

fn read_tail(p: &Path, max: u64) -> Option<String> {
    let mut f = std::fs::File::open(p).ok()?;
    let len = f.metadata().ok()?.len();
    if len > max {
        f.seek(SeekFrom::Start(len - max)).ok()?;
    }
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

static CLAUDE_MODEL: Lazy<Regex> = Lazy::new(|| Regex::new(r#""model"\s*:\s*"(claude-[^"]+)""#).unwrap());
static AGY_LABEL: Lazy<Regex> = Lazy::new(|| Regex::new(r#"Propagating selected model override to backend:\s*label="([^"]+)""#).unwrap());

pub fn claude_default_model(claude_home: &Path) -> (String, String) {
    if let Ok(raw) = std::fs::read_to_string(claude_home.join("settings.json")) {
        if let Some(m) = serde_json::from_str::<Value>(&raw).ok().and_then(|v| v.get("model").and_then(Value::as_str).map(|s| s.trim().to_string())) {
            if !m.is_empty() {
                return (m, "~/.claude/settings.json".into());
            }
        }
    }
    let env = std::env::var("ANTHROPIC_MODEL").or_else(|_| std::env::var("CLAUDE_MODEL")).unwrap_or_default();
    if !env.trim().is_empty() {
        return (env.trim().into(), "biến môi trường".into());
    }
    let mut cands: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    if let Ok(projects) = std::fs::read_dir(claude_home.join("projects")) {
        for p in projects.flatten().filter(|e| e.path().is_dir()) {
            if let Ok(files) = std::fs::read_dir(p.path()) {
                for f in files.flatten() {
                    let path = f.path();
                    if path.extension().map(|e| e == "jsonl").unwrap_or(false) {
                        if let Ok(m) = f.metadata().and_then(|m| m.modified()) {
                            cands.push((path, m));
                        }
                    }
                }
            }
        }
    }
    cands.sort_by_key(|a| std::cmp::Reverse(a.1));
    for (p, _) in cands.into_iter().take(3) {
        if let Some(tail) = read_tail(&p, 131_072) {
            if let Some(last) = CLAUDE_MODEL.captures_iter(&tail).last() {
                return (last[1].to_string(), "mặc định Claude CLI".into());
            }
        }
    }
    ("sonnet".into(), "mặc định CLI".into())
}

pub fn agy_default_model(models: &[(String, String)], agy_home: &Path) -> (Option<String>, Option<String>) {
    if let Ok(raw) = std::fs::read_to_string(agy_home.join("settings.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            let m = v.get("model").and_then(Value::as_str).or_else(|| v.get("defaultModel").and_then(Value::as_str)).unwrap_or("").trim().to_string();
            if !m.is_empty() {
                return (Some(m), Some("~/.gemini/antigravity-cli/settings.json".into()));
            }
        }
    }
    if let Some(tail) = read_tail(&agy_home.join("cli.log"), 96_000) {
        if let Some(label) = AGY_LABEL.captures_iter(&tail).last().map(|c| c[1].to_lowercase()) {
            if let Some((id, _)) = models.iter().find(|(id, l)| l.to_lowercase() == label || id.to_lowercase() == label) {
                return (Some(id.clone()), Some("mặc định AGY CLI".into()));
            }
        }
    }
    match models.first() {
        Some((id, _)) => (Some(id.clone()), Some("mặc định AGY CLI".into())),
        None => (None, None),
    }
}

fn find_in(names: &[&str], dirs: &[PathBuf]) -> Option<PathBuf> {
    for d in dirs {
        let ds = d.to_string_lossy();
        if ds.is_empty() || mas_proc::env::is_transient_fnm(&ds) || !d.is_dir() {
            continue;
        }
        for n in names {
            let f = d.join(n);
            if f.is_file() {
                return Some(f);
            }
        }
    }
    None
}

fn wrap(path: PathBuf, via: &'static str) -> Resolved {
    let s = path.to_string_lossy().to_string();
    let low = s.to_lowercase();
    if low.ends_with(".cmd") || low.ends_with(".bat") {
        Resolved { file: comspec(), args_prefix: vec!["/d".into(), "/s".into(), "/c".into(), s.clone()], resolved_via: via, executable_path: s, entry_script: None }
    } else {
        Resolved { file: s.clone(), args_prefix: vec![], resolved_via: via, executable_path: s, entry_script: None }
    }
}

pub fn resolve(p: ProviderId, override_path: Option<&str>) -> Option<Resolved> {
    let home = home();
    let local = env_dir("LOCALAPPDATA", || home.join("AppData").join("Local"));
    let app_data = env_dir("APPDATA", || home.join("AppData").join("Roaming"));
    let bins: Vec<PathBuf> = mas_proc::env::bin_dirs().into_iter().map(PathBuf::from).collect();

    if let Some(o) = override_path.filter(|o| !o.is_empty() && Path::new(o).exists()) {
        if o.to_lowercase().ends_with(".js") {
            let node = find_in(&["node.exe"], &bins).map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| "node.exe".into());
            return Some(Resolved { file: node, args_prefix: vec![o.into()], resolved_via: "override", executable_path: o.into(), entry_script: Some(o.into()) });
        }
        return Some(wrap(PathBuf::from(o), "override"));
    }
    match p {
        ProviderId::Codex => {
            let fnm = mas_proc::env::fnm_node_dirs();
            let mut dirs = fnm.clone();
            dirs.extend(bins.iter().cloned());
            for d in &dirs {
                let (node, js) = (d.join("node.exe"), d.join("node_modules").join("@openai").join("codex").join("bin").join("codex.js"));
                if node.exists() && js.exists() {
                    let is_fnm = fnm.iter().any(|f| f.to_string_lossy().eq_ignore_ascii_case(&d.to_string_lossy()));
                    let n = node.to_string_lossy().to_string();
                    return Some(Resolved {
                        file: n.clone(),
                        args_prefix: vec![js.to_string_lossy().to_string()],
                        resolved_via: if is_fnm { "fnm" } else { "registry-path" },
                        executable_path: n,
                        entry_script: Some(js.to_string_lossy().to_string()),
                    });
                }
            }
            let mut npm = vec![app_data.join("npm")];
            npm.extend(bins);
            find_in(&["codex.cmd", "codex.exe"], &npm).map(|f| wrap(f, "standard-dir"))
        }
        ProviderId::Agy => {
            let std_dirs = [local.join("agy").join("bin"), home.join(".local").join("bin"), home.join(".gemini").join("antigravity").join("bin")];
            if let Some(f) = find_in(&["agy.exe", "agy.cmd"], &std_dirs) {
                return Some(wrap(f, "standard-dir"));
            }
            find_in(&["agy.exe", "agy.cmd"], &bins).map(|f| wrap(f, "registry-path"))
        }
        ProviderId::Claude => {
            if let Some(f) = find_in(&["claude.exe", "claude.cmd"], &[home.join(".local").join("bin"), app_data.join("npm")]) {
                return Some(wrap(f, "standard-dir"));
            }
            find_in(&["claude.exe", "claude.cmd"], &bins).map(|f| wrap(f, "registry-path"))
        }
    }
}

async fn capture(r: &Resolved, extra: &[&str], timeout: u64) -> Option<String> {
    let mut cmd = mas_proc::command(&r.file);
    cmd.args(&r.args_prefix).args(extra);
    let out = mas_proc::run_capture(cmd, None, None, Duration::from_secs(timeout), 1024 * 1024).await.ok()?;
    out.ok().then(|| out.stdout_str())
}

static CACHE: Lazy<Mutex<Option<Vec<CliStatus>>>> = Lazy::new(Mutex::default);

pub async fn inspect_all(overrides: &Value, force: bool) -> Vec<CliStatus> {
    if !force {
        if let Some(c) = CACHE.lock().clone() {
            return c;
        }
    } else {
        mas_proc::env::refresh();
    }
    let futs = ALL.iter().map(|p| inspect_one(*p, overrides.get(p.as_str()).and_then(Value::as_str).map(String::from)));
    let out = futures::future::join_all(futs).await;
    *CACHE.lock() = Some(out.clone());
    out
}

async fn inspect_one(p: ProviderId, override_path: Option<String>) -> CliStatus {
    let presets: Vec<String> = p.preset_models().iter().map(|s| s.to_string()).collect();
    let Some(r) = resolve(p, override_path.as_deref()) else {
        return CliStatus {
            provider: p,
            name: p.name(),
            installed: false,
            executable_path: None,
            entry_script_path: None,
            resolved_via: "not-found",
            version: None,
            default_model: None,
            default_model_source: None,
            models: presets,
            install_command: p.install_command(),
            notes: None,
        };
    };
    let version = capture(&r, &["--version"], 6).await.and_then(|s| s.trim().lines().next().map(String::from)).filter(|s| !s.is_empty());
    let mut models = presets.clone();
    let (default_model, source, mut notes): (Option<String>, Option<String>, Option<String>);
    notes = None;
    match p {
        ProviderId::Claude => {
            let (m, s) = claude_default_model(&home().join(".claude"));
            if !models.contains(&m) {
                models.insert(0, m.clone());
            }
            default_model = Some(m);
            source = Some(s);
        }
        ProviderId::Codex => {
            let ch = codex_home();
            let cfg = codex_config_model(&ch);
            let cached = codex_cached_models(&ch);
            if !cached.is_empty() {
                if let Some(c) = cfg.as_ref().filter(|c| cached.contains(c)) {
                    default_model = Some(c.clone());
                    source = Some("~/.codex/config.toml".into());
                } else {
                    default_model = Some(cached[0].clone());
                    source = Some(match &cfg {
                        Some(c) => format!("fallback từ {c} (models_cache.json)"),
                        None => "models_cache.json".into(),
                    });
                }
                models = crate::context::dedupe(cached.into_iter().chain(presets));
            } else {
                default_model = cfg.clone();
                source = cfg.as_ref().map(|_| "~/.codex/config.toml".to_string());
                if let Some(c) = cfg.filter(|c| !models.contains(c)) {
                    models.insert(0, c);
                }
            }
            if r.resolved_via == "fnm" {
                notes = Some("Chạy trực tiếp qua node.exe + codex.js (bền vững qua fnm alias, không qua shim .ps1/.cmd).".into());
            }
        }
        ProviderId::Agy => {
            let mut pairs: Vec<(String, String)> = Vec::new();
            if let Some(out) = capture(&r, &["models"], 8).await {
                for line in out.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("Fetching")) {
                    let mut it = line.split('\t');
                    let id = it.next().unwrap_or("").trim().to_string();
                    if !id.is_empty() {
                        let label = it.next().map(|l| l.trim().to_string()).unwrap_or_else(|| id.clone());
                        pairs.push((id, label));
                    }
                }
                if !pairs.is_empty() {
                    models = crate::context::dedupe(pairs.iter().map(|(id, _)| id.clone()));
                }
            }
            let (m, s) = agy_default_model(&pairs, &home().join(".gemini").join("antigravity-cli"));
            default_model = m;
            source = s;
        }
    }
    CliStatus {
        provider: p,
        name: p.name(),
        installed: true,
        executable_path: Some(r.executable_path.clone()),
        entry_script_path: r.entry_script.clone(),
        resolved_via: r.resolved_via,
        version,
        default_model,
        default_model_source: source,
        models,
        install_command: p.install_command(),
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_config_and_cache() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("config.toml"), "# c\nmodel = \"gpt-old\"\n").unwrap();
        std::fs::write(
            d.path().join("models_cache.json"),
            r#"{"models":[{"slug":"b","visibility":"list","priority":2},{"slug":"a","visibility":"list","priority":1},{"slug":"h","visibility":"hide"}]}"#,
        )
        .unwrap();
        assert_eq!(codex_config_model(d.path()).as_deref(), Some("gpt-old"));
        assert_eq!(codex_cached_models(d.path()), vec!["a", "b"]);
        let (m, why) = effective_codex_model("", d.path());
        assert_eq!(m, "a");
        assert!(why.unwrap().contains("gpt-old"));
        assert_eq!(effective_codex_model("x", d.path()).0, "x");
    }

    #[test]
    fn override_cmd_goes_through_cmd_exe() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("claude.cmd");
        std::fs::write(&f, "@echo off").unwrap();
        let r = resolve(ProviderId::Claude, Some(&f.to_string_lossy())).unwrap();
        assert_eq!(r.resolved_via, "override");
        assert_eq!(&r.args_prefix[..3], &["/d", "/s", "/c"]);
    }

    #[test]
    fn agy_default_from_log_label() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("cli.log"), "x\nPropagating selected model override to backend: label=\"Gemini Neon\"\n").unwrap();
        let models = vec![("gemini-a".to_string(), "Gemini A".to_string()), ("gemini-neon".to_string(), "Gemini Neon".to_string())];
        assert_eq!(agy_default_model(&models, d.path()).0.as_deref(), Some("gemini-neon"));
    }
}
