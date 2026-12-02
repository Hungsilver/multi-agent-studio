//! Environment for child processes.
//!
//! A desktop app launched from the Start menu inherits a stale PATH (it does
//! not see tools installed after login, and fnm "multishell" dirs are
//! transient). We rebuild PATH from the registry plus well-known install dirs,
//! so `node`, `npm`, `claude`, `codex`, `agy`, `dotnet` resolve like they do in
//! a fresh terminal. Ported from the v1 `env-resolver.ts`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use once_cell::sync::OnceCell;
use parking_lot::Mutex;

static CACHED: OnceCell<Mutex<Option<Vec<String>>>> = OnceCell::new();

pub fn is_transient_fnm(dir: &str) -> bool {
    let d = dir.to_ascii_lowercase();
    d.contains("fnm_multishells\\") || d.contains("fnm_multishells/")
}

pub fn normalize_entry(p: &str) -> String {
    p.trim().trim_end_matches(['\\', '/']).to_string()
}

/// Expand `%VAR%` using the current process environment.
pub fn expand_env(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => {
                let name = &after[..end];
                match std::env::var(name).or_else(|_| std::env::var(name.to_uppercase())) {
                    Ok(v) if !name.is_empty() => out.push_str(&v),
                    _ => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn compare_semver_desc(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |s: &str| -> Vec<u64> {
        s.trim_start_matches(['v', 'V']).split('.').map(|n| n.parse().unwrap_or(0)).collect()
    };
    let (pa, pb) = (parse(a), parse(b));
    for i in 0..3 {
        let (x, y) = (pa.get(i).copied().unwrap_or(0), pb.get(i).copied().unwrap_or(0));
        if x != y {
            return y.cmp(&x);
        }
    }
    std::cmp::Ordering::Equal
}

fn env_dir(name: &str, fallback: impl FnOnce() -> PathBuf) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).unwrap_or_else(fallback)
}

fn home() -> PathBuf {
    env_dir("USERPROFILE", || PathBuf::from("."))
}

/// Node installations managed by fnm, newest first, alias `default` first.
pub fn fnm_node_dirs() -> Vec<PathBuf> {
    let home = home();
    let app_data = env_dir("APPDATA", || home.join("AppData").join("Roaming"));
    let local = env_dir("LOCALAPPDATA", || home.join("AppData").join("Local"));
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::var_os("FNM_DIR") {
        roots.push(PathBuf::from(d));
    }
    roots.extend([app_data.join("fnm"), local.join("fnm"), home.join(".fnm")]);

    let mut out: Vec<PathBuf> = Vec::new();
    let mut push = |p: PathBuf, out: &mut Vec<PathBuf>| {
        if p.exists() && !out.contains(&p) {
            out.push(p);
        }
    };
    for root in roots {
        let alias = root.join("aliases").join("default");
        if alias.exists() {
            push(std::fs::canonicalize(&alias).map(strip_unc).unwrap_or(alias), &mut out);
        }
        let versions = root.join("node-versions");
        if let Ok(rd) = std::fs::read_dir(&versions) {
            let mut names: Vec<String> = rd
                .flatten()
                .filter(|e| e.path().is_dir())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| !n.starts_with('.'))
                .collect();
            names.sort_by(|a, b| compare_semver_desc(a, b));
            for v in names {
                push(versions.join(v).join("installation"), &mut out);
            }
        }
    }
    out
}

fn strip_unc(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(r) if !r.starts_with("UNC\\") => PathBuf::from(r),
        _ => p,
    }
}

#[cfg(windows)]
fn registry_path(user: bool) -> String {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;
    let (hive, key) = if user {
        (RegKey::predef(HKEY_CURRENT_USER), "Environment")
    } else {
        (RegKey::predef(HKEY_LOCAL_MACHINE), r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment")
    };
    hive.open_subkey(key)
        .and_then(|k| k.get_value::<String, _>("Path"))
        .map(|v| expand_env(&v))
        .unwrap_or_default()
}

#[cfg(not(windows))]
fn registry_path(_user: bool) -> String {
    String::new()
}

/// Persistent bin dirs (cached): fnm node, agy, ~/.local/bin, npm global, registry PATHs, process PATH.
fn persistent_dirs(force: bool) -> Vec<String> {
    let cell = CACHED.get_or_init(|| Mutex::new(None));
    let mut guard = cell.lock();
    if !force {
        if let Some(v) = guard.as_ref() {
            return v.clone();
        }
    }
    let home = home();
    let app_data = env_dir("APPDATA", || home.join("AppData").join("Roaming"));
    let local = env_dir("LOCALAPPDATA", || home.join("AppData").join("Local"));
    let mut raw: Vec<String> = fnm_node_dirs().into_iter().map(|p| p.to_string_lossy().to_string()).collect();
    raw.push(local.join("agy").join("bin").to_string_lossy().to_string());
    raw.push(home.join(".local").join("bin").to_string_lossy().to_string());
    raw.push(app_data.join("npm").to_string_lossy().to_string());
    raw.push(home.join(".cargo").join("bin").to_string_lossy().to_string());
    raw.extend(registry_path(true).split(';').map(String::from));
    raw.extend(registry_path(false).split(';').map(String::from));
    raw.extend(std::env::var("PATH").unwrap_or_default().split(';').map(String::from));
    let v = dedupe(raw);
    *guard = Some(v.clone());
    v
}

fn dedupe(entries: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for e in entries {
        let clean = normalize_entry(&e);
        if clean.is_empty() || is_transient_fnm(&clean) {
            continue;
        }
        if seen.insert(clean.to_lowercase()) {
            out.push(clean);
        }
    }
    out
}

pub fn enriched_path() -> String {
    dedupe(persistent_dirs(false)).join(";")
}

/// Full environment for children: current env + enriched PATH + `NO_COLOR=1`,
/// minus `unset` vars and the fnm multishell marker.
pub fn enriched_env(unset: &[&str]) -> HashMap<String, String> {
    let mut env: HashMap<String, String> = std::env::vars().collect();
    for k in unset {
        env.retain(|key, _| !key.eq_ignore_ascii_case(k));
    }
    env.retain(|key, _| !key.eq_ignore_ascii_case("FNM_MULTISHELL_PATH"));
    let path = enriched_path();
    env.retain(|key, _| !key.eq_ignore_ascii_case("PATH"));
    env.insert("PATH".into(), path);
    env.insert("NO_COLOR".into(), "1".into());
    env
}

pub fn refresh() {
    persistent_dirs(true);
}

/// The deduplicated bin directories used to build PATH (fnm, agy, npm, registry, process).
pub fn bin_dirs() -> Vec<String> {
    persistent_dirs(false)
}

/// Find an executable on the enriched PATH, trying Windows extensions.
pub fn find_in_path(name: &str) -> Option<PathBuf> {
    let p = Path::new(name);
    if p.is_absolute() {
        return p.exists().then(|| p.to_path_buf());
    }
    let exts: Vec<String> = if cfg!(windows) && p.extension().is_none() {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .map(|e| e.to_lowercase())
            .collect()
    } else {
        vec![String::new()]
    };
    for dir in persistent_dirs(false) {
        for ext in &exts {
            let cand = Path::new(&dir).join(format!("{name}{ext}"));
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_fnm_and_normalize() {
        assert!(is_transient_fnm(r"C:\Users\x\AppData\Local\fnm_multishells\123\bin"));
        assert!(!is_transient_fnm(r"C:\Program Files\nodejs"));
        assert_eq!(normalize_entry(r" C:\tools\ "), r"C:\tools");
    }

    #[test]
    fn semver_sort() {
        let mut v = vec!["v18.1.0", "v20.11.1", "v20.2.0"];
        v.sort_by(|a, b| compare_semver_desc(a, b));
        assert_eq!(v, vec!["v20.11.1", "v20.2.0", "v18.1.0"]);
    }

    #[test]
    fn expand_env_vars() {
        std::env::set_var("MAS_TEST_X", "abc");
        assert_eq!(expand_env("%MAS_TEST_X%\\bin;%NOPE_MAS%"), "abc\\bin;%NOPE_MAS%");
    }

    #[test]
    fn dedupe_is_case_insensitive() {
        let v = dedupe(vec!["C:\\A".into(), "c:\\a\\".into(), "".into(), "C:\\B".into()]);
        assert_eq!(v, vec!["C:\\A".to_string(), "C:\\B".to_string()]);
    }

    #[test]
    fn env_has_path_and_no_color() {
        let env = enriched_env(&["MAS_SHOULD_GO"]);
        assert!(env.contains_key("PATH"));
        assert_eq!(env.get("NO_COLOR").map(String::as_str), Some("1"));
    }
}
