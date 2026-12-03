//! Governance module: skills, rule files, MCP servers and prompt templates.
//! Port of v1 `governance-service.ts`, with writes restricted to known
//! skill/rule locations instead of any path the UI sends.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use mas_core::contracts::{SkillInfo, SkillsSource};
use mas_core::{fail, route, Ctx, Migration, Module, Result, Router};
use once_cell::sync::Lazy;
use regex::Regex;
use rusqlite::params;
use serde::{Deserialize, Serialize};

const BUNDLED: &[(&str, &str)] = &[("ponytail", include_str!("../assets/ponytail.SKILL.md"))];
const RULE_NAMES: &[&str] = &["AGENTS.md", "CLAUDE.md", "GEMINI.md", ".cursorrules"];

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SkillItem {
    pub id: String,
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    pub body: String,
    pub raw_content: String,
    pub file_path: String,
    pub scope: String,
    pub source: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleFile {
    pub id: String,
    pub name: String,
    pub file_path: String,
    pub scope: String,
    pub exists: bool,
    pub content: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServer {
    pub name: String,
    pub source: String,
    pub transport: String,
    pub command_or_url: String,
    pub args: Vec<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PromptTemplate {
    #[serde(default)]
    pub id: String,
    pub slash_cmd: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub body: String,
    #[serde(default = "global")]
    pub scope: String,
}

fn global() -> String {
    "global".into()
}

pub struct Frontmatter {
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    pub body: String,
}

static FM: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?s)^---\n(.*?)\n---\n?(.*)$").unwrap());
static KV: Lazy<Regex> = Lazy::new(|| Regex::new(r"^([A-Za-z0-9_-]+)\s*:\s*(.*)$").unwrap());
static BLOCK: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[>|][+-]?$").unwrap());

fn unquote(s: &str) -> String {
    s.trim_start_matches(['"', '\'']).trim_end_matches(['"', '\'']).to_string()
}

/// Minimal YAML frontmatter reader: name, description (incl. folded `>`/`|` blocks), tags.
pub fn parse_frontmatter(raw: &str) -> Frontmatter {
    let n = raw.replace("\r\n", "\n");
    let Some(m) = FM.captures(&n) else {
        return Frontmatter { name: String::new(), description: String::new(), tags: vec![], body: n.trim().into() };
    };
    let lines: Vec<&str> = m[1].split('\n').collect();
    let (mut name, mut description, mut tags) = (String::new(), String::new(), Vec::new());
    let mut i = 0;
    while i < lines.len() {
        let Some(kv) = KV.captures(lines[i]) else {
            i += 1;
            continue;
        };
        let key = kv[1].to_lowercase();
        let mut val = kv[2].trim().to_string();
        if BLOCK.is_match(&val) {
            let folded = val.starts_with('>');
            let mut block = Vec::new();
            while i + 1 < lines.len() && (lines[i + 1].starts_with(char::is_whitespace) && !lines[i + 1].trim().is_empty() || lines[i + 1].trim().is_empty()) {
                i += 1;
                if lines[i].trim().is_empty() && i + 1 < lines.len() && !lines[i + 1].starts_with(char::is_whitespace) {
                    break;
                }
                block.push(lines[i].trim());
            }
            val = block.into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join(if folded { " " } else { "\n" });
        }
        let v = unquote(&val);
        match key.as_str() {
            "name" => name = v,
            "description" => description = v,
            "tags" => tags = v.trim_start_matches('[').trim_end_matches(']').split(',').map(|t| unquote(t.trim())).filter(|t| !t.is_empty()).collect(),
            _ => {}
        }
        i += 1;
    }
    Frontmatter { name, description, tags, body: m[2].trim().into() }
}

fn serialize_skill(name: &str, description: &str, tags: &[String], body: &str) -> String {
    let tags_line = if tags.is_empty() { String::new() } else { format!("\ntags: [{}]", tags.join(", ")) };
    format!("---\nname: {name}\ndescription: {description}{tags_line}\n---\n\n{}\n", body.trim())
}

fn slugify(t: &str) -> String {
    let mut s = String::new();
    for c in t.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            s.push(c);
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        format!("skill-{}", chrono::Utc::now().timestamp_millis())
    } else {
        s
    }
}

fn mtime(p: &Path) -> Option<String> {
    let t = std::fs::metadata(p).and_then(|m| m.modified()).ok()?;
    Some(chrono::DateTime::<chrono::Utc>::from(t).format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
}

fn scan_root(dir: &Path, scope: &str, source: &str) -> Vec<SkillItem> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut out = Vec::new();
    for e in rd.flatten().filter(|e| e.path().is_dir()) {
        let f = e.path().join("SKILL.md");
        let Ok(raw) = std::fs::read_to_string(&f) else { continue };
        let p = parse_frontmatter(&raw);
        let name = if p.name.is_empty() { e.file_name().to_string_lossy().to_string() } else { p.name };
        out.push(SkillItem {
            id: format!("{scope}:{source}:{name}"),
            name,
            description: if p.description.is_empty() { "Chưa có mô tả".into() } else { p.description },
            tags: p.tags,
            body: p.body,
            raw_content: raw,
            file_path: f.to_string_lossy().into(),
            scope: scope.into(),
            source: source.into(),
            updated_at: mtime(&f).unwrap_or_default(),
        });
    }
    out
}

fn plugin_skill_dirs(home: &Path) -> Vec<PathBuf> {
    let root = home.join(".claude").join("plugins");
    let Ok(raw) = std::fs::read_to_string(root.join("installed_plugins.json")) else { return vec![] };
    let enabled: serde_json::Value = std::fs::read_to_string(home.join(".claude").join("settings.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("enabledPlugins").cloned())
        .unwrap_or_default();
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else { return vec![] };
    let mut dirs = Vec::new();
    for (id, entries) in v.get("plugins").and_then(|p| p.as_object()).cloned().unwrap_or_default() {
        if enabled.get(&id).and_then(|e| e.as_bool()) == Some(false) {
            continue;
        }
        for e in entries.as_array().cloned().unwrap_or_default() {
            if let Some(p) = e.get("installPath").and_then(|p| p.as_str()) {
                let d = Path::new(p).join("skills");
                if d.is_dir() {
                    dirs.push(d);
                }
            }
        }
    }
    dirs
}

pub struct Gov {
    pub home: PathBuf,
    pub app_skills: PathBuf,
}

impl Gov {
    pub fn ensure_bundled(&self) {
        for (slug, content) in BUNDLED {
            let f = self.app_skills.join(slug).join("SKILL.md");
            if !f.exists() {
                let _ = std::fs::create_dir_all(f.parent().unwrap());
                let _ = std::fs::write(&f, content);
            }
        }
    }

    /// Every directory a skill may live in, workspace roots first.
    fn skill_roots(&self, workspace: Option<&Path>) -> Vec<(PathBuf, &'static str, &'static str)> {
        let h = &self.home;
        let mut c: Vec<(PathBuf, &'static str, &'static str)> = Vec::new();
        if let Some(w) = workspace.filter(|w| w.is_dir()) {
            c.push((w.join(".claude").join("skills"), "workspace", "claude"));
            c.push((w.join(".agents").join("skills"), "workspace", "agents"));
            c.push((w.join(".gemini").join("skills"), "workspace", "gemini"));
        }
        c.push((h.join(".claude").join("skills"), "global", "claude"));
        c.push((h.join(".agents").join("skills"), "global", "agents"));
        c.push((h.join(".codex").join("skills"), "global", "agents"));
        c.push((h.join(".gemini").join("skills"), "global", "gemini"));
        c.push((self.app_skills.clone(), "global", "app"));
        for d in plugin_skill_dirs(h) {
            c.push((d, "global", "plugin"));
        }
        c
    }

    pub fn list_skills(&self, workspace: Option<&Path>) -> Vec<SkillItem> {
        self.ensure_bundled();
        let mut all = Vec::new();
        let (mut seen_paths, mut seen_names) = (std::collections::HashSet::new(), std::collections::HashSet::new());
        for (dir, scope, source) in self.skill_roots(workspace) {
            for item in scan_root(&dir, scope, source) {
                if !seen_paths.insert(item.file_path.to_lowercase()) || !seen_names.insert(format!("{}:{}", item.scope, item.name.to_lowercase())) {
                    continue;
                }
                all.push(item);
            }
        }
        all.sort_by_key(|a| a.name.to_lowercase());
        all
    }

    fn is_skill_file(&self, p: &Path, workspace: Option<&Path>) -> bool {
        p.file_name().map(|n| n == "SKILL.md").unwrap_or(false)
            && self.skill_roots(workspace).iter().any(|(root, _, _)| mas_core::paths::resolve_within(root, &p.to_string_lossy()).is_ok())
    }

    pub fn save_skill(&self, i: SaveSkill) -> Result<SkillItem> {
        let name = i.name.trim().to_string();
        if name.is_empty() {
            fail!("INVALID_INPUT", "Tên Skill không được để trống");
        }
        let source = i.source.clone().unwrap_or_else(|| if i.scope == "workspace" { "agents".into() } else { "app".into() });
        let ws = i.workspace_path.as_deref().map(Path::new);
        let target = match &i.existing_file_path {
            Some(p) => {
                let p = PathBuf::from(p);
                if !self.is_skill_file(&p, ws) {
                    fail!("PERMISSION_DENIED", "Chỉ được sửa SKILL.md trong các thư mục skill đã biết: {}", p.display());
                }
                p
            }
            None => {
                let base = match (i.scope.as_str(), ws) {
                    ("workspace", Some(w)) => w.join(match source.as_str() {
                        "claude" => ".claude",
                        "gemini" => ".gemini",
                        _ => ".agents",
                    }).join("skills"),
                    _ => match source.as_str() {
                        "claude" => self.home.join(".claude").join("skills"),
                        "agents" => self.home.join(".agents").join("skills"),
                        _ => self.app_skills.clone(),
                    },
                };
                base.join(slugify(&name)).join("SKILL.md")
            }
        };
        let content = serialize_skill(&name, i.description.trim(), &i.tags, &i.body);
        std::fs::create_dir_all(target.parent().unwrap())?;
        std::fs::write(&target, &content)?;
        Ok(SkillItem {
            id: format!("{}:{source}:{name}", i.scope),
            name,
            description: if i.description.trim().is_empty() { "Chưa có mô tả".into() } else { i.description.trim().into() },
            tags: i.tags,
            body: i.body.trim().into(),
            raw_content: content,
            file_path: target.to_string_lossy().into(),
            scope: i.scope,
            source,
            updated_at: mtime(&target).unwrap_or_default(),
        })
    }

    pub fn delete_skill(&self, file: &str, workspaces: &[PathBuf]) -> Result<()> {
        let p = PathBuf::from(file);
        if !p.exists() {
            return Ok(());
        }
        let allowed = self.is_skill_file(&p, None) || workspaces.iter().any(|w| self.is_skill_file(&p, Some(w)));
        if !allowed {
            fail!("PERMISSION_DENIED", "Chỉ được xóa SKILL.md trong các thư mục skill đã biết: {file}");
        }
        std::fs::remove_file(&p)?;
        if let Some(dir) = p.parent() {
            if std::fs::read_dir(dir).map(|mut r| r.next().is_none()).unwrap_or(false) {
                let _ = std::fs::remove_dir(dir);
            }
        }
        Ok(())
    }

    fn rule_specs(&self, workspace: Option<&Path>) -> Vec<(String, PathBuf, &'static str)> {
        let mut v = Vec::new();
        if let Some(w) = workspace.filter(|w| w.is_dir()) {
            for n in RULE_NAMES {
                v.push((n.to_string(), w.join(n), "workspace"));
            }
        }
        v.push(("Global CLAUDE.md".into(), self.home.join(".claude").join("CLAUDE.md"), "global"));
        v.push(("Global AGENTS.md".into(), self.home.join(".codex").join("AGENTS.md"), "global"));
        v.push(("Global GEMINI.md".into(), self.home.join(".gemini").join("GEMINI.md"), "global"));
        v
    }

    pub fn list_rules(&self, workspace: Option<&Path>) -> Vec<RuleFile> {
        self.rule_specs(workspace)
            .into_iter()
            .map(|(name, p, scope)| {
                let content = std::fs::read_to_string(&p).ok();
                RuleFile {
                    id: format!("{scope}:{name}"),
                    name,
                    file_path: p.to_string_lossy().into(),
                    scope: scope.into(),
                    exists: content.is_some(),
                    content: content.unwrap_or_default(),
                    updated_at: mtime(&p),
                }
            })
            .collect()
    }

    /// Only the known rule file names may be written (any folder for workspace rules, fixed paths for global ones).
    pub fn save_rule(&self, file: &str, content: &str) -> Result<RuleFile> {
        let p = PathBuf::from(file);
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let global_ok = self.rule_specs(None).iter().any(|(_, g, _)| g.to_string_lossy().eq_ignore_ascii_case(file));
        if !global_ok && (!RULE_NAMES.contains(&name.as_str()) || !p.is_absolute()) {
            fail!("PERMISSION_DENIED", "Chỉ được lưu file quy tắc AGENTS.md / CLAUDE.md / GEMINI.md / .cursorrules: {file}");
        }
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&p, content)?;
        Ok(RuleFile {
            id: file.into(),
            name,
            file_path: file.into(),
            scope: if p.starts_with(&self.home) { "global" } else { "workspace" }.into(),
            exists: true,
            content: content.into(),
            updated_at: mtime(&p),
        })
    }

    pub fn sync_agents(&self, workspace: &str, targets: &[String]) -> Result<Vec<RuleFile>> {
        let w = Path::new(workspace);
        let Ok(content) = std::fs::read_to_string(w.join("AGENTS.md")) else {
            fail!("NOT_FOUND", "Không tìm thấy AGENTS.md trong thư mục workspace để đồng bộ.");
        };
        targets
            .iter()
            .map(|t| {
                if t != "CLAUDE.md" && t != "GEMINI.md" {
                    fail!("INVALID_INPUT", "Đích đồng bộ không hợp lệ: {t}");
                }
                self.save_rule(&w.join(t).to_string_lossy(), &content)
            })
            .collect()
    }

    pub fn list_mcp(&self, workspace: Option<&Path>) -> Vec<McpServer> {
        let mut out = Vec::new();
        let mut json_mcp = |p: PathBuf, label: &str| {
            let Some(v) = std::fs::read_to_string(&p).ok().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()) else { return };
            for (name, cfg) in v.get("mcpServers").and_then(|m| m.as_object()).cloned().unwrap_or_default() {
                let url = cfg.get("url").and_then(|x| x.as_str()).unwrap_or("");
                let cmd = cfg.get("command").and_then(|x| x.as_str()).unwrap_or("");
                out.push(McpServer {
                    name,
                    source: label.into(),
                    transport: if !url.is_empty() { "http" } else if !cmd.is_empty() { "stdio" } else { "unknown" }.into(),
                    command_or_url: if url.is_empty() { cmd.into() } else { url.into() },
                    args: cfg.get("args").and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
                    enabled: !cfg.get("disabled").and_then(|d| d.as_bool()).unwrap_or(false),
                });
            }
        };
        if let Some(w) = workspace {
            json_mcp(w.join(".mcp.json"), ".mcp.json (workspace)");
        }
        json_mcp(self.home.join(".claude.json"), "~/.claude.json");
        if let Ok(raw) = std::fs::read_to_string(self.home.join(".codex").join("config.toml")) {
            out.extend(parse_codex_mcp(&raw));
        }
        out
    }
}

// `[mcp_servers.<name>]` or `[mcp_servers."<name>"]`, optionally followed by a
// sub-table such as `.env` or `.tools`, which belongs to that same server.
static TOML_SEC: Lazy<Regex> = Lazy::new(|| Regex::new(r#"^\[\s*mcp_servers\.(?:"([^"]+)"|([A-Za-z0-9_-]+))(\.[^\]]+)?\s*\]$"#).unwrap());
static TOML_KV: Lazy<Regex> = Lazy::new(|| Regex::new(r#"^\s*(command|url|enabled|args)\s*=\s*(.+?)\s*$"#).unwrap());
static TOML_STR: Lazy<Regex> = Lazy::new(|| Regex::new(r#""((?:[^"\\]|\\.)*)"|'([^']*)'"#).unwrap());

pub fn parse_codex_mcp(raw: &str) -> Vec<McpServer> {
    let mut out: Vec<McpServer> = Vec::new();
    // Index of the server whose own table (not a sub-table) is open.
    let mut cur: Option<usize> = None;
    for l in raw.lines() {
        let t = l.trim();
        if let Some(c) = TOML_SEC.captures(t) {
            let name = c.get(1).or(c.get(2)).map(|m| m.as_str().to_string()).unwrap_or_default();
            let idx = out.iter().position(|s| s.name == name).unwrap_or_else(|| {
                out.push(McpServer { name, source: "~/.codex/config.toml".into(), transport: "stdio".into(), command_or_url: "(toml config)".into(), args: vec![], enabled: true });
                out.len() - 1
            });
            cur = c.get(3).is_none().then_some(idx);
            continue;
        }
        if t.starts_with('[') {
            cur = None;
            continue;
        }
        let (Some(i), Some(kv)) = (cur, TOML_KV.captures(l)) else { continue };
        let strings = || TOML_STR.captures_iter(&kv[2]).map(|s| s.get(1).or(s.get(2)).map(|m| m.as_str().to_string()).unwrap_or_default()).collect::<Vec<_>>();
        let s = &mut out[i];
        match &kv[1] {
            "command" | "url" => {
                if let Some(v) = strings().into_iter().next() {
                    s.transport = if &kv[1] == "url" || v.starts_with("http") { "http" } else { "stdio" }.into();
                    s.command_or_url = v;
                }
            }
            "args" => s.args = strings(),
            _ => s.enabled = kv[2].trim() != "false",
        }
    }
    out
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSkill {
    pub workspace_path: Option<String>,
    pub scope: String,
    pub source: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub body: String,
    pub existing_file_path: Option<String>,
}

const TEMPLATE_MIGRATIONS: &[Migration] = &[Migration {
    id: "gov/001_templates",
    sql: "
        CREATE TABLE prompt_templates (id TEXT PRIMARY KEY, slash_cmd TEXT NOT NULL, title TEXT NOT NULL, description TEXT NOT NULL DEFAULT '', body TEXT NOT NULL, scope TEXT NOT NULL DEFAULT 'global');
        INSERT INTO prompt_templates VALUES
          ('tpl-review','/review','Review code & tìm bug','Kiểm tra logic, edge cases, bảo mật và hiệu năng trên thay đổi hiện tại','Hãy review kỹ các thay đổi hiện tại (hoặc file được đính kèm), tập trung vào: 1) Bug logic & edge cases, 2) Rủi ro bảo mật / hiệu năng, 3) Đề xuất sửa cụ thể.','global'),
          ('tpl-fix','/fix-bug','Phân tích & sửa lỗi triệt để','Tìm nguyên nhân gốc, sửa code và bổ sung test kiểm chứng','Hãy tìm nguyên nhân gốc của lỗi này, không sửa kiểu vá tạm. Sau khi sửa, giải thích nguyên nhân và chạy test/build liên quan để kiểm chứng.','global'),
          ('tpl-tests','/write-tests','Viết Unit & Integration Tests','Bổ sung test bao phủ happy path và edge cases','Hãy viết unit/integration tests cho module/hàm vừa chỉ định theo đúng convention test của dự án và chạy test để xác nhận pass.','global'),
          ('tpl-refactor','/refactor','Tái cấu trúc sạch & dễ bảo trì','Tách helper, giảm lặp code, giữ nguyên hành vi','Hãy refactor đoạn code liên quan để dễ đọc, bỏ trùng lặp, giữ nguyên hành vi bên ngoài và kiểm tra lại typecheck/test.','global'),
          ('tpl-explain','/explain','Giải thích luồng hoạt động','Tóm tắt kiến trúc, luồng dữ liệu và các file liên quan','Hãy giải thích rõ ràng luồng hoạt động, trách nhiệm từng file/hàm chính và các điểm cần lưu ý khi chỉnh sửa.','global');
    ",
}];

pub struct GovModule {
    ctx: Arc<Ctx>,
    pub gov: Arc<Gov>,
}

struct Skills(Arc<Gov>);
impl SkillsSource for Skills {
    fn list(&self, workspace: &Path) -> Vec<SkillInfo> {
        self.0.list_skills(Some(workspace)).into_iter().map(|s| SkillInfo { id: s.id, name: s.name, body: s.body }).collect()
    }
}

impl GovModule {
    pub fn new(ctx: Arc<Ctx>) -> Arc<Self> {
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
        let gov = Arc::new(Gov { home, app_skills: ctx.paths.sub("skills") });
        ctx.provide::<dyn SkillsSource>(Arc::new(Skills(gov.clone())));
        Arc::new(Self { ctx, gov })
    }

    async fn templates(&self) -> Result<Vec<PromptTemplate>> {
        self.ctx
            .storage
            .run(|c| {
                let mut st = c.prepare("SELECT id, slash_cmd, title, description, body, scope FROM prompt_templates ORDER BY slash_cmd")?;
                let v = st
                    .query_map([], |r| Ok(PromptTemplate { id: r.get(0)?, slash_cmd: r.get(1)?, title: r.get(2)?, description: r.get(3)?, body: r.get(4)?, scope: r.get(5)? }))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(v)
            })
            .await
    }

    async fn save_template(&self, t: PromptTemplate) -> Result<PromptTemplate> {
        let id = if t.id.is_empty() { mas_core::new_id() } else { t.id.clone() };
        let cmd = t.slash_cmd.trim();
        let slash = if cmd.starts_with('/') { cmd.to_string() } else { format!("/{cmd}") };
        let out = PromptTemplate { id, slash_cmd: slash, ..t };
        let o = out.clone();
        self.ctx
            .storage
            .run(move |c| {
                c.execute("INSERT OR REPLACE INTO prompt_templates VALUES (?1,?2,?3,?4,?5,?6)", params![o.id, o.slash_cmd, o.title, o.description, o.body, o.scope])?;
                Ok(())
            })
            .await?;
        Ok(out)
    }

    async fn workspaces(&self) -> Vec<PathBuf> {
        self.ctx
            .storage
            .run(|c| {
                let mut st = c.prepare("SELECT path FROM workspaces")?;
                let v = st.query_map([], |r| r.get::<_, String>(0))?.filter_map(|x| x.ok()).map(PathBuf::from).collect();
                Ok(v)
            })
            .await
            .unwrap_or_default()
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    Ok(tokio::task::spawn_blocking(f).await?)
}

impl Module for GovModule {
    fn id(&self) -> &'static str {
        "gov"
    }
    fn migrations(&self) -> &'static [Migration] {
        TEMPLATE_MIGRATIONS
    }
    fn routes(self: Arc<Self>, r: &mut Router) {
        let s = self;
        route!(r, s, "listSkills", |m, a| {
            let ws: Option<String> = a.opt(0)?;
            let g = m.gov.clone();
            blocking(move || g.list_skills(ws.as_deref().map(Path::new))).await
        });
        route!(r, s, "saveSkill", |m, a| {
            let input: SaveSkill = a.get(0)?;
            let g = m.gov.clone();
            blocking(move || g.save_skill(input)).await?
        });
        route!(r, s, "deleteSkill", |m, a| {
            let f: String = a.get(0)?;
            let ws = m.workspaces().await;
            let g = m.gov.clone();
            blocking(move || g.delete_skill(&f, &ws)).await?
        });
        route!(r, s, "listRuleFiles", |m, a| {
            let ws: Option<String> = a.opt(0)?;
            let g = m.gov.clone();
            blocking(move || g.list_rules(ws.as_deref().map(Path::new))).await
        });
        route!(r, s, "saveRuleFile", |m, a| {
            let (f, c): (String, String) = (a.get(0)?, a.get(1)?);
            let g = m.gov.clone();
            blocking(move || g.save_rule(&f, &c)).await?
        });
        route!(r, s, "syncAgentsRule", |m, a| {
            let (w, t): (String, Vec<String>) = (a.get(0)?, a.get(1)?);
            let g = m.gov.clone();
            blocking(move || g.sync_agents(&w, &t)).await?
        });
        route!(r, s, "listMcpServers", |m, a| {
            let ws: Option<String> = a.opt(0)?;
            let g = m.gov.clone();
            blocking(move || g.list_mcp(ws.as_deref().map(Path::new))).await
        });
        route!(r, s, "listPromptTemplates", |m, _a| m.templates().await);
        route!(r, s, "savePromptTemplate", |m, a| m.save_template(a.get(0)?).await);
        route!(r, s, "deletePromptTemplate", |m, a| {
            let id: String = a.get(0)?;
            m.ctx
                .storage
                .run(move |c| {
                    c.execute("DELETE FROM prompt_templates WHERE id=?1", [id])?;
                    Ok(())
                })
                .await
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gov() -> (tempfile::TempDir, Gov) {
        let d = tempfile::tempdir().unwrap();
        let g = Gov { home: d.path().join("home"), app_skills: d.path().join("data").join("skills") };
        (d, g)
    }

    #[test]
    fn frontmatter_folded_and_tags() {
        let f = parse_frontmatter("---\nname: x\ndescription: >\n  line one\n  line two\ntags: [a, \"b\"]\n---\n\nBody\r\n");
        assert_eq!((f.name.as_str(), f.description.as_str(), f.tags.clone(), f.body.as_str()), ("x", "line one line two", vec!["a".to_string(), "b".to_string()], "Body"));
        assert_eq!(parse_frontmatter("no fm").body, "no fm");
    }

    #[test]
    fn skills_lifecycle_and_guard() {
        let (d, g) = gov();
        let ws = d.path().join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let all = g.list_skills(Some(&ws));
        assert!(all.iter().any(|s| s.name == "ponytail"), "bundled skill installed");
        let s = g
            .save_skill(SaveSkill {
                workspace_path: Some(ws.to_string_lossy().into()),
                scope: "workspace".into(),
                source: None,
                name: "My Skill".into(),
                description: "d".into(),
                tags: vec!["t".into()],
                body: "do it".into(),
                existing_file_path: None,
            })
            .unwrap();
        assert!(s.file_path.replace('\\', "/").ends_with("ws/.agents/skills/my-skill/SKILL.md"));
        assert!(g.list_skills(Some(&ws)).iter().any(|x| x.name == "My Skill"));
        let outside = d.path().join("evil.txt");
        std::fs::write(&outside, "x").unwrap();
        assert_eq!(g.delete_skill(&outside.to_string_lossy(), &[ws.clone()]).unwrap_err().code, "PERMISSION_DENIED");
        g.delete_skill(&s.file_path, &[ws.clone()]).unwrap();
        assert!(!Path::new(&s.file_path).exists());
    }

    #[test]
    fn rules_and_mcp() {
        let (d, g) = gov();
        let ws = d.path().join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(ws.join("AGENTS.md"), "rules").unwrap();
        let synced = g.sync_agents(&ws.to_string_lossy(), &["CLAUDE.md".into()]).unwrap();
        assert_eq!(synced[0].content, "rules");
        assert!(g.save_rule(&d.path().join("x.ps1").to_string_lossy(), "x").is_err());
        assert_eq!(g.list_rules(Some(&ws)).iter().filter(|r| r.exists).count(), 2);
        std::fs::write(ws.join(".mcp.json"), r#"{"mcpServers":{"a":{"command":"node","args":["x"]},"b":{"url":"http://h","disabled":true}}}"#).unwrap();
        let m = g.list_mcp(Some(&ws));
        assert_eq!(m.len(), 2);
        assert!(!m[1].enabled);
        let t = parse_codex_mcp("[x]\n[mcp_servers.git]\ncommand = \"uvx\"\n[mcp_servers.web]\nurl = 'https://w'\n");
        assert_eq!(t.len(), 2);
        assert_eq!(t[1].transport, "http");
        // Sub-tables (`.env`) belong to their server; args and enabled are read.
        let t = parse_codex_mcp("[mcp_servers.node_repl]\nargs = [\"--a\", 'b']\ncommand = 'C:\\x\\node.exe'\n[mcp_servers.node_repl.env]\ncommand = \"not-me\"\n[mcp_servers.\"my.srv\"]\nurl = \"http://h\"\nenabled = false\n");
        assert_eq!(t.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["node_repl", "my.srv"]);
        assert_eq!(t[0].command_or_url, "C:\\x\\node.exe");
        assert_eq!(t[0].args, ["--a", "b"]);
        assert!(!t[1].enabled && t[1].transport == "http");
    }
}
