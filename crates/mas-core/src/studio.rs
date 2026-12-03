//! Built-in module: application settings and the workspace list.

use std::path::Path;
use std::sync::Arc;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::error::{AppError, Result};
use crate::module::{Ctx, Module};
use crate::router::Router;
use crate::storage::Migration;
use crate::{now_iso, route};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceRecord {
    pub id: String,
    pub path: String,
    pub name: String,
    pub last_opened_at: String,
}

pub fn default_settings() -> Value {
    json!({
        "theme": "dark",
        "accent": "indigo",
        "defaultProvider": "claude",
        "defaultMode": "edit",
        "claudeAuthMode": "env",
        "notifications": true,
        "autoCompactEnabled": true,
        "autoCompactThreshold": 80,
        "cliOverrides": {}
    })
}

const MIGRATIONS: &[Migration] = &[Migration {
    id: "studio/001_init",
    sql: "
        CREATE TABLE app_settings (
            key TEXT PRIMARY KEY,
            value_json TEXT NOT NULL
        );
        CREATE TABLE workspaces (
            id TEXT PRIMARY KEY,
            path TEXT NOT NULL,
            name TEXT NOT NULL,
            last_opened_at TEXT NOT NULL
        );
        CREATE UNIQUE INDEX workspaces_path_ci ON workspaces(lower(path));
    ",
}];

pub struct StudioModule {
    ctx: Arc<Ctx>,
}

impl StudioModule {
    /// Also registers itself as the `SettingsReader` service.
    pub fn new(ctx: Arc<Ctx>) -> Arc<Self> {
        let m = Arc::new(Self { ctx: ctx.clone() });
        ctx.provide::<dyn crate::contracts::SettingsReader>(m.clone());
        ctx.provide::<dyn crate::contracts::Workspaces>(m.clone());
        m
    }

    pub async fn settings(&self) -> Result<Value> {
        self.ctx
            .storage
            .run(|c| {
                let raw: Option<String> = c
                    .query_row("SELECT value_json FROM app_settings WHERE key='settings'", [], |r| r.get(0))
                    .optional()?;
                let mut base = default_settings();
                if let Some(Value::Object(saved)) = raw.and_then(|s| serde_json::from_str(&s).ok()) {
                    merge_shallow(&mut base, saved);
                }
                Ok(base)
            })
            .await
    }

    /// Shallow merge, except `cliOverrides` which merges per provider (as before).
    pub async fn update_settings(&self, patch: Value) -> Result<Value> {
        let Value::Object(patch) = patch else {
            return Err(AppError::invalid("Cài đặt phải là một object"));
        };
        let mut next = self.settings().await?;
        let overrides = patch.get("cliOverrides").cloned();
        merge_shallow(&mut next, patch);
        if let (Some(Value::Object(o)), Some(Value::Object(prev))) =
            (overrides, self.settings().await?.get("cliOverrides").cloned())
        {
            let mut merged = prev;
            merged.extend(o);
            next["cliOverrides"] = Value::Object(merged);
        }
        let raw = serde_json::to_string(&next)?;
        self.ctx
            .storage
            .run(move |c| {
                c.execute(
                    "INSERT INTO app_settings(key, value_json) VALUES ('settings', ?1)
                     ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
                    [raw],
                )?;
                Ok(())
            })
            .await?;
        Ok(next)
    }

    pub async fn list_workspaces(&self) -> Result<Vec<WorkspaceRecord>> {
        self.ctx
            .storage
            .run(|c| {
                let mut st = c.prepare(
                    "SELECT id, path, name, last_opened_at FROM workspaces ORDER BY last_opened_at DESC",
                )?;
                let rows = st
                    .query_map([], |r| {
                        Ok(WorkspaceRecord { id: r.get(0)?, path: r.get(1)?, name: r.get(2)?, last_opened_at: r.get(3)? })
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .await
    }

    pub async fn add_workspace(&self, folder: String) -> Result<WorkspaceRecord> {
        let p = Path::new(folder.trim());
        if !p.is_dir() {
            return Err(AppError::not_found(format!("Thư mục không tồn tại: {folder}")));
        }
        let normalized = crate::paths::dunce_canon(p).unwrap_or_else(|_| p.to_path_buf());
        let path = normalized.to_string_lossy().to_string();
        let name = normalized
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| path.clone());
        let now = now_iso();
        self.ctx
            .storage
            .tx(move |t| {
                let existing: Option<(String, String, String)> = t
                    .query_row(
                        "SELECT id, path, name FROM workspaces WHERE lower(path) = lower(?1)",
                        [&path],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()?;
                if let Some((id, path, name)) = existing {
                    t.execute("UPDATE workspaces SET last_opened_at=?1 WHERE id=?2", params![now, id])?;
                    return Ok(WorkspaceRecord { id, path, name, last_opened_at: now });
                }
                let rec = WorkspaceRecord { id: crate::new_id(), path, name, last_opened_at: now };
                t.execute(
                    "INSERT INTO workspaces(id, path, name, last_opened_at) VALUES (?1,?2,?3,?4)",
                    params![rec.id, rec.path, rec.name, rec.last_opened_at],
                )?;
                Ok(rec)
            })
            .await
    }

    pub async fn remove_workspace(&self, id: String) -> Result<()> {
        self.ctx
            .storage
            .run(move |c| {
                c.execute("DELETE FROM workspaces WHERE id=?1", [id])?;
                Ok(())
            })
            .await
    }

    /// True when `p` is inside a registered workspace. Used as a path allowlist.
    pub async fn is_inside_workspace(&self, p: &Path) -> Result<bool> {
        let roots = self.list_workspaces().await?;
        Ok(roots.iter().any(|w| crate::paths::resolve_within(Path::new(&w.path), &p.to_string_lossy()).is_ok()))
    }
}

#[crate::async_trait]
impl crate::contracts::SettingsReader for StudioModule {
    async fn settings(&self) -> Result<Value> {
        StudioModule::settings(self).await
    }
}

#[crate::async_trait]
impl crate::contracts::Workspaces for StudioModule {
    async fn upsert(&self, path: &str) -> Result<(String, String)> {
        let w = self.add_workspace(path.to_string()).await?;
        Ok((w.id, w.path))
    }
}

fn merge_shallow(base: &mut Value, patch: Map<String, Value>) {
    if let Value::Object(b) = base {
        for (k, v) in patch {
            b.insert(k, v);
        }
    }
}

impl Module for StudioModule {
    fn id(&self) -> &'static str {
        "studio"
    }
    fn migrations(&self) -> &'static [Migration] {
        MIGRATIONS
    }
    fn routes(self: Arc<Self>, r: &mut Router) {
        route!(r, self, "getSettings", |s, _a| s.settings().await);
        route!(r, self, "updateSettings", |s, a| s.update_settings(a.get(0)?).await);
        route!(r, self, "listWorkspaces", |s, _a| s.list_workspaces().await);
        route!(r, self, "addWorkspace", |s, a| s.add_workspace(a.get(0)?).await);
        route!(r, self, "removeWorkspace", |s, a| s.remove_workspace(a.get(0)?).await);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn setup() -> Arc<StudioModule> {
        let ctx = Ctx::for_tests();
        ctx.storage.migrate(MIGRATIONS).unwrap();
        StudioModule::new(ctx)
    }

    #[tokio::test]
    async fn settings_merge_and_persist() {
        let m = setup().await;
        assert_eq!(m.settings().await.unwrap()["theme"], "dark");
        m.update_settings(json!({"theme": "light", "cliOverrides": {"claude": "C:/x"}})).await.unwrap();
        let s = m.update_settings(json!({"cliOverrides": {"codex": "C:/y"}})).await.unwrap();
        assert_eq!(s["theme"], "light");
        assert_eq!(s["cliOverrides"]["claude"], "C:/x");
        assert_eq!(s["cliOverrides"]["codex"], "C:/y");
        assert_eq!(m.settings().await.unwrap(), s);
        assert!(m.update_settings(json!(5)).await.is_err());
    }

    #[tokio::test]
    async fn workspaces_upsert_case_insensitively() {
        let m = setup().await;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().to_string_lossy().to_string();
        let a = m.add_workspace(p.clone()).await.unwrap();
        let b = m.add_workspace(if cfg!(windows) { p.to_uppercase() } else { p.clone() }).await.unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(m.list_workspaces().await.unwrap().len(), 1);
        assert!(m.is_inside_workspace(&dir.path().join("sub/file.txt")).await.unwrap());
        assert!(m.add_workspace("Z:/definitely/missing".into()).await.is_err());
        m.remove_workspace(a.id).await.unwrap();
        assert!(m.list_workspaces().await.unwrap().is_empty());
    }
}
