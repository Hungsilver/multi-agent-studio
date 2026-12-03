//! Service contracts modules use to call each other without depending on each
//! other's crates. The providing module registers an implementation with
//! `ctx.provide::<dyn Trait>(...)`; consumers look it up with `ctx.get`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::Result;

// ---------------------------------------------------------------- terminals

#[derive(Debug, Clone, Default)]
pub struct TerminalSpec {
    pub id: Option<String>,
    pub cwd: PathBuf,
    pub title: String,
    /// `None` = interactive PowerShell.
    pub program: Option<String>,
    pub args: Vec<String>,
    /// Environment variables to remove (e.g. `ANTHROPIC_API_KEY` for account auth).
    pub env_unset: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PtyInfo {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub backend: String,
}

pub trait Terminals: Send + Sync {
    fn spawn(&self, spec: TerminalSpec) -> Result<PtyInfo>;
}

// ---------------------------------------------------------------- skills

#[derive(Debug, Clone)]
pub struct SkillInfo {
    pub id: String,
    pub name: String,
    pub body: String,
}

/// Skills visible from a workspace (governance module), used for AI prompts.
pub trait SkillsSource: Send + Sync {
    fn list(&self, workspace: &std::path::Path) -> Vec<SkillInfo>;
}

// ---------------------------------------------------------------- dialogs

/// Native file dialogs, provided by the shell (Tauri) or stubbed (dev server).
#[crate::async_trait]
pub trait Dialogs: Send + Sync {
    async fn save_file(&self, title: &str, default_name: &str, ext: &str) -> Option<PathBuf>;
    async fn open_file(&self, title: &str, ext: &str) -> Option<PathBuf>;
}

// ---------------------------------------------------------------- settings

/// Register (or touch) a workspace folder; returns `(id, normalized path)`.
#[crate::async_trait]
pub trait Workspaces: Send + Sync {
    async fn upsert(&self, path: &str) -> Result<(String, String)>;
}

/// Read access to app settings (JSON, see `studio::default_settings`).
#[crate::async_trait]
pub trait SettingsReader: Send + Sync {
    async fn settings(&self) -> Result<serde_json::Value>;
}
