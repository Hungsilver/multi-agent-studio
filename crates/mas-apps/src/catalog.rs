//! Dev-app catalog. Stored as one JSON document in SQLite (atomic updates, no
//! "corrupt file silently resets the catalog" failure mode of v1's apps.json).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use mas_core::{fail, now_iso, AppError, Migration, Result, Storage};
use once_cell::sync::Lazy;
use regex::Regex;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MIGRATIONS: &[Migration] = &[Migration {
    id: "apps/001_init",
    sql: "CREATE TABLE apps_catalog (id INTEGER PRIMARY KEY CHECK (id = 1), json TEXT NOT NULL, updated_at TEXT NOT NULL);",
}];

pub const DEFAULT_RANGES: [(u16, u16); 2] = [(5000, 5099), (7000, 7199)];
static APP_ID: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[a-z0-9-]+$").unwrap());

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct AppConfig {
    pub id: String,
    pub group: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub port: u16,
    pub url: String,
    pub dir: String,
    pub start: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub manual: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iis: Option<String>,
    #[serde(default, skip_serializing_if = "is_false", rename = "autoRestart")]
    pub auto_restart: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub name: String,
    pub ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub scan_ranges: Vec<(u16, u16)>,
    pub scan_roots: Vec<String>,
    pub apps: Vec<AppConfig>,
    pub removed: Vec<AppConfig>,
    pub profiles: Vec<Profile>,
    pub show_stats: bool,
}

impl Default for Catalog {
    fn default() -> Self {
        Self { scan_ranges: DEFAULT_RANGES.to_vec(), scan_roots: vec![], apps: vec![], removed: vec![], profiles: vec![], show_stats: false }
    }
}

pub fn valid_id(id: &str) -> Result<String> {
    let t = id.trim();
    if !APP_ID.is_match(t) {
        fail!("INVALID_INPUT", "ID ứng dụng không hợp lệ: \"{id}\"");
    }
    Ok(t.into())
}

pub fn generate_id(name: &str, taken: &mut HashSet<String>) -> String {
    let mut base = String::new();
    let mut dash = false;
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            base.push(c);
            dash = false;
        } else if !dash {
            base.push('-');
            dash = true;
        }
    }
    let mut base = base.trim_matches('-').to_string();
    if base.is_empty() {
        base = "app".into();
    }
    let mut id = base.clone();
    let mut n = 2;
    while taken.contains(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    taken.insert(id.clone());
    id
}

fn s(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(x)) => x.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// Lenient normalisation from loose JSON (imports, UI patches, legacy files).
pub fn normalize_app(raw: &Value, fallback_id: &str) -> AppConfig {
    let kind = s(raw.get("type")).to_lowercase();
    let kind = if ["backend", "bff", "frontend", "tool"].contains(&kind.as_str()) { kind } else { "backend".into() };
    let port = raw.get("port").and_then(|p| p.as_f64().or_else(|| p.as_str().and_then(|x| x.parse().ok()))).map(|p| p.round().clamp(0.0, 65535.0) as u16).unwrap_or(0);
    let id = Some(s(raw.get("id"))).filter(|x| !x.is_empty()).unwrap_or_else(|| fallback_id.into());
    let group = Some(s(raw.get("group"))).filter(|x| !x.is_empty()).unwrap_or_else(|| "PROJECT".into());
    let name = [s(raw.get("name")), s(raw.get("id"))].into_iter().find(|x| !x.is_empty()).unwrap_or_else(|| "Unnamed App".into());
    let truthy = |k: &str| raw.get(k).map(|v| v.as_bool().unwrap_or(!v.is_null() && v != &Value::from(0) && v != &Value::from(""))).unwrap_or(false);
    AppConfig {
        id,
        group,
        name,
        kind,
        port,
        url: s(raw.get("url")),
        dir: s(raw.get("dir")),
        start: s(raw.get("start")),
        manual: truthy("manual"),
        iis: Some(s(raw.get("iis"))).filter(|x| !x.is_empty()),
        auto_restart: truthy("autoRestart"),
    }
}

fn normalize_ranges(raw: Option<&Value>) -> Vec<(u16, u16)> {
    let mut out = Vec::new();
    for r in raw.and_then(Value::as_array).cloned().unwrap_or_default() {
        let Some(a) = r.as_array() else { continue };
        let (lo, hi) = (a.first().and_then(Value::as_i64), a.get(1).and_then(Value::as_i64));
        if let (Some(lo), Some(hi)) = (lo, hi) {
            if lo > 0 && hi >= lo && hi <= 65535 {
                out.push((lo as u16, hi as u16));
            }
        }
    }
    if out.is_empty() {
        DEFAULT_RANGES.to_vec()
    } else {
        out
    }
}

pub fn normalize_catalog(raw: &Value) -> Catalog {
    let arr = |a: &str, b: &str| raw.get(a).or_else(|| raw.get(b)).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut roots: Vec<String> = Vec::new();
    for r in raw.get("scanRoots").and_then(Value::as_array).cloned().unwrap_or_default() {
        let r = s(Some(&r));
        if !r.is_empty() && !roots.contains(&r) {
            roots.push(r);
        }
    }
    let apps = arr("apps", "Apps").iter().filter(|x| x.is_object()).enumerate().map(|(i, x)| normalize_app(x, &format!("app-{}", i + 1))).collect();
    let removed = arr("removed", "Removed").iter().filter(|x| x.is_object()).enumerate().map(|(i, x)| normalize_app(x, &format!("removed-{}", i + 1))).collect();
    let profiles = arr("profiles", "Profiles")
        .iter()
        .filter_map(|p| {
            let name = s(p.get("name"));
            (!name.is_empty()).then(|| Profile {
                name,
                ids: p.get("ids").and_then(Value::as_array).map(|a| a.iter().map(|x| s(Some(x))).filter(|x| !x.is_empty()).collect()).unwrap_or_default(),
            })
        })
        .collect();
    Catalog {
        scan_ranges: normalize_ranges(raw.get("scanRanges").or_else(|| raw.get("Ranges"))),
        scan_roots: roots,
        apps,
        removed,
        profiles,
        show_stats: raw.get("showStats").and_then(Value::as_bool).unwrap_or(false),
    }
}

#[derive(Clone)]
pub struct CatalogStore {
    db: Storage,
    lock: std::sync::Arc<tokio::sync::Mutex<()>>,
}

impl CatalogStore {
    pub fn new(db: Storage) -> Self {
        Self { db, lock: Default::default() }
    }

    pub async fn read(&self) -> Result<Catalog> {
        let raw: Option<String> = self.db.run(|c| Ok(c.query_row("SELECT json FROM apps_catalog WHERE id=1", [], |r| r.get(0)).optional()?)).await?;
        Ok(match raw {
            Some(j) => serde_json::from_str::<Value>(&j).map(|v| normalize_catalog(&v)).unwrap_or_else(|e| {
                tracing::error!("apps catalog unreadable, keeping it untouched: {e}");
                Catalog::default()
            }),
            None => Catalog::default(),
        })
    }

    async fn write(&self, c: &Catalog) -> Result<Catalog> {
        let normalized = normalize_catalog(&serde_json::to_value(c)?);
        let json = serde_json::to_string(&normalized)?;
        let now = now_iso();
        self.db
            .run(move |c| {
                c.execute(
                    "INSERT INTO apps_catalog (id, json, updated_at) VALUES (1, ?1, ?2) ON CONFLICT(id) DO UPDATE SET json=excluded.json, updated_at=excluded.updated_at",
                    [json, now],
                )?;
                Ok(())
            })
            .await?;
        Ok(normalized)
    }

    /// Serialized read-modify-write.
    pub async fn update<T>(&self, f: impl FnOnce(&mut Catalog) -> Result<T>) -> Result<(T, Catalog)> {
        let _g = self.lock.lock().await;
        let mut c = self.read().await?;
        let out = f(&mut c)?;
        let saved = self.write(&c).await?;
        Ok((out, saved))
    }

    pub async fn update_config(&self, patch: Value) -> Result<Catalog> {
        Ok(self
            .update(|c| {
                if let Some(r) = patch.get("scanRanges") {
                    c.scan_ranges = normalize_ranges(Some(r));
                }
                if let Some(r) = patch.get("scanRoots").and_then(Value::as_array) {
                    c.scan_roots = r.iter().map(|x| s(Some(x))).filter(|x| !x.is_empty()).collect();
                }
                if let Some(b) = patch.get("showStats").and_then(Value::as_bool) {
                    c.show_stats = b;
                }
                Ok(())
            })
            .await?
            .1)
    }

    pub async fn add_manual(&self, input: Value) -> Result<AppConfig> {
        Ok(self
            .update(|c| {
                let mut taken: HashSet<String> = c.apps.iter().chain(&c.removed).map(|a| a.id.clone()).collect();
                let req = s(input.get("id"));
                let id = if !req.is_empty() && !taken.contains(&req) && APP_ID.is_match(&req) {
                    taken.insert(req.clone());
                    req
                } else {
                    generate_id(&s(input.get("name")), &mut taken)
                };
                let mut v = input.clone();
                v["id"] = Value::from(id.clone());
                v["manual"] = Value::from(true);
                let entry = normalize_app(&v, &id);
                c.apps.push(entry.clone());
                Ok(entry)
            })
            .await?
            .0)
    }

    pub async fn update_app(&self, id: &str, patch: Value) -> Result<AppConfig> {
        let id = valid_id(id)?;
        Ok(self
            .update(|c| {
                let Some(i) = c.apps.iter().position(|a| a.id == id) else { fail!("NOT_FOUND", "Không tìm thấy ứng dụng \"{id}\"") };
                let mut merged = serde_json::to_value(&c.apps[i])?;
                if let (Value::Object(m), Value::Object(p)) = (&mut merged, patch.clone()) {
                    m.extend(p);
                }
                merged["id"] = Value::from(id.clone());
                c.apps[i] = normalize_app(&merged, &id);
                Ok(c.apps[i].clone())
            })
            .await?
            .0)
    }

    pub async fn remove(&self, ids: &[String], log_dir: &Path) -> Result<(Vec<AppConfig>, Catalog)> {
        let set: HashSet<&str> = ids.iter().map(|x| x.trim()).filter(|x| !x.is_empty()).collect();
        self.update(|c| {
            let out: Vec<AppConfig> = c.apps.iter().filter(|a| set.contains(a.id.as_str())).cloned().collect();
            if out.is_empty() {
                fail!("NOT_FOUND", "Không có app nào trong danh mục để gỡ.");
            }
            for a in &out {
                let _ = std::fs::remove_file(log_dir.join(format!("{}.pid", a.id)));
            }
            let existing: HashSet<String> = c.removed.iter().map(|r| r.id.clone()).collect();
            c.apps.retain(|a| !set.contains(a.id.as_str()));
            c.removed.extend(out.iter().filter(|a| !existing.contains(&a.id)).cloned());
            Ok(out)
        })
        .await
    }

    pub async fn restore(&self, ids: &[String]) -> Result<Value> {
        let set: HashSet<&str> = ids.iter().map(|x| x.trim()).collect();
        let ((count, conflicts), cfg) = self
            .update(|c| {
                let taken: HashSet<String> = c.apps.iter().map(|a| a.id.clone()).collect();
                let matching: Vec<AppConfig> = c.removed.iter().filter(|a| set.contains(a.id.as_str())).cloned().collect();
                let (ok, conf): (Vec<_>, Vec<_>) = matching.into_iter().partition(|a| !taken.contains(&a.id));
                let ok_ids: HashSet<String> = ok.iter().map(|a| a.id.clone()).collect();
                c.removed.retain(|a| !ok_ids.contains(&a.id));
                let n = ok.len();
                c.apps.extend(ok);
                Ok((n, conf.into_iter().map(|a| serde_json::json!({ "id": a.id, "name": a.name })).collect::<Vec<_>>()))
            })
            .await?;
        Ok(serde_json::json!({ "restoredCount": count, "conflicts": conflicts, "config": cfg }))
    }

    pub async fn set_auto_restart(&self, ids: &[String], on: bool) -> Result<Catalog> {
        Ok(self
            .update(|c| {
                for a in c.apps.iter_mut().filter(|a| ids.contains(&a.id)) {
                    a.auto_restart = on;
                }
                Ok(())
            })
            .await?
            .1)
    }

    pub async fn save_profile(&self, name: &str, ids: &[String]) -> Result<Catalog> {
        let n = name.trim().to_string();
        if n.is_empty() {
            fail!("INVALID_INPUT", "Tên bộ app không được để trống.");
        }
        let mut clean: Vec<String> = Vec::new();
        for i in ids.iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()) {
            if !clean.contains(&i) {
                clean.push(i);
            }
        }
        Ok(self
            .update(|c| {
                c.profiles.retain(|p| p.name != n);
                c.profiles.push(Profile { name: n.clone(), ids: clean });
                Ok(())
            })
            .await?
            .1)
    }

    pub async fn remove_profile(&self, name: &str) -> Result<Catalog> {
        Ok(self
            .update(|c| {
                c.profiles.retain(|p| p.name != name);
                Ok(())
            })
            .await?
            .1)
    }

    pub async fn export_to(&self, path: &Path) -> Result<String> {
        let c = self.read().await?;
        let apps: Vec<Value> = c
            .apps
            .iter()
            .map(|a| {
                let mut v = serde_json::to_value(a).unwrap_or_default();
                if let Value::Object(m) = &mut v {
                    m.remove("autoRestart");
                }
                v
            })
            .collect();
        let payload = serde_json::json!({
            "format": "multi-agent-studio-apps", "version": "2.0.0", "exportedAt": now_iso(),
            "scanRoots": c.scan_roots, "scanRanges": c.scan_ranges, "apps": apps, "profiles": c.profiles
        });
        std::fs::write(path, serde_json::to_string_pretty(&payload)?)?;
        Ok(format!("Đã xuất {} app, {} bộ ra {}", c.apps.len(), c.profiles.len(), path.display()))
    }

    pub async fn import_from(&self, path: &Path) -> Result<Value> {
        let raw = std::fs::read_to_string(path)?;
        let parsed: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}')).map_err(|_| AppError::invalid("File không đúng định dạng danh mục app."))?;
        let Some(apps) = parsed.get("apps").and_then(Value::as_array).cloned() else {
            fail!("INVALID_INPUT", "File không đúng định dạng danh mục app.");
        };
        let old_roots: Vec<String> = parsed.get("scanRoots").and_then(Value::as_array).map(|a| a.iter().map(|x| s(Some(x))).filter(|x| !x.is_empty()).collect()).unwrap_or_default();
        let ((added, profiles_added, dups, missing), cfg) = self
            .update(|c| {
                let new_roots: Vec<String> = c.scan_roots.iter().filter(|r| Path::new(r).exists()).cloned().collect();
                let key = |d: &str| d.trim_end_matches(['\\', '/']).to_lowercase();
                let mut have: std::collections::HashMap<String, String> = std::collections::HashMap::new();
                let mut taken: HashSet<String> = c.removed.iter().map(|r| r.id.clone()).collect();
                for a in &c.apps {
                    taken.insert(a.id.clone());
                    if !a.dir.is_empty() {
                        have.insert(key(&a.dir), a.id.clone());
                    }
                }
                let mut id_map: std::collections::HashMap<String, String> = Default::default();
                let (mut added, mut dups, mut missing) = (0, 0, 0);
                for raw_app in &apps {
                    let raw_id = s(raw_app.get("id"));
                    let dir = resolve_imported_dir(&s(raw_app.get("dir")), &old_roots, &new_roots);
                    let dk = key(&dir);
                    if !dk.is_empty() {
                        if let Some(existing) = have.get(&dk) {
                            if !raw_id.is_empty() {
                                id_map.insert(raw_id.clone(), existing.clone());
                            }
                            dups += 1;
                            continue;
                        }
                    }
                    let next = if !raw_id.is_empty() && !taken.contains(&raw_id) && APP_ID.is_match(&raw_id) {
                        taken.insert(raw_id.clone());
                        raw_id.clone()
                    } else {
                        generate_id(&Some(s(raw_app.get("name"))).filter(|x| !x.is_empty()).unwrap_or_else(|| "app".into()), &mut taken)
                    };
                    if !raw_id.is_empty() {
                        id_map.insert(raw_id, next.clone());
                    }
                    if !dir.is_empty() && !Path::new(&dir).exists() {
                        missing += 1;
                    }
                    let mut v = raw_app.clone();
                    v["id"] = Value::from(next.clone());
                    v["dir"] = Value::from(dir.clone());
                    v["manual"] = Value::from(true);
                    c.apps.push(normalize_app(&v, &next));
                    if !dk.is_empty() {
                        have.insert(dk, next);
                    }
                    added += 1;
                }
                let names: HashSet<String> = c.profiles.iter().map(|p| p.name.clone()).collect();
                let mut padded = 0;
                for p in parsed.get("profiles").and_then(Value::as_array).cloned().unwrap_or_default() {
                    let name = s(p.get("name"));
                    if name.is_empty() || names.contains(&name) {
                        continue;
                    }
                    let ids = p
                        .get("ids")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().map(|x| s(Some(x))).map(|o| id_map.get(&o).cloned().unwrap_or(o)).filter(|i| taken.contains(i)).collect())
                        .unwrap_or_default();
                    c.profiles.push(Profile { name, ids });
                    padded += 1;
                }
                Ok((added, padded, dups, missing))
            })
            .await?;
        Ok(serde_json::json!({ "addedApps": added, "addedProfiles": profiles_added, "duplicates": dups, "missingDirs": missing, "config": cfg }))
    }
}

/// Re-map a project folder from another machine: same tail under one of our scan roots.
pub fn resolve_imported_dir(dir: &str, old_roots: &[String], new_roots: &[String]) -> String {
    if dir.is_empty() || Path::new(dir).exists() {
        return dir.into();
    }
    let norm = dir.trim_end_matches('/');
    for old in old_roots {
        let o = old.trim_end_matches(['\\', '/']);
        let low = norm.to_lowercase();
        let ol = o.to_lowercase();
        if low.starts_with(&format!("{ol}\\")) || low.starts_with(&format!("{ol}/")) {
            let tail = &norm[o.len()..];
            for nr in new_roots {
                let cand = format!("{}{tail}", nr.trim_end_matches(['\\', '/']));
                if Path::new(&cand).exists() {
                    return cand;
                }
            }
        }
    }
    let segs: Vec<&str> = norm.trim_end_matches(['\\', '/']).split(['\\', '/']).collect();
    let max = 6.min(segs.len().saturating_sub(1));
    for k in (2..=max).rev() {
        let tail: PathBuf = segs[segs.len() - k..].iter().collect();
        for nr in new_roots {
            let cand = Path::new(nr).join(&tail);
            if cand.exists() {
                return cand.to_string_lossy().into();
            }
        }
    }
    dir.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn store() -> CatalogStore {
        let db = Storage::in_memory().unwrap();
        db.migrate(MIGRATIONS).unwrap();
        CatalogStore::new(db)
    }

    #[test]
    fn normalization_and_ids() {
        let a = normalize_app(&serde_json::json!({"name": " Api ", "type": "weird", "port": "70000", "manual": 1}), "x");
        assert_eq!((a.id.as_str(), a.name.as_str(), a.kind.as_str(), a.port, a.manual), ("x", "Api", "backend", 65535, true));
        let mut taken = HashSet::from(["my-app".to_string()]);
        assert_eq!(generate_id("My App!", &mut taken), "my-app-2");
        assert!(valid_id("ok-1").is_ok() && valid_id("../x").is_err());
        let c = normalize_catalog(&serde_json::json!({"Apps": [{"id": "a"}], "scanRanges": [[0, 1]]}));
        assert_eq!(c.apps.len(), 1);
        assert_eq!(c.scan_ranges, DEFAULT_RANGES.to_vec());
    }

    #[tokio::test]
    async fn crud_profiles_and_restore() {
        let s = store().await;
        let a = s.add_manual(serde_json::json!({"name": "Web", "type": "frontend", "port": 5173, "dir": "C:/w", "start": "npm run dev"})).await.unwrap();
        assert_eq!(a.id, "web");
        assert!(a.manual);
        let u = s.update_app("web", serde_json::json!({"port": 5174})).await.unwrap();
        assert_eq!(u.port, 5174);
        s.save_profile("dev", &["web".into(), "web".into()]).await.unwrap();
        assert_eq!(s.read().await.unwrap().profiles[0].ids, vec!["web"]);
        let d = tempfile::tempdir().unwrap();
        s.remove(&["web".into()], d.path()).await.unwrap();
        assert!(s.read().await.unwrap().apps.is_empty());
        let r = s.restore(&["web".into()]).await.unwrap();
        assert_eq!(r["restoredCount"], 1);
        let c = s.set_auto_restart(&["web".into()], true).await.unwrap();
        assert!(c.apps[0].auto_restart);
    }

    #[tokio::test]
    async fn export_import_roundtrip() {
        let s = store().await;
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("proj")).unwrap();
        s.add_manual(serde_json::json!({"name": "Api", "dir": d.path().join("proj").to_string_lossy()})).await.unwrap();
        s.save_profile("all", &["api".into()]).await.unwrap();
        let f = d.path().join("x.json");
        s.export_to(&f).await.unwrap();
        let other = store().await;
        let r = other.import_from(&f).await.unwrap();
        assert_eq!((r["addedApps"].as_i64(), r["addedProfiles"].as_i64(), r["missingDirs"].as_i64()), (Some(1), Some(1), Some(0)));
        let again = other.import_from(&f).await.unwrap();
        assert_eq!(again["duplicates"], 1);
    }
}
