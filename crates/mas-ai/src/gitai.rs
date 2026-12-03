//! AI-assisted Git: commit messages, atomic commit plans, conflict resolution.
//! Port of v1 `git-ai-service.ts`. The CLI runs in read-only (plan) mode and
//! only returns text; all file and git writes happen here, under our control.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use mas_core::contracts::SettingsReader;
use mas_core::{fail, AppError, Ctx, Result};
use mas_git::runner::{git, lines, repo_root, safe_path};
use mas_git::worktree::{collect_conflicts, count_markers, resolve_file};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

use crate::adapters::{adapter, BuildInput, StreamState};
use crate::events::{take, AgentEvent};
use crate::providers::ProviderId;

static LOCK_OR_GEN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(^|/)(package-lock\.json|pnpm-lock\.yaml|yarn\.lock|bun\.lockb|composer\.lock|Cargo\.lock|poetry\.lock)$|\.(min\.(js|css)|map)$").unwrap()
});
static FENCE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?s)^```[a-zA-Z0-9_-]*\r?\n(.*?)\r?\n```$").unwrap());
static RESOLVED: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<resolved_file>\r?\n?(.*?)\r?\n?</resolved_file>").unwrap());
static META: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<meta>\s*(.*?)\s*</meta>").unwrap());

pub fn is_lock_or_generated(p: &str) -> bool {
    LOCK_OR_GEN.is_match(&p.replace('\\', "/"))
}

pub fn normalize_eol_like(content: &str, reference: &str) -> String {
    if reference.is_empty() {
        return content.to_string();
    }
    let n = content.replace("\r\n", "\n");
    if reference.contains("\r\n") {
        n.replace('\n', "\r\n")
    } else {
        n
    }
}

pub fn truncate_diff(stat: &str, diff: &str, max: usize) -> String {
    let s = stat.trim();
    let header = if s.is_empty() { String::new() } else { format!("--- DIFF STAT ---\n{s}\n\n--- DIFF PATCH ---\n") };
    let budget = max.saturating_sub(header.chars().count()).max(2000);
    let chars: Vec<char> = diff.chars().collect();
    if chars.len() <= budget {
        return format!("{header}{diff}");
    }
    let head = (budget as f64 * 0.8) as usize;
    let tail = budget.saturating_sub(head + 80);
    format!(
        "{header}{}\n\n... [Đã cắt bớt {} ký tự diff để giữ gọn ngữ cảnh] ...\n\n{}",
        chars[..head].iter().collect::<String>(),
        chars.len() - head - tail,
        chars[chars.len() - tail..].iter().collect::<String>()
    )
}

fn strip_fence(raw: &str) -> String {
    let t = raw.trim();
    FENCE.captures(t).map(|c| c[1].trim().to_string()).unwrap_or_else(|| t.to_string())
}

fn first_json_object(raw: &str) -> Option<serde_json::Map<String, Value>> {
    if let Ok(Value::Object(o)) = serde_json::from_str::<Value>(&strip_fence(raw)) {
        return Some(o);
    }
    let (s, e) = (raw.find('{')?, raw.rfind('}')?);
    if e > s {
        if let Ok(Value::Object(o)) = serde_json::from_str::<Value>(&raw[s..=e]) {
            return Some(o);
        }
    }
    None
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CommitMessage {
    pub subject: String,
    pub body: String,
    pub full_message: String,
}

pub fn parse_commit_message(raw: &str) -> Result<CommitMessage> {
    if let Some(o) = first_json_object(raw) {
        if let Some(sub) = o.get("subject").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
            let subject = take(sub.lines().next().unwrap_or(""), 100);
            let body = o.get("body").and_then(Value::as_str).unwrap_or("").trim().to_string();
            let full_message = if body.is_empty() { subject.clone() } else { format!("{subject}\n\n{body}") };
            return Ok(CommitMessage { subject, body, full_message });
        }
    }
    let stripped = strip_fence(raw);
    let mut plain: Vec<&str> = stripped.lines().map(str::trim_end).collect();
    while plain.first().map(|l| l.trim().is_empty()).unwrap_or(false) {
        plain.remove(0);
    }
    if plain.is_empty() {
        fail!("AI_OUTPUT", "AI không trả về commit message hợp lệ.");
    }
    let subject = take(plain[0].trim_matches(|c| c == '"' || c == '\'' || c == '`').trim(), 100);
    let body = plain[1..].join("\n").trim().to_string();
    let full_message = if body.is_empty() { subject.clone() } else { format!("{subject}\n\n{body}") };
    Ok(CommitMessage { subject, body, full_message })
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PlanGroup {
    pub id: String,
    pub title: String,
    pub message: String,
    pub files: Vec<String>,
    pub rationale: String,
}

pub fn parse_commit_plan(raw: &str, valid: &[String]) -> Result<Vec<PlanGroup>> {
    let groups_raw = first_json_object(raw).and_then(|o| o.get("groups").and_then(Value::as_array).cloned()).filter(|g| !g.is_empty());
    let Some(groups_raw) = groups_raw else {
        fail!("AI_OUTPUT", "AI không trả về danh sách nhóm commit hợp lệ (JSON {{ groups: [...] }}).");
    };
    let canon: HashMap<String, String> = valid.iter().map(|f| f.replace('\\', "/")).map(|n| (n.to_lowercase(), n)).collect();
    let mut assigned: HashSet<String> = HashSet::new();
    let mut groups = Vec::new();
    for (i, g) in groups_raw.iter().enumerate() {
        let message = g.get("message").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let title = g
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(String::from)
            .unwrap_or_else(|| message.lines().next().filter(|l| !l.is_empty()).map(String::from).unwrap_or_else(|| format!("Nhóm {}", i + 1)));
        let rationale = g.get("rationale").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let mut files = Vec::new();
        for item in g.get("files").and_then(Value::as_array).cloned().unwrap_or_default() {
            let Some(s) = item.as_str() else { continue };
            if let Some(c) = canon.get(&s.trim().replace('\\', "/").to_lowercase()) {
                if assigned.insert(c.clone()) {
                    files.push(c.clone());
                }
            }
        }
        if !message.is_empty() && !files.is_empty() {
            groups.push(PlanGroup { id: format!("grp-{}", i + 1), title, message, files, rationale });
        }
    }
    let missing: Vec<String> = valid.iter().map(|f| f.replace('\\', "/")).filter(|f| !assigned.contains(f)).collect();
    if !missing.is_empty() {
        if groups.is_empty() {
            fail!("AI_OUTPUT", "AI không khớp được file nào trong kế hoạch chia commit.");
        }
        groups.push(PlanGroup {
            id: format!("grp-{}", groups.len() + 1),
            title: "Thay đổi còn lại".into(),
            message: "chore: cập nhật các file liên quan còn lại".into(),
            files: missing,
            rationale: "Tự động gom các file chưa được phân nhóm để đảm bảo không bỏ sót thay đổi.".into(),
        });
    }
    Ok(groups)
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConflictResolution {
    pub resolved_content: String,
    pub explanation: String,
    pub confidence: String,
    pub decisions: Vec<String>,
}

fn conf(v: Option<&Value>) -> String {
    let c = v.map(|x| crate::events::js_string(Some(x), "medium")).unwrap_or_else(|| "medium".into()).to_lowercase();
    if c == "high" || c == "low" {
        c
    } else {
        "medium".into()
    }
}

fn decisions(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|d| d.as_str()).filter(|d| !d.trim().is_empty()).map(String::from).collect())
        .unwrap_or_default()
}

const DEFAULT_EXPLANATION: &str = "AI đã hợp nhất thay đổi từ cả hai nhánh.";

pub fn parse_conflict_resolution(raw: &str) -> Result<ConflictResolution> {
    if let Some(f) = RESOLVED.captures(raw) {
        let meta = META.captures(raw).and_then(|m| first_json_object(&m[1]));
        let get = |k: &str| meta.as_ref().and_then(|m| m.get(k));
        return Ok(ConflictResolution {
            resolved_content: f[1].to_string(),
            explanation: get("explanation").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or(DEFAULT_EXPLANATION).into(),
            confidence: conf(get("confidence")),
            decisions: decisions(get("decisions")),
        });
    }
    if let Some(o) = first_json_object(raw) {
        if let Some(rc) = o.get("resolvedContent").and_then(Value::as_str) {
            return Ok(ConflictResolution {
                resolved_content: rc.into(),
                explanation: o.get("explanation").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or(DEFAULT_EXPLANATION).into(),
                confidence: conf(o.get("confidence")),
                decisions: decisions(o.get("decisions")),
            });
        }
    }
    fail!("AI_OUTPUT", "AI không trả về khối <resolved_file>...</resolved_file> hoặc JSON hợp lệ.")
}

pub fn style_guidance(style: &str, lang: &str) -> String {
    let s = match style {
        "concise" => "Chỉ 1 dòng tiêu đề ngắn gọn (<= 65 ký tự), không cần body trừ khi thật sự cần.",
        "detailed" => "Tiêu đề Conventional Commits (<= 72 ký tự) kèm body gạch đầu dòng nêu rõ các thay đổi chính.",
        "repo-style" => "Bắt chước đúng phong cách/prefix của các commit gần đây trong repo.",
        _ => "Dùng chuẩn Conventional Commits (feat|fix|refactor|chore|docs|test|style|perf|build): <mô tả ngắn <= 72 ký tự>, có body ngắn gọn nếu thay đổi nhiều file.",
    };
    let l = match lang {
        "vi" => "Viết nội dung mô tả bằng tiếng Việt tự nhiên, rõ ràng (giữ nguyên tên symbol/file tiếng Anh).",
        "en" => "Write commit message in crisp, idiomatic English.",
        _ => "Dùng cùng ngôn ngữ với các commit gần đây của repo (nếu không rõ thì ưu tiên tiếng Việt kỹ thuật rõ ràng).",
    };
    format!("{s} {l}")
}

// ------------------------------------------------------------------ service

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GitAiRequest {
    pub provider: Option<ProviderId>,
    pub model: Option<String>,
    pub style: Option<String>,
    pub language: Option<String>,
    pub fallback_to_working: Option<bool>,
    pub job_id: Option<String>,
    pub operation: Option<String>,
    pub source_branch: Option<String>,
    pub target_branch: Option<String>,
    pub auto_stage_high_confidence: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveResult {
    pub file_path: String,
    pub resolved_content: String,
    pub explanation: String,
    pub confidence: String,
    pub decisions: Vec<String>,
    pub remaining_markers: u32,
    pub provider: ProviderId,
    pub model: String,
    pub backup_content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_staged: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped_reason: Option<String>,
}

pub struct RunInput {
    pub provider: ProviderId,
    pub model: String,
    pub prompt: String,
    pub work_dir: String,
    pub job_id: String,
    pub claude_auth_mode: String,
}

/// Swappable for tests: given a prompt, return the assistant text.
pub type Runner = Arc<dyn Fn(RunInput) -> BoxFuture<'static, Result<String>> + Send + Sync>;

pub struct GitAi {
    ctx: Arc<Ctx>,
    runner: Option<Runner>,
    active: Mutex<HashMap<String, u32>>,
    cancelled: Mutex<HashSet<String>>,
}

impl GitAi {
    pub fn new(ctx: Arc<Ctx>, runner: Option<Runner>) -> Arc<Self> {
        Arc::new(Self { ctx, runner, active: Mutex::default(), cancelled: Mutex::default() })
    }

    pub fn cancel(&self, job: &str) -> bool {
        if job.is_empty() {
            return false;
        }
        self.cancelled.lock().insert(job.into());
        match self.active.lock().remove(job) {
            Some(pid) => {
                mas_proc::kill_tree(pid);
                true
            }
            None => false,
        }
    }

    pub fn cancel_all(&self) {
        let jobs: Vec<String> = self.active.lock().keys().cloned().collect();
        for j in jobs {
            self.cancel(&j);
        }
    }

    fn progress(&self, job: &str, root: &Path, kind: &str, stage: &str, msg: &str, extra: Value) {
        let mut v = json!({ "jobId": job, "repoRoot": root.to_string_lossy(), "kind": kind, "stage": stage, "message": msg });
        if let (Value::Object(m), Value::Object(e)) = (&mut v, extra) {
            m.extend(e);
        }
        self.ctx.events.emit("git:aiProgress", v);
    }

    async fn settings(&self) -> Value {
        match self.ctx.get::<dyn SettingsReader>() {
            Some(s) => s.settings().await.unwrap_or_default(),
            None => mas_core::studio::default_settings(),
        }
    }

    async fn pick(&self, req: &GitAiRequest) -> Result<(ProviderId, String, String)> {
        let st = self.settings().await;
        let auth = st.get("claudeAuthMode").and_then(Value::as_str).unwrap_or("env").to_string();
        let default = ProviderId::parse_lenient(st.get("defaultProvider").and_then(Value::as_str).unwrap_or("claude"));
        if self.runner.is_some() {
            return Ok((req.provider.unwrap_or(default), req.model.clone().filter(|m| !m.trim().is_empty()).unwrap_or_else(|| "mock-model".into()), auth));
        }
        let statuses = crate::cli::inspect_all(&st["cliOverrides"], false).await;
        let installed = |p: ProviderId| statuses.iter().find(|s| s.provider == p && s.installed);
        let chosen = req
            .provider
            .filter(|p| installed(*p).is_some())
            .or_else(|| installed(default).map(|s| s.provider))
            .or_else(|| statuses.iter().find(|s| s.installed).map(|s| s.provider));
        let Some(chosen) = chosen else {
            fail!("CLI_NOT_FOUND", "Chưa phát hiện AI CLI nào (agy, claude, codex) đã cài đặt trên máy.");
        };
        let model = req
            .model
            .clone()
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty())
            .or_else(|| statuses.iter().find(|s| s.provider == chosen).and_then(|s| s.default_model.clone()))
            .unwrap_or_default();
        Ok((chosen, model, auth))
    }

    async fn run(&self, input: RunInput) -> Result<String> {
        if self.cancelled.lock().contains(&input.job_id) {
            fail!("CANCELLED", "Tác vụ AI đã bị hủy.");
        }
        if let Some(r) = &self.runner {
            return r(input).await;
        }
        let st = self.settings().await;
        let ov = st.pointer(&format!("/cliOverrides/{}", input.provider.as_str())).and_then(Value::as_str).map(String::from);
        let Some(cli) = crate::cli::resolve(input.provider, ov.as_deref()) else {
            fail!("CLI_NOT_FOUND", "Không tìm thấy lệnh thực thi cho {}.", input.provider.upper());
        };
        let ad = adapter(input.provider);
        let spec = ad.build_headless(&BuildInput {
            mode: "plan".into(),
            model: input.model.clone(),
            effort: "medium".into(),
            prompt: input.prompt.clone(),
            claude_auth_mode: input.claude_auth_mode.clone(),
            work_dir: Some(input.work_dir.clone()),
            ..Default::default()
        });
        let unset: Vec<&str> = spec.unset_env.iter().map(String::as_str).collect();
        let mut cmd = tokio::process::Command::new(&cli.file);
        cmd.args(&cli.args_prefix)
            .args(&spec.args)
            .current_dir(&input.work_dir)
            .env_clear()
            .envs(mas_proc::enriched_env(&unset))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(mas_proc::CREATE_NO_WINDOW);
        let mut child = cmd.spawn().map_err(|e| AppError::new("SPAWN", format!("Không khởi chạy được CLI: {e}")))?;
        if let Some(pid) = child.id() {
            self.active.lock().insert(input.job_id.clone(), pid);
        }
        if let Some(mut si) = child.stdin.take() {
            let data = spec.stdin.clone();
            tokio::spawn(async move {
                let _ = si.write_all(data.as_bytes()).await;
                let _ = si.shutdown().await;
            });
        }
        let out = child.stdout.take().unwrap();
        let mut err = child.stderr.take().unwrap();
        let job = input.job_id.clone();
        let work = async {
            let mut st = StreamState::default();
            let (mut text, mut hint, mut is_err) = (String::new(), None::<String>, false);
            let mut ls = BufReader::new(out).lines();
            while let Ok(Some(l)) = ls.next_line().await {
                for ev in ad.parse_line(&l, &mut st) {
                    match ev {
                        AgentEvent::TextDelta { text: t } => text.push_str(&t),
                        AgentEvent::Error { message, .. } => hint = Some(message),
                        AgentEvent::TurnComplete { is_error: true, error_hint, .. } => {
                            is_err = true;
                            if error_hint.is_some() {
                                hint = error_hint;
                            }
                        }
                        _ => {}
                    }
                }
            }
            let mut eb = Vec::new();
            let _ = err.read_to_end(&mut eb).await;
            let code = child.wait().await.ok().and_then(|s| s.code()).unwrap_or(-1);
            (text, hint, is_err, code, String::from_utf8_lossy(&eb).into_owned())
        };
        let res = tokio::time::timeout(Duration::from_secs(90), work).await;
        self.active.lock().remove(&job);
        let Ok((text, hint, is_err, code, stderr)) = res else {
            fail!("TIMEOUT", "AI phản hồi quá thời gian (90s).");
        };
        if self.cancelled.lock().remove(&job) {
            fail!("CANCELLED", "Tác vụ AI đã bị hủy.");
        }
        if code != 0 || is_err {
            let f = ad.format_process_error(code, &stderr);
            return Err(AppError::new("AI", hint.or(f.hint).unwrap_or(f.message)));
        }
        Ok(text.trim().to_string())
    }

    fn job_id(req: &GitAiRequest, prefix: &str) -> String {
        req.job_id.clone().filter(|j| !j.is_empty()).unwrap_or_else(|| format!("{prefix}-{}", chrono::Utc::now().timestamp_millis()))
    }

    pub async fn generate_commit_message(&self, dir: &str, req: GitAiRequest) -> Result<Value> {
        let root = repo_root(dir).await.ok_or_else(|| AppError::new("NOT_A_REPO", "Không phải Git repository"))?;
        let job = Self::job_id(&req, "git-ai-msg");
        self.cancelled.lock().remove(&job);
        let (provider, model, auth) = self.pick(&req).await?;
        self.progress(&job, &root, "commit-msg", "collecting", "Đang thu thập Git diff…", json!({}));
        let staged: Vec<String> = lines(&git(&root, &["-c", "core.quotePath=false", "diff", "--cached", "--name-only"]).await.stdout)
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();
        let use_staged = !staged.is_empty();
        if !use_staged && req.fallback_to_working == Some(false) {
            fail!("NOTHING_STAGED", "Chưa có file nào được Stage để tạo commit message.");
        }
        let rs = root.to_string_lossy().to_string();
        let changes = mas_git::status::working_changes(&rs).await;
        if !use_staged && changes.is_empty() {
            fail!("CLEAN", "Working tree sạch — không có thay đổi nào để viết commit message.");
        }
        let targets: Vec<String> = if use_staged { staged } else { crate::context::dedupe(changes.iter().map(|c| c.path.clone())) };
        let non_lock: Vec<&str> = targets.iter().map(String::as_str).filter(|f| !is_lock_or_generated(f)).collect();
        let stat = git(&root, if use_staged { &["-c", "core.quotePath=false", "diff", "--cached", "--stat"][..] } else { &["-c", "core.quotePath=false", "diff", "--stat"][..] }).await;
        let mut body = String::new();
        if !non_lock.is_empty() {
            let mut a: Vec<&str> = vec!["-c", "core.quotePath=false", "diff"];
            if use_staged {
                a.push("--cached");
            }
            a.push("--");
            a.extend(non_lock.iter().take(60));
            body = git(&root, &a).await.stdout;
        }
        if !use_staged {
            for u in changes.iter().filter(|c| c.code == "?" && !is_lock_or_generated(&c.path)).take(12) {
                if let Ok(abs) = safe_path(&root, &u.path) {
                    if let Ok(m) = std::fs::metadata(&abs) {
                        if m.is_file() && m.len() < 20_000 {
                            if let Ok(t) = std::fs::read_to_string(&abs) {
                                if !t.contains('\0') {
                                    body.push_str(&format!("\n=== NEW FILE: {} ===\n{}\n", u.path, take(&t, 2500)));
                                }
                            }
                        }
                    }
                }
            }
        }
        let recent = git(&root, &["log", "-n", "8", "--pretty=%s"]).await;
        let recent = if recent.ok() { recent.stdout.trim().to_string() } else { String::new() };
        let payload = truncate_diff(&stat.stdout, &body, 36_000);
        let prompt = [
            "Bạn là chuyên gia Git. Hãy phân tích thay đổi dưới đây và viết 1 commit message chính xác, súc tích, đúng trọng tâm kỹ thuật.".to_string(),
            "KHÔNG chỉnh sửa bất kỳ file nào và KHÔNG chạy thêm lệnh phá hoại; chỉ trả về JSON duy nhất đúng định dạng:".into(),
            r#"{"subject":"<dòng tiêu đề <= 72 ký tự>","body":"<tùy chọn: giải thích ngắn dạng gạch đầu dòng hoặc chuỗi rỗng>"}"#.into(),
            String::new(),
            format!("Quy tắc style & ngôn ngữ: {}", style_guidance(req.style.as_deref().unwrap_or("conventional"), req.language.as_deref().unwrap_or("auto"))),
            if recent.is_empty() { String::new() } else { format!("\n8 commit gần đây của repo để tham khảo style:\n{recent}") },
            format!("\nDanh sách file ({}):\n{}", targets.len(), targets.iter().take(60).cloned().collect::<Vec<_>>().join("\n")),
            format!("\n{payload}"),
        ]
        .join("\n");
        self.progress(&job, &root, "commit-msg", "generating", &format!("{} đang viết commit message…", provider.upper()), json!({}));
        let res = Box::pin(self.run(RunInput { provider, model: model.clone(), prompt, work_dir: rs, job_id: job.clone(), claude_auth_mode: auth })).await.and_then(|raw| parse_commit_message(&raw));
        match res {
            Ok(m) => {
                self.progress(&job, &root, "commit-msg", "done", "Đã tạo xong commit message.", json!({ "done": true }));
                let mut v = serde_json::to_value(m)?;
                v["provider"] = json!(provider);
                v["model"] = json!(model);
                v["source"] = json!(if use_staged { "staged" } else { "working" });
                Ok(v)
            }
            Err(e) => {
                self.progress(&job, &root, "commit-msg", "error", &e.message, json!({ "done": true, "error": e.message }));
                Err(e)
            }
        }
    }

    pub async fn plan_commits(&self, dir: &str, req: GitAiRequest) -> Result<Value> {
        let root = repo_root(dir).await.ok_or_else(|| AppError::new("NOT_A_REPO", "Không phải Git repository"))?;
        let rs = root.to_string_lossy().to_string();
        let job = Self::job_id(&req, "git-ai-plan");
        self.cancelled.lock().remove(&job);
        let (provider, model, auth) = self.pick(&req).await?;
        let changes = mas_git::status::working_changes(&rs).await;
        if changes.is_empty() {
            fail!("CLEAN", "Working tree sạch — không có thay đổi nào để chia nhóm commit.");
        }
        let files = crate::context::dedupe(changes.iter().map(|c| c.path.replace('\\', "/")));
        let non_lock: Vec<&str> = files.iter().map(String::as_str).filter(|f| !is_lock_or_generated(f)).take(60).collect();
        let mut wa: Vec<&str> = vec!["-c", "core.quotePath=false", "diff", "--"];
        wa.extend(&non_lock);
        let mut ca: Vec<&str> = vec!["-c", "core.quotePath=false", "diff", "--cached", "--"];
        ca.extend(&non_lock);
        let (stat, dw, dc) = futures::join!(git(&root, &["-c", "core.quotePath=false", "diff", "HEAD", "--stat"]), git(&root, &wa), git(&root, &ca));
        let summaries: Vec<String> = files
            .iter()
            .map(|f| {
                let codes: Vec<String> = changes.iter().filter(|c| c.path.replace('\\', "/") == *f).map(|c| format!("{}:{}", if c.staged { "S" } else { "U" }, c.code)).collect();
                format!("- {f} [{}]", codes.join(","))
            })
            .collect();
        let combined = truncate_diff(&stat.stdout, &format!("{}\n{}", dc.stdout, dw.stdout), 32_000);
        let prompt = [
            "Hãy nhóm toàn bộ các file thay đổi dưới đây thành các atomic commits logic, gọn gàng.".to_string(),
            "Ràng buộc BẮT BUỘC:".into(),
            "1. Mỗi file trong danh sách bên dưới chỉ được xuất hiện ĐÚNG 1 LẦN trong toàn bộ các nhóm.".into(),
            "2. Không được tự bịa tên file ngoài danh sách.".into(),
            "3. KHÔNG chỉnh sửa file hay chạy git commit. Chỉ trả về JSON duy nhất:".into(),
            r#"{"groups":[{"title":"Tên ngắn nhóm","message":"feat: ...","files":["path/a.ts"],"rationale":"Lý do gom nhóm"}]}"#.into(),
            format!("4. Style & ngôn ngữ: {}", style_guidance(req.style.as_deref().unwrap_or("conventional"), req.language.as_deref().unwrap_or("auto"))),
            String::new(),
            format!("Danh sách file hiện có ({}):", files.len()),
            summaries.join("\n"),
            String::new(),
            combined,
        ]
        .join("\n");
        self.progress(&job, &root, "commit-plan", "planning", &format!("{} đang phân tích & chia nhóm atomic commits…", provider.upper()), json!({}));
        let res = Box::pin(self.run(RunInput { provider, model: model.clone(), prompt, work_dir: rs, job_id: job.clone(), claude_auth_mode: auth })).await.and_then(|raw| parse_commit_plan(&raw, &files));
        match res {
            Ok(g) => {
                self.progress(&job, &root, "commit-plan", "done", &format!("Đã đề xuất {} nhóm commit.", g.len()), json!({ "done": true }));
                Ok(json!({ "groups": g, "provider": provider, "model": model }))
            }
            Err(e) => {
                self.progress(&job, &root, "commit-plan", "error", &e.message, json!({ "done": true, "error": e.message }));
                Err(e)
            }
        }
    }

    pub async fn resolve_conflict(&self, dir: &str, file: &str, req: GitAiRequest) -> Result<ResolveResult> {
        let root = repo_root(dir).await.ok_or_else(|| AppError::new("NOT_A_REPO", "Không phải Git repository"))?;
        let norm = file.replace('\\', "/");
        let conflicts = collect_conflicts(&root).await;
        let Some(target) = conflicts.into_iter().find(|c| c.file_path.replace('\\', "/") == norm) else {
            fail!("NOT_FOUND", "Không tìm thấy file đang xung đột: {file}");
        };
        match target.conflict_kind {
            Some("binary") => fail!("UNSUPPORTED", "File \"{file}\" là file nhị phân — hãy chọn thủ công Ours hoặc Theirs."),
            Some("delete-modify") => fail!("UNSUPPORTED", "File \"{file}\" là xung đột Delete/Modify — hãy chọn giữ hoặc xóa file thủ công."),
            _ => {}
        }
        let job = Self::job_id(&req, "git-ai-conflict");
        self.cancelled.lock().remove(&job);
        let (provider, model, auth) = self.pick(&req).await?;
        let (head, inc) = futures::join!(git(&root, &["log", "-n", "3", "--oneline", "HEAD"]), git(&root, &["log", "-n", "3", "--oneline", "MERGE_HEAD"]));
        let op = req.operation.clone().filter(|o| o != "none").map(|o| o.to_uppercase()).unwrap_or_else(|| "MERGE".into());
        let base = target.base_content.clone().filter(|b| !b.is_empty()).map(|b| format!("\n=== BASE (tổ tiên chung :1:) ===\n{}\n", take(&b, 14_000))).unwrap_or_default();
        let build = |retry: Option<&str>| -> String {
            [
                format!(
                    "Hãy giải quyết xung đột {op} cho file `{}` ({} → {}).",
                    target.file_path,
                    req.source_branch.clone().unwrap_or_else(|| "incoming".into()),
                    req.target_branch.clone().unwrap_or_else(|| "HEAD".into())
                ),
                "QUAN TRỌNG: KHÔNG tự chỉnh sửa file trên đĩa và KHÔNG chạy lệnh git. Chỉ đọc ngữ cảnh dưới đây và trả về kết quả theo đúng định dạng sau:".into(),
                "<meta>".into(),
                r#"{"confidence":"high|medium|low","explanation":"Giải thích ngắn bằng tiếng Việt cách đã hợp nhất","decisions":["Quyết định 1","Quyết định 2"]}"#.into(),
                "</meta>".into(),
                "<resolved_file>".into(),
                "...toàn bộ nội dung file sau khi hợp nhất sạch sẽ, KHÔNG còn bất kỳ marker <<<<<<< / ||||||| / ======= / >>>>>>> nào...".into(),
                "</resolved_file>".into(),
                String::new(),
                "Nguyên tắc hợp nhất:".into(),
                "- Giữ lại đầy đủ logic, import, type, hàm và hành vi hợp lệ của cả hai bên; không làm mất code của bên nào nếu không thật sự thay thế nhau.".into(),
                "- Giữ nguyên cấu trúc, indent và các phần không xung đột trong file.".into(),
                "- Đánh giá confidence = \"high\" chỉ khi hợp nhất rõ ràng không mơ hồ; dùng \"medium\" hoặc \"low\" nếu hai bên sửa cùng một logic mâu thuẫn nhau.".into(),
                retry.map(|r| format!("\nLƯU Ý SỬA LỖI LẦN TRƯỚC: {r}")).unwrap_or_default(),
                if head.ok() && !head.stdout.trim().is_empty() { format!("\nCommit gần đây của HEAD (Ours):\n{}", head.stdout.trim()) } else { String::new() },
                if inc.ok() && !inc.stdout.trim().is_empty() { format!("\nCommit gần đây của nhánh đến (Theirs):\n{}", inc.stdout.trim()) } else { String::new() },
                base.clone(),
                format!("\n=== OURS (:2:) ===\n{}", take(&target.ours_content, 18_000)),
                format!("\n=== THEIRS (:3:) ===\n{}", take(&target.theirs_content, 18_000)),
                format!("\n=== FILE HIỆN TẠI CÓ MARKERS ===\n{}", take(&target.merged_content, 24_000)),
            ]
            .join("\n")
        };
        self.progress(&job, &root, "resolve-conflict", "resolving", &format!("{} đang phân tích & hợp nhất {}…", provider.upper(), target.file_path), json!({ "currentFile": target.file_path }));
        let rs = root.to_string_lossy().to_string();
        let mk = |prompt: String| RunInput { provider, model: model.clone(), prompt, work_dir: rs.clone(), job_id: job.clone(), claude_auth_mode: auth.clone() };
        let mut parsed = parse_conflict_resolution(&Box::pin(self.run(mk(build(None)))).await?)?;
        let mut remaining = count_markers(&parsed.resolved_content);
        if remaining > 0 || parsed.resolved_content.trim().is_empty() {
            let hint = if remaining > 0 {
                format!("Kết quả trước vẫn còn {remaining} dòng conflict marker (<<<<<<< / ======= / >>>>>>>). Hãy xuất toàn bộ nội dung file sạch 100% không còn marker.")
            } else {
                "Kết quả trước bị rỗng. Hãy xuất toàn bộ nội dung file đã hợp nhất.".into()
            };
            parsed = parse_conflict_resolution(&Box::pin(self.run(mk(build(Some(&hint))))).await?)?;
            remaining = count_markers(&parsed.resolved_content);
        }
        let mut content = normalize_eol_like(&parsed.resolved_content, &target.merged_content);
        if target.merged_content.ends_with('\n') && !content.is_empty() && !content.ends_with('\n') {
            content.push_str(if target.merged_content.contains("\r\n") { "\r\n" } else { "\n" });
        }
        if remaining > 0 {
            fail!("CONFLICT_MARKERS", "AI vẫn để sót {remaining} conflict marker trong {} sau lần thử lại.", target.file_path);
        }
        Ok(ResolveResult {
            file_path: target.file_path,
            resolved_content: content,
            explanation: parsed.explanation,
            confidence: parsed.confidence,
            decisions: parsed.decisions,
            remaining_markers: remaining,
            provider,
            model,
            backup_content: target.merged_content,
            auto_staged: None,
            skipped_reason: None,
        })
    }

    pub async fn resolve_all(&self, dir: &str, req: GitAiRequest) -> Result<Value> {
        let root = repo_root(dir).await.ok_or_else(|| AppError::new("NOT_A_REPO", "Không phải Git repository"))?;
        let rs = root.to_string_lossy().to_string();
        let job = Self::job_id(&req, "git-ai-all");
        self.cancelled.lock().remove(&job);
        let conflicts = collect_conflicts(&root).await;
        let total = conflicts.len();
        let mut results: Vec<ResolveResult> = Vec::new();
        let skipped = |c: &mas_git::types::MergeConflictFile, explanation: String, reason: String| ResolveResult {
            file_path: c.file_path.clone(),
            resolved_content: c.merged_content.clone(),
            explanation,
            confidence: "low".into(),
            decisions: vec![],
            remaining_markers: c.conflict_count.unwrap_or(0),
            provider: req.provider.unwrap_or(ProviderId::Agy),
            model: req.model.clone().unwrap_or_default(),
            backup_content: c.merged_content.clone(),
            auto_staged: Some(false),
            skipped_reason: Some(reason),
        };
        for (i, c) in conflicts.iter().enumerate() {
            if self.cancelled.lock().remove(&job) {
                break;
            }
            self.progress(&job, &root, "resolve-conflict", "resolving", &format!("Đang xử lý ({}/{total}): {}", i + 1, c.file_path), json!({ "currentFile": c.file_path, "completed": i, "total": total }));
            if let Some(kind @ ("binary" | "delete-modify")) = c.conflict_kind {
                let why = if kind == "binary" { "File nhị phân không hỗ trợ AI auto-merge." } else { "Xung đột Delete/Modify cần người dùng chọn giữ hoặc xóa." };
                results.push(skipped(c, why.into(), kind.into()));
                continue;
            }
            match Box::pin(self.resolve_conflict(&rs, &c.file_path, GitAiRequest { job_id: Some(job.clone()), ..req.clone() })).await {
                Ok(mut r) => {
                    let auto = req.auto_stage_high_confidence != Some(false) && r.confidence == "high" && r.remaining_markers == 0;
                    if auto {
                        resolve_file(&rs, &c.file_path, "custom", Some(r.resolved_content.clone()), false).await?;
                    }
                    r.auto_staged = Some(auto);
                    results.push(r);
                }
                Err(e) => {
                    if self.cancelled.lock().remove(&job) {
                        break;
                    }
                    results.push(skipped(c, e.message.clone(), e.message));
                }
            }
        }
        let remaining = collect_conflicts(&root).await;
        self.progress(&job, &root, "resolve-conflict", "done", &format!("Hoàn tất xử lý {}/{total} file xung đột.", results.len()), json!({ "completed": total, "total": total, "done": true }));
        Ok(json!({ "results": results, "remaining": remaining }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsers() {
        assert_eq!(parse_commit_message("```json\n{\"subject\":\"feat: x\",\"body\":\"- a\"}\n```").unwrap().full_message, "feat: x\n\n- a");
        assert_eq!(parse_commit_message("\n\"fix: y\"\nbody").unwrap().subject, "fix: y");
        assert!(parse_commit_message("   ").is_err());
        let g = parse_commit_plan(r#"noise {"groups":[{"message":"feat: a","files":["A.ts","a.ts","x.ts"]}]}"#, &["a.ts".into(), "b.ts".into()]).unwrap();
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].files, vec!["a.ts"]);
        assert_eq!(g[1].files, vec!["b.ts"]);
        let r = parse_conflict_resolution("<meta>{\"confidence\":\"HIGH\",\"decisions\":[\"x\",\"\"]}</meta>\n<resolved_file>\nmerged\n</resolved_file>").unwrap();
        assert_eq!((r.resolved_content.as_str(), r.confidence.as_str(), r.decisions.len()), ("merged", "high", 1));
        assert!(parse_conflict_resolution("nothing").is_err());
        assert!(is_lock_or_generated("web/package-lock.json") && is_lock_or_generated("a.min.js") && !is_lock_or_generated("src/a.ts"));
        assert_eq!(normalize_eol_like("a\nb", "x\r\ny"), "a\r\nb");
        let t = truncate_diff("1 file", &"x".repeat(10_000), 3000);
        assert!(t.contains("Đã cắt bớt"));
    }

    #[tokio::test]
    async fn mock_runner_generates_and_resolves() {
        use mas_git::runner::ck;
        let d = tempfile::tempdir().unwrap();
        let root = mas_core::paths::dunce_canon(d.path()).unwrap();
        for a in [vec!["init", "-q", "-b", "main"], vec!["config", "user.email", "t@e.st"], vec!["config", "user.name", "T"], vec!["config", "commit.gpgsign", "false"], vec!["config", "core.autocrlf", "false"]] {
            ck(&root, &a).await.unwrap();
        }
        std::fs::write(root.join("a.txt"), "base\n").unwrap();
        ck(&root, &["add", "-A"]).await.unwrap();
        ck(&root, &["commit", "-qm", "init"]).await.unwrap();
        ck(&root, &["checkout", "-qb", "o"]).await.unwrap();
        std::fs::write(root.join("a.txt"), "theirs\n").unwrap();
        ck(&root, &["commit", "-qam", "t"]).await.unwrap();
        ck(&root, &["checkout", "-q", "main"]).await.unwrap();
        std::fs::write(root.join("a.txt"), "ours\n").unwrap();
        ck(&root, &["commit", "-qam", "o"]).await.unwrap();
        let _ = git(&root, &["merge", "o"]).await;

        let runner: Runner = Arc::new(|i: RunInput| {
            Box::pin(async move {
                if i.prompt.contains("giải quyết xung đột") {
                    Ok("<meta>{\"confidence\":\"high\"}</meta>\n<resolved_file>\nours+theirs\n</resolved_file>".to_string())
                } else {
                    Ok("{\"subject\":\"chore: x\",\"body\":\"\"}".to_string())
                }
            })
        });
        let ai = GitAi::new(Ctx::for_tests(), Some(runner));
        let rs = root.to_string_lossy().to_string();
        let all = Box::pin(ai.resolve_all(&rs, GitAiRequest::default())).await.unwrap();
        assert_eq!(all["results"][0]["autoStaged"], true);
        assert_eq!(all["remaining"].as_array().unwrap().len(), 0);
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "ours+theirs\n");
        ck(&root, &["commit", "-qm", "merged"]).await.unwrap();
        std::fs::write(root.join("b.txt"), "new\n").unwrap();
        let m = Box::pin(ai.generate_commit_message(&rs, GitAiRequest::default())).await.unwrap();
        assert_eq!(m["subject"], "chore: x");
        assert_eq!(m["source"], "working");
    }
}
