//! Discover runnable projects (.NET web/worker/console, Vite) under scan roots.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

use crate::catalog::{generate_id, AppConfig, Catalog};

pub const SKIP_DIRS: &[&str] = &["node_modules", "bin", "obj", "dist", "build", "coverage", "packages", "wwwroot", "@mf-types", "TestResults"];

#[derive(Debug, Clone, PartialEq)]
pub struct Discovered {
    pub group: String,
    pub name: String,
    pub kind: String,
    pub port: u16,
    pub url: String,
    pub dir: String,
    pub start: String,
}

pub fn find_project_files(root: &Path, max_depth: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().to_string();
            if ft.is_file() {
                if name.ends_with(".csproj") || name == "package.json" {
                    out.push(e.path());
                }
            } else if ft.is_dir() && depth < max_depth && !name.starts_with('.') && !SKIP_DIRS.contains(&name.as_str()) {
                stack.push((e.path(), depth + 1));
            }
        }
    }
    out
}

pub fn group_name(root: &Path, project_dir: &Path) -> String {
    let r = root.to_string_lossy().trim_end_matches(['\\', '/']).to_string();
    let d = project_dir.to_string_lossy().to_string();
    let rel = d.get(r.len()..).unwrap_or("").trim_start_matches(['\\', '/']).to_string();
    let first = rel.split(['\\', '/']).next().unwrap_or("").to_string();
    let seg = if first.is_empty() || first == rel {
        root.file_name().map(|n| n.to_string_lossy().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| "PROJECT".into())
    } else {
        first
    };
    static SUFFIX: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\.projects?$").unwrap());
    SUFFIX.replace(&seg, "").to_uppercase()
}

static TEST_SDK: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)Microsoft\.NET\.Test\.Sdk|xunit|NUnit|MSTest").unwrap());
static OUTPUT_EXE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)<OutputType>\s*Exe\s*</OutputType>").unwrap());
static PORT_IN_URL: Lazy<Regex> = Lazy::new(|| Regex::new(r":(\d+)").unwrap());

pub fn parse_dotnet(csproj: &Path) -> Option<Discovered> {
    let content = std::fs::read_to_string(csproj).ok()?;
    if TEST_SDK.is_match(&content) {
        return None;
    }
    let low = content.to_lowercase();
    let is_web = low.contains("sdk=\"microsoft.net.sdk.web\"");
    let is_worker = low.contains("sdk=\"microsoft.net.sdk.worker\"");
    let is_exe = OUTPUT_EXE.is_match(&content);
    if !is_web && !is_worker && !is_exe {
        return None;
    }
    let dir = csproj.parent()?.to_path_buf();
    let name = csproj.file_stem()?.to_string_lossy().to_string();
    if is_web || is_worker {
        let mut port = 0u16;
        let (mut profile, mut base) = (String::new(), String::new());
        if let Ok(raw) = std::fs::read_to_string(dir.join("Properties").join("launchSettings.json")) {
            if let Ok(v) = serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}')) {
                let entries: Vec<(String, Value)> = v
                    .get("profiles")
                    .and_then(Value::as_object)
                    .map(|m| {
                        m.iter()
                            .filter(|(_, p)| p.get("commandName").and_then(Value::as_str) == Some("Project") && p.get("applicationUrl").and_then(Value::as_str).map(|u| !u.is_empty()).unwrap_or(false))
                            .map(|(k, p)| (k.clone(), p.clone()))
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some((k, p)) = entries.iter().find(|(k, _)| k == "https").or_else(|| entries.first()) {
                    profile = k.clone();
                    let urls: Vec<String> = p["applicationUrl"].as_str().unwrap_or("").split(';').map(|u| u.trim().to_string()).filter(|u| !u.is_empty()).collect();
                    base = urls.iter().find(|u| u.starts_with("https")).or_else(|| urls.first()).cloned().unwrap_or_default();
                    port = PORT_IN_URL.captures(&base).and_then(|c| c[1].parse().ok()).unwrap_or(0);
                }
            }
        }
        if port > 0 {
            let arg = if profile.chars().any(char::is_whitespace) { format!("\"{}\"", profile.replace('"', "\\\"")) } else { profile };
            return Some(Discovered {
                group: String::new(),
                kind: if name.to_lowercase().contains("bff") { "bff" } else { "backend" }.into(),
                name,
                port,
                url: format!("{}/swagger", base.trim_end_matches('/')),
                dir: dir.to_string_lossy().into(),
                start: format!("dotnet run --launch-profile {arg}"),
            });
        }
        if is_web && !is_exe {
            return None;
        }
    }
    Some(Discovered { group: String::new(), name, kind: "tool".into(), port: 0, url: String::new(), dir: dir.to_string_lossy().into(), start: "dotnet run".into() })
}

static BLOCK_COMMENT: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?s)/\*.*?\*/").unwrap());
static LINE_COMMENT: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?m)(^|[^:\\])//.*$").unwrap());
static SERVER_BLOCK: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?s)\bserver\s*:\s*\{(.*?)\}").unwrap());
static PREVIEW_BLOCK: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?s)\bpreview\s*:\s*\{.*?\}").unwrap());
static PORT: Lazy<Regex> = Lazy::new(|| Regex::new(r"\bport\s*:\s*(\d+)").unwrap());
static HTTPS: Lazy<Regex> = Lazy::new(|| Regex::new(r"mkcert|https\s*:\s*(true|\{)").unwrap());

pub fn parse_vite(package_json: &Path) -> Option<Discovered> {
    let dir = package_json.parent()?;
    let vite = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.file_name().to_string_lossy().to_string()).find(|f| f.to_lowercase().starts_with("vite.config."))?;
    let pkg: Value = serde_json::from_str(std::fs::read_to_string(package_json).ok()?.trim_start_matches('\u{feff}')).ok()?;
    pkg.pointer("/scripts/dev")?.as_str()?;
    let text = std::fs::read_to_string(dir.join(&vite)).ok()?;
    let stripped = LINE_COMMENT.replace_all(&BLOCK_COMMENT.replace_all(&text, ""), "$1").to_string();
    let port = SERVER_BLOCK
        .captures(&stripped)
        .and_then(|c| PORT.captures(&c[1]).and_then(|p| p[1].parse().ok()))
        .or_else(|| PORT.captures(&PREVIEW_BLOCK.replace_all(&stripped, "")).and_then(|p| p[1].parse().ok()))
        .unwrap_or(5173);
    let scheme = if HTTPS.is_match(&stripped) { "https" } else { "http" };
    Some(Discovered {
        group: String::new(),
        name: dir.file_name()?.to_string_lossy().into(),
        kind: "frontend".into(),
        port,
        url: format!("{scheme}://localhost:{port}"),
        dir: dir.to_string_lossy().into(),
        start: "npm run dev".into(),
    })
}

fn key(d: &str) -> String {
    d.trim_end_matches(['\\', '/']).to_lowercase()
}

/// Rescan roots: keep manual/IIS/outside-root apps, refresh discovered ones
/// (keeping their ids), never resurrect apps the user removed.
pub fn rescan(c: &mut Catalog, roots: &[String]) -> usize {
    let valid: Vec<String> = roots
        .iter()
        .map(|r| r.trim())
        .filter(|r| !r.is_empty() && Path::new(r).exists())
        .map(|r| mas_core::paths::dunce_canon(Path::new(r)).map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| r.to_string()).trim_end_matches(['\\', '/']).to_string())
        .collect();
    let existing: HashMap<String, AppConfig> = c.apps.iter().filter(|a| !a.dir.is_empty()).map(|a| (key(&a.dir), a.clone())).collect();
    let mut removed_dirs: HashSet<String> = c.removed.iter().filter(|r| !r.dir.is_empty()).map(|r| key(&r.dir)).collect();
    let inside = |d: &str| {
        let l = key(d);
        valid.iter().any(|r| {
            let rl = r.to_lowercase();
            l == rl || l.starts_with(&format!("{rl}\\")) || l.starts_with(&format!("{rl}/"))
        })
    };
    let keep: Vec<AppConfig> = c.apps.iter().filter(|a| a.manual || a.iis.is_some() || a.dir.is_empty() || !inside(&a.dir)).cloned().collect();
    for a in c.apps.iter().filter(|a| a.iis.is_some() && !a.dir.is_empty()) {
        removed_dirs.insert(key(&a.dir));
    }
    let mut taken: HashSet<String> = keep.iter().chain(&c.removed).map(|a| a.id.clone()).collect();
    let mut found: Vec<Discovered> = Vec::new();
    for root in &valid {
        for f in find_project_files(Path::new(root), 6) {
            let parsed = if f.extension().map(|e| e == "csproj").unwrap_or(false) { parse_dotnet(&f) } else { parse_vite(&f) };
            if let Some(mut p) = parsed {
                p.group = group_name(Path::new(root), Path::new(&p.dir));
                found.push(p);
            }
        }
    }
    found.sort_by(|a, b| a.group.cmp(&b.group).then(a.kind.cmp(&b.kind)).then(a.name.cmp(&b.name)));
    let mut seen: HashSet<String> = keep.iter().filter(|a| !a.dir.is_empty()).map(|a| key(&a.dir)).collect();
    let mut scanned = Vec::new();
    for p in found {
        let dk = key(&p.dir);
        if removed_dirs.contains(&dk) || !seen.insert(dk.clone()) {
            continue;
        }
        match existing.get(&dk).filter(|o| !taken.contains(&o.id)) {
            Some(old) => {
                taken.insert(old.id.clone());
                scanned.push(AppConfig { port: p.port, kind: p.kind, url: p.url, start: p.start, ..old.clone() });
            }
            None => {
                let id = generate_id(&p.name, &mut taken);
                scanned.push(AppConfig { id, group: p.group, name: p.name, kind: p.kind, port: p.port, url: p.url, dir: p.dir, start: p.start, ..Default::default() });
            }
        }
    }
    if !valid.is_empty() {
        c.scan_roots = valid;
    }
    let n = scanned.len();
    c.apps = keep.into_iter().chain(scanned).collect();
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_dotnet_and_vite() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("Shop.Project");
        let api = root.join("Api");
        std::fs::create_dir_all(api.join("Properties")).unwrap();
        std::fs::write(api.join("Shop.Api.csproj"), r#"<Project Sdk="Microsoft.NET.Sdk.Web"></Project>"#).unwrap();
        std::fs::write(
            api.join("Properties/launchSettings.json"),
            r#"{"profiles":{"http":{"commandName":"Project","applicationUrl":"http://localhost:5001"},"https":{"commandName":"Project","applicationUrl":"https://localhost:7001;http://localhost:5001"}}}"#,
        )
        .unwrap();
        let web = root.join("web");
        std::fs::create_dir_all(web.join("node_modules/x")).unwrap();
        std::fs::write(web.join("package.json"), r#"{"scripts":{"dev":"vite"}}"#).unwrap();
        std::fs::write(web.join("vite.config.ts"), "// port: 1\nexport default { preview: { port: 9 }, server: { port: 3000, https: true } }").unwrap();
        std::fs::write(web.join("node_modules/x/package.json"), "{}").unwrap();
        let tests_dir = root.join("Tests");
        std::fs::create_dir_all(&tests_dir).unwrap();
        std::fs::write(tests_dir.join("T.csproj"), r#"<Project><PackageReference Include="xunit"/></Project>"#).unwrap();

        let mut c = Catalog::default();
        let n = rescan(&mut c, &[root.to_string_lossy().to_string()]);
        assert_eq!(n, 2);
        let api_app = c.apps.iter().find(|a| a.kind == "backend").unwrap();
        assert_eq!((api_app.port, api_app.start.as_str(), api_app.group.as_str()), (7001, "dotnet run --launch-profile https", "SHOP"));
        let web_app = c.apps.iter().find(|a| a.kind == "frontend").unwrap();
        assert_eq!((web_app.port, web_app.url.as_str()), (3000, "https://localhost:3000"));
        // Rescan keeps ids and does not duplicate.
        let id = api_app.id.clone();
        rescan(&mut c, &[root.to_string_lossy().to_string()]);
        assert_eq!(c.apps.len(), 2);
        assert!(c.apps.iter().any(|a| a.id == id));
    }

    #[test]
    fn group_names() {
        assert_eq!(group_name(Path::new("C:/src"), Path::new("C:/src/Billing.Projects/Api")), "BILLING");
        assert_eq!(group_name(Path::new("C:/src/app"), Path::new("C:/src/app")), "APP");
    }
}
