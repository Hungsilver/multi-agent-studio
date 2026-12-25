//! Runs AI turns: checkpoint → handoff prompt → spawn CLI → stream events →
//! checkpoint → persist. Also the Planner → Executor → Reviewer pipeline, with
//! CLI processes kept in a job object and events persisted in batches.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use mas_core::contracts::{SettingsReader, SkillsSource};
use mas_core::{fail, AppError, Ctx, Result};
use mas_proc::JobGroup;
use parking_lot::Mutex;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::oneshot;

use crate::adapters::{adapter, BuildInput, StreamState};
use crate::context::{self, RepoBrief, SkillBrief};
use crate::events::AgentEvent;
use crate::model::*;
use crate::providers::ProviderId;
use crate::store::{EventWriter, NewTurn, Store, TurnCompletion};

#[derive(Default, Clone)]
pub struct TurnParams {
    pub session_id: String,
    pub prompt: String,
    pub provider: Option<ProviderId>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    pub attachments: Vec<Attachment>,
    pub prompt_override: Option<String>,
    pub initial_events: Vec<AgentEvent>,
    pub plan_executor_hint: Option<(ProviderId, String)>,
}

pub struct TurnHandle {
    pub turn_id: String,
    pub completion: oneshot::Receiver<(String, String)>,
}

struct Job {
    pid: Option<u32>,
    stopped: Arc<AtomicBool>,
}

pub struct Orchestrator {
    ctx: Arc<Ctx>,
    pub store: Store,
    writer: Arc<EventWriter>,
    running: Mutex<HashMap<String, Job>>,
    starting: Mutex<HashSet<String>>,
    cancelled_pipelines: Mutex<HashSet<String>>,
    cancel_epoch: Mutex<HashMap<String, u64>>,
    jobs: JobGroup,
}

const NEW_TITLE: &str = "Phiên làm việc mới";

/// Working directory of a session. A session bound to a worktree that no
/// longer exists must NOT fall back to the main repo (it would write there).
pub fn session_work_dir(s: &Session) -> Result<PathBuf> {
    if let Some(w) = &s.worktree_path {
        if !is_linked_worktree(Path::new(w)) {
            fail!(
                "WORKTREE_MISSING",
                "Worktree của phiên không còn tồn tại: {w}{}. Để tránh ghi nhầm vào repo gốc, thao tác đã bị dừng — hãy tạo lại worktree hoặc mở phiên mới.",
                s.worktree_branch.as_ref().map(|b| format!(" (nhánh {b})")).unwrap_or_default()
            );
        }
        return Ok(PathBuf::from(w));
    }
    Ok(PathBuf::from(&s.workspace_path))
}

/// A linked worktree has a `.git` *file* pointing at its admin dir in the main
/// repo. A plain folder recreated at the old path does not, and git would then
/// resolve the parent repo instead, so it must not count as the worktree.
fn is_linked_worktree(dir: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(dir.join(".git")) else { return false };
    let Some(gitdir) = text.lines().next().and_then(|l| l.strip_prefix("gitdir:")).map(str::trim) else { return false };
    let gitdir = Path::new(gitdir);
    let gitdir = if gitdir.is_absolute() { gitdir.to_path_buf() } else { dir.join(gitdir) };
    gitdir.join("HEAD").is_file()
}

impl Orchestrator {
    pub fn new(ctx: Arc<Ctx>, store: Store) -> Arc<Self> {
        let writer = EventWriter::new(store.clone());
        Arc::new(Self {
            ctx,
            store,
            writer,
            running: Mutex::default(),
            starting: Mutex::default(),
            cancelled_pipelines: Mutex::default(),
            cancel_epoch: Mutex::default(),
            jobs: JobGroup::new(),
        })
    }

    pub fn running_ids(&self) -> HashSet<String> {
        let mut s: HashSet<String> = self.running.lock().keys().cloned().collect();
        s.extend(self.starting.lock().iter().cloned());
        s
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.running.lock().contains_key(id) || self.starting.lock().contains(id)
    }

    fn status(&self, session_id: &str, status: &str) {
        self.ctx.events.emit("ai:status", json!({ "sessionId": session_id, "status": status }));
    }

    fn emit(&self, session_id: &str, turn_id: &str, ev: AgentEvent) {
        self.writer.push(turn_id, ev.clone());
        self.ctx.events.emit("ai:event", json!({ "sessionId": session_id, "turnId": turn_id, "event": ev }));
    }

    async fn settings(&self) -> Value {
        match self.ctx.get::<dyn SettingsReader>() {
            Some(s) => s.settings().await.unwrap_or_default(),
            None => mas_core::studio::default_settings(),
        }
    }

    fn skills(&self, dir: &Path) -> Vec<SkillBrief> {
        self.ctx
            .get::<dyn SkillsSource>()
            .map(|s| s.list(dir).into_iter().map(|k| SkillBrief { id: k.id, name: k.name, body: k.body }).collect())
            .unwrap_or_default()
    }

    // ------------------------------------------------------------- compact

    pub async fn compact(&self, session_id: &str, trigger: &str) -> Result<CompactResult> {
        if trigger == "manual" && self.is_running(session_id) {
            fail!("BUSY", "Phiên đang chạy — hãy dừng trước khi nén ngữ cảnh.");
        }
        let s = self.store.require_session(session_id, false).await?;
        let turns = self.store.list_turns(session_id).await?;
        let memory = self.store.memory(session_id).await?;
        let dir = s.worktree_path.clone().filter(|w| Path::new(w).exists()).unwrap_or_else(|| s.workspace_path.clone());
        let skills_chars: usize = self
            .skills(Path::new(&dir))
            .iter()
            .filter(|k| memory.active_skill_ids.contains(&k.id) || memory.active_skill_ids.contains(&k.name))
            .map(|k| k.body.chars().count())
            .sum();
        let before = context::estimate_usage(s.provider, &s.model, &turns, &memory, skills_chars);
        let patch = context::compact_from_turns(&memory, &turns);
        let count = turns.iter().filter(|t| t.status == "completed" && t.turn_index > memory.compacted_up_to_turn_index).count() as u32;
        let updated = self.store.update_memory(session_id, patch).await?;
        let states = self.store.reset_states_for_compact(session_id, updated.compacted_up_to_turn_index).await?;
        let after = context::estimate_usage(s.provider, &s.model, &turns, &updated, skills_chars);
        Ok(CompactResult {
            memory: updated,
            provider_states: states,
            compacted_turns_count: count,
            before_tokens: before.used_tokens,
            after_tokens: after.used_tokens,
            trigger: trigger.into(),
        })
    }

    // ---------------------------------------------------------- send prompt

    pub async fn send_prompt(self: &Arc<Self>, req: SendPromptRequest) -> Result<String> {
        self.cancelled_pipelines.lock().remove(&req.session_id);
        let orch = req.orchestrator.clone().filter(|o| o.enabled);
        let base = TurnParams {
            session_id: req.session_id.clone(),
            prompt: req.prompt.clone(),
            provider: req.provider,
            model: req.model.clone(),
            effort: req.effort.clone(),
            permission_mode: req.permission_mode.clone(),
            attachments: req.attachments.clone(),
            ..Default::default()
        };
        let Some(o) = orch else {
            return Ok(self.execute(base).await?.turn_id);
        };
        let task = req.prompt.trim().to_string();
        let planner = o.planner_provider.unwrap_or(ProviderId::Claude);
        let executor = o.executor_provider.unwrap_or(ProviderId::Codex);
        let (pm, em) = (o.planner_model.clone(), o.executor_model.clone());
        let tag = |p: ProviderId, m: &str, sep: &str| if m.is_empty() { p.upper() } else { format!("{}{sep}{m}", p.upper()) };
        let planner_prompt = [
            "[CHẾ ĐỘ ORCHESTRATOR — GIAI ĐOẠN 1: LẬP KẾ HOẠCH]".to_string(),
            "Hãy phân tích yêu cầu dưới đây, khảo sát nhanh mã nguồn liên quan trong workspace và lập kế hoạch triển khai chi tiết từng bước (các file cần tạo/sửa, rủi ro, tiêu chí kiểm chứng).".into(),
            "Ở chế độ Plan này, CHỈ sử dụng các công cụ đọc/tìm kiếm file (`read_file`, `list_dir`, `grep_search`, `find_by_name`...); KHÔNG gọi lệnh shell/terminal (`run_command`/Bash) để tránh bị chặn quyền khi lập kế hoạch.".into(),
            format!("KHÔNG tự chỉnh sửa file ở bước này — Executor ({}) sẽ đảm nhiệm thực thi ngay sau bản kế hoạch của bạn.", tag(executor, &em, " / ")),
            format!("\nYêu cầu của người dùng:\n{task}"),
        ]
        .join("\n");
        let phase = |phase: &str, p: ProviderId, m: &str, summary: String| AgentEvent::OrchestratorPhase {
            phase: phase.into(),
            provider: p.as_str().into(),
            model: (!m.is_empty()).then(|| m.to_string()),
            summary,
        };
        let p1 = self
            .execute(TurnParams {
                prompt: task.clone(),
                prompt_override: Some(planner_prompt),
                provider: Some(planner),
                model: Some(pm.clone()),
                permission_mode: Some("plan".into()),
                plan_executor_hint: (!o.auto_execute).then(|| (executor, em.clone())),
                initial_events: vec![phase("planning", planner, &pm, format!("Planner ({}) đang khảo sát & lập kế hoạch triển khai…", tag(planner, &pm, " · ")))],
                ..base.clone()
            })
            .await?;
        let turn_id = p1.turn_id.clone();
        let me = self.clone();
        let sid = req.session_id.clone();
        tokio::spawn(async move {
            let run = async {
                let Ok((st1, plan)) = p1.completion.await else { return Ok(()) };
                if me.cancelled_pipelines.lock().contains(&sid) || st1 != "completed" || !o.auto_execute {
                    return Ok(());
                }
                let exec_mode = match base.permission_mode.as_deref() {
                    Some("plan") | None => "edit".to_string(),
                    Some(m) => m.to_string(),
                };
                let plan_block = if plan.is_empty() { String::new() } else { format!("\n<approved_plan>\n{}\n</approved_plan>\n", crate::events::take(&plan, 6000)) };
                let exec_prompt = [
                    "[CHẾ ĐỘ ORCHESTRATOR — GIAI ĐOẠN 2: THỰC THI]".to_string(),
                    "Kế hoạch đã được Planner chốt bên trên:".into(),
                    plan_block,
                    format!("Hãy triển khai đầy đủ, sạch sẽ các thay đổi code cần thiết cho yêu cầu: \"{task}\". Sau khi sửa xong, hãy chạy kiểm tra nhanh (typecheck/test nếu có) để đảm bảo không lỗi."),
                ]
                .join("\n");
                let p2 = me
                    .execute(TurnParams {
                        session_id: sid.clone(),
                        prompt: format!("Thực thi kế hoạch: {task}"),
                        prompt_override: Some(exec_prompt),
                        provider: Some(executor),
                        model: Some(em.clone()),
                        effort: base.effort.clone(),
                        permission_mode: Some(exec_mode),
                        initial_events: vec![phase("executing", executor, &em, format!("Executor ({}) đang thực thi theo kế hoạch…", tag(executor, &em, " · ")))],
                        ..Default::default()
                    })
                    .await?;
                let Ok((st2, _)) = p2.completion.await else { return Ok(()) };
                if me.cancelled_pipelines.lock().contains(&sid) || st2 != "completed" || !o.verify_after_execute {
                    return Ok(());
                }
                let verify = [
                    "[CHẾ ĐỘ ORCHESTRATOR — GIAI ĐOẠN 3: KIỂM DUYỆT KẾT QUẢ]".to_string(),
                    format!("Executor vừa hoàn tất triển khai cho yêu cầu: \"{task}\"."),
                    "Hãy kiểm tra lại `git status`, `git diff` và rà soát tính đầy đủ, bug tiềm ẩn hoặc thiếu sót so với kế hoạch ban đầu (chỉ đọc & báo cáo, không sửa file).".into(),
                ]
                .join("\n");
                let p3 = me
                    .execute(TurnParams {
                        session_id: sid.clone(),
                        prompt: format!("Kiểm duyệt kết quả: {task}"),
                        prompt_override: Some(verify),
                        provider: Some(planner),
                        model: Some(pm.clone()),
                        effort: base.effort.clone(),
                        permission_mode: Some("plan".into()),
                        initial_events: vec![phase("verifying", planner, &pm, format!("Planner ({}) đang kiểm duyệt thay đổi & đối chiếu kế hoạch…", planner.upper()))],
                        ..Default::default()
                    })
                    .await?;
                let _ = p3.completion.await;
                Ok::<(), AppError>(())
            };
            if let Err(e) = run.await {
                if e.code == "CANCELLED" {
                    me.status(&sid, "idle");
                } else {
                    tracing::error!("orchestrator pipeline: {}", e.message);
                    me.status(&sid, "error");
                }
            }
        });
        Ok(turn_id)
    }

    /// Start one turn; resolves once the CLI is running.
    pub async fn execute(self: &Arc<Self>, p: TurnParams) -> Result<TurnHandle> {
        let sid = p.session_id.clone();
        {
            let mut starting = self.starting.lock();
            if self.running.lock().contains_key(&sid) || starting.contains(&sid) {
                fail!("BUSY", "Phiên này đang xử lý, hãy chờ xong hoặc bấm Dừng.");
            }
            starting.insert(sid.clone());
        }
        let epoch = *self.cancel_epoch.lock().get(&sid).unwrap_or(&0);
        self.status(&sid, "running");
        let res = self.start_turn(p, epoch).await;
        self.starting.lock().remove(&sid);
        if res.is_err() {
            self.status(&sid, "idle");
        }
        res
    }

    fn cancelled(&self, sid: &str, epoch: u64) -> bool {
        *self.cancel_epoch.lock().get(sid).unwrap_or(&0) != epoch
    }

    async fn start_turn(self: &Arc<Self>, p: TurnParams, epoch: u64) -> Result<TurnHandle> {
        let cancelled_err = || AppError::new("CANCELLED", "Đã dừng trước khi AI bắt đầu chạy.");
        let s = self.store.require_session(&p.session_id, true).await?;
        let target = p.provider.unwrap_or(s.provider);
        let mut model = p.model.clone().unwrap_or_else(|| s.model.clone());
        let effort = p.effort.clone().unwrap_or_else(|| s.effort.clone());
        let mode = p.permission_mode.clone().unwrap_or_else(|| s.permission_mode.clone());
        let mut codex_notice = None;
        if target == ProviderId::Codex {
            let (m, why) = crate::cli::effective_codex_model(&model, &crate::cli::codex_home());
            if why.is_some() {
                model = m;
                codex_notice = why;
            }
        }
        let provider_changed = s.provider != target;
        let settings = self.settings().await;
        let override_path = settings.pointer(&format!("/cliOverrides/{}", target.as_str())).and_then(Value::as_str).map(String::from);
        let Some(cli) = crate::cli::resolve(target, override_path.as_deref()) else {
            fail!("CLI_NOT_FOUND", "Chưa tìm thấy CLI cho {target}. Kiểm tra lại trong Cài đặt → Chẩn đoán CLI.");
        };
        let raw_dir = session_work_dir(&s)?;
        if !raw_dir.exists() {
            fail!("NOT_FOUND", "Thư mục làm việc không tồn tại: {}", raw_dir.display());
        }
        let work_dir = mas_core::paths::dunce_canon(&raw_dir).unwrap_or(raw_dir);
        let wd = work_dir.to_string_lossy().to_string();

        let pre_tree = mas_git::checkpoint::capture(&wd).await;
        if self.cancelled(&s.id, epoch) {
            return Err(cancelled_err());
        }
        let sum = mas_git::status::summary(&wd, false).await;
        let repo = RepoBrief { is_repo: sum.is_repo, branch: sum.branch, added: sum.added_lines, deleted: sum.deleted_lines, untracked: sum.untracked_count };

        let mut memory = self.store.memory(&s.id).await?;
        let turns = self.store.list_turns(&s.id).await?;
        let skills: Vec<SkillBrief> = self
            .skills(&work_dir)
            .into_iter()
            .filter(|k| memory.active_skill_ids.contains(&k.id) || memory.active_skill_ids.contains(&k.name))
            .collect();
        let skills_chars: usize = skills.iter().map(|k| k.body.chars().count()).sum();
        let mut initial = p.initial_events.clone();

        if settings.get("autoCompactEnabled").and_then(Value::as_bool).unwrap_or(true) {
            let usage = context::estimate_usage(target, &model, &turns, &memory, skills_chars);
            let threshold = settings.get("autoCompactThreshold").and_then(Value::as_f64).filter(|t| *t > 0.0).unwrap_or(80.0).clamp(50.0, 98.0);
            if usage.active_turns >= 2 && usage.percent >= threshold {
                let c = self.compact(&s.id, "auto").await?;
                memory = c.memory.clone();
                initial.insert(
                    0,
                    AgentEvent::ContextCompacted {
                        trigger: "auto".into(),
                        compacted_turns_count: c.compacted_turns_count,
                        before_tokens: c.before_tokens,
                        after_tokens: c.after_tokens,
                        threshold_percent: Some(threshold as u32),
                    },
                );
            }
        }
        let target_state = self.store.provider_state(&s.id, target).await?;

        let mut att_texts = Vec::new();
        let mut images = Vec::new();
        for a in &p.attachments {
            match (a.kind.as_str(), &a.path, &a.content) {
                ("image", Some(path), _) => {
                    images.push(path.clone());
                    att_texts.push(format!("[Ảnh đính kèm: {path}]"));
                }
                ("file", Some(path), _) => att_texts.push(format!("[File workspace: {path}]")),
                ("folder", Some(path), _) => att_texts.push(format!("[Thư mục workspace: {path}]")),
                ("diff", _, _) => {
                    if let Some(root) = mas_git::runner::repo_root(&wd).await {
                        let d = mas_git::runner::git(&root, &["diff", "HEAD"]).await;
                        att_texts.push(format!("<git_diff>\n{}\n</git_diff>", crate::events::take(&d.stdout, 12_000)));
                    }
                }
                ("terminal", _, Some(c)) => {
                    let chars: Vec<char> = c.chars().collect();
                    att_texts.push(format!("<terminal_output>\n{}\n</terminal_output>", chars[chars.len().saturating_sub(8000)..].iter().collect::<String>()));
                }
                _ => {}
            }
        }
        let body = p.prompt_override.clone().unwrap_or_else(|| p.prompt.clone()).trim().to_string();
        let with_att = if att_texts.is_empty() { body } else { format!("{body}\n\n{}", att_texts.join("\n")) };
        let handoff = context::build_handoff(target, &memory, &turns, target_state.as_ref(), &skills, Some(&repo), &with_att);

        if self.cancelled(&s.id, epoch) {
            return Err(cancelled_err());
        }
        let mut title = s.title.clone();
        if turns.is_empty() && (s.title == NEW_TITLE || s.title.trim().is_empty()) {
            let first = p.prompt.trim().split('\n').next().unwrap_or("").trim_end_matches('\r').to_string();
            let first = if first.is_empty() { "Phiên mới".to_string() } else { first };
            title = if first.chars().count() > 64 { format!("{}…", crate::events::take(&first, 64)) } else { first };
        }
        let target_psid = match target_state.as_ref().and_then(|t| t.provider_session_id.clone()) {
            Some(x) => Some(x),
            None if !provider_changed => s.provider_session_id.clone(),
            None => None,
        };
        self.store
            .update_session(
                &s.id,
                SessionPatch {
                    title: Some(title.clone()),
                    provider: Some(target),
                    provider_session_id: Some(target_psid.clone()),
                    model: Some(model.clone()),
                    effort: Some(effort.clone()),
                    permission_mode: Some(mode.clone()),
                    pinned: None,
                },
            )
            .await?;
        if memory.goal.trim().is_empty() {
            self.store.update_memory(&s.id, MemoryPatch { goal: Some(title.clone()), ..Default::default() }).await?;
        }
        let turn = self
            .store
            .create_turn(NewTurn {
                session_id: s.id.clone(),
                provider: target,
                model: model.clone(),
                user_prompt: p.prompt.trim().into(),
                attachments: p.attachments.clone(),
                pre_tree_hash: pre_tree,
                status: "running".into(),
            })
            .await?;
        for ev in initial {
            self.emit(&s.id, &turn.id, ev);
        }
        let last_completed = turns.iter().rev().find(|t| t.status == "completed");
        if let Some(last) = last_completed.filter(|l| handoff.is_handoff && l.provider != target) {
            self.emit(
                &s.id,
                &turn.id,
                AgentEvent::Handoff {
                    from_provider: last.provider.as_str().into(),
                    to_provider: target.as_str().into(),
                    synced_turns_count: handoff.unsynced as u32,
                    summary: format!("Đã đồng bộ {} lượt ngữ cảnh + Session Memory sang {}.", handoff.unsynced, target.upper()),
                },
            );
        }
        if let Some(n) = codex_notice {
            self.emit(&s.id, &turn.id, AgentEvent::thinking(format!("[Codex model auto-select] {n}\n")));
        }

        let ad = adapter(target);
        let spec = ad.build_headless(&BuildInput {
            mode: mode.clone(),
            model: model.clone(),
            effort,
            provider_session_id: target_psid.clone(),
            prompt: handoff.prompt,
            image_paths: images,
            extra_dirs: vec![],
            claude_auth_mode: settings.get("claudeAuthMode").and_then(Value::as_str).unwrap_or("env").into(),
            work_dir: Some(wd.clone()),
        });
        let unset: Vec<&str> = spec.unset_env.iter().map(String::as_str).collect();
        let mut cmd = tokio::process::Command::new(&cli.file);
        cmd.args(&cli.args_prefix).args(&spec.args).current_dir(&work_dir).env_clear().envs(mas_proc::enriched_env(&unset));
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(mas_proc::CREATE_NO_WINDOW);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.emit(&s.id, &turn.id, AgentEvent::error(format!("Không khởi chạy được CLI: {e}")));
                let _ = self.writer.flush().await;
                self.store.complete_turn(&turn.id, TurnCompletion { status: "error".into(), ..Default::default() }).await?;
                fail!("SPAWN", "Không khởi chạy được CLI: {e}");
            }
        };
        let pid = child.id();
        if let Some(pid) = pid {
            self.jobs.assign(pid);
        }
        let stopped = Arc::new(AtomicBool::new(false));
        self.running.lock().insert(s.id.clone(), Job { pid, stopped: stopped.clone() });
        self.status(&s.id, "running");

        if let Some(mut stdin) = child.stdin.take() {
            let data = spec.stdin.clone();
            tokio::spawn(async move {
                let _ = stdin.write_all(data.as_bytes()).await;
                let _ = stdin.shutdown().await;
            });
        }
        let stdout = child.stdout.take().expect("piped");
        let mut stderr = child.stderr.take().expect("piped");
        let stderr_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            let _ = stderr.read_to_end(&mut buf).await;
            String::from_utf8_lossy(&buf).into_owned()
        });

        let (tx, rx) = oneshot::channel();
        let me = self.clone();
        let started = Instant::now();
        let ctx_turn = turn.clone();
        tokio::spawn(async move {
            let sid = ctx_turn.session_id.clone();
            let tid = ctx_turn.id.clone();
            let mut st = StreamState::default();
            let mut text = String::new();
            let mut active_psid = target_psid;
            let mut cost_base = conversation_cost(&turns, active_psid.as_deref());
            // (duration_ms, input_tokens, output_tokens, cost_usd, is_error) from the turn's result event.
            #[allow(clippy::type_complexity)]
            let mut meta: Option<(u64, Option<u64>, Option<u64>, Option<f64>, bool)> = None;
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                for mut ev in ad.parse_line(&line, &mut st) {
                    match &mut ev {
                        AgentEvent::SessionInit { provider_session_id, .. } => {
                            cost_base = conversation_cost(&turns, Some(provider_session_id));
                            active_psid = Some(provider_session_id.clone());
                            let _ = me
                                .store
                                .update_session(&sid, SessionPatch { provider_session_id: Some(active_psid.clone()), ..Default::default() })
                                .await;
                            let _ = me.store.upsert_provider_state(&sid, target, active_psid.clone(), ctx_turn.turn_index).await;
                        }
                        AgentEvent::TextDelta { text: t } => text.push_str(t),
                        AgentEvent::TurnComplete { duration_ms, input_tokens, output_tokens, cost_usd, is_error, .. } => {
                            // A smaller total means the CLI started counting again.
                            *cost_usd = cost_usd.map(|c| if c >= cost_base { c - cost_base } else { c });
                            meta = Some((*duration_ms, *input_tokens, *output_tokens, *cost_usd, *is_error));
                        }
                        _ => {}
                    }
                    me.emit(&sid, &tid, ev);
                }
            }
            let code = child.wait().await.ok().and_then(|s| s.code()).unwrap_or(-1);
            let stderr_text = stderr_task.await.unwrap_or_default();
            let was_stopped = stopped.load(Ordering::SeqCst);
            // A short answer in plan mode is an answer, not a plan to approve.
            let is_plan = p.plan_executor_hint.is_some() || text.lines().filter(|l| !l.trim().is_empty()).count() >= 3;
            if mode == "plan" && !was_stopped && is_plan && text.trim().chars().count() > 80 {
                me.emit(
                    &sid,
                    &tid,
                    AgentEvent::PlanProposed {
                        title: "Kế hoạch đề xuất".into(),
                        markdown: text.trim().into(),
                        executor_provider: p.plan_executor_hint.as_ref().map(|h| h.0.as_str().to_string()),
                        executor_model: p.plan_executor_hint.as_ref().map(|h| h.1.clone()),
                    },
                );
            }
            let is_err_meta = meta.map(|m| m.4).unwrap_or(false);
            let status = if was_stopped {
                "stopped"
            } else if code != 0 || is_err_meta {
                if code != 0 {
                    let f = ad.format_process_error(code, &stderr_text);
                    me.emit(&sid, &tid, AgentEvent::Error { message: f.message, hint: f.hint });
                }
                "error"
            } else {
                "completed"
            };
            let post = mas_git::checkpoint::current_tree(&wd).await;
            let _ = me.writer.flush().await;
            let elapsed = started.elapsed().as_millis() as i64;
            let completion = TurnCompletion {
                status: status.into(),
                post_tree_hash: post,
                duration_ms: Some(meta.map(|m| m.0 as i64).filter(|d| *d > 0).unwrap_or(elapsed)),
                input_tokens: meta.and_then(|m| m.1).map(|v| v as i64),
                output_tokens: meta.and_then(|m| m.2).map(|v| v as i64),
                cost_usd: meta.and_then(|m| m.3),
            };
            if let Err(e) = me.store.complete_turn(&tid, completion).await {
                tracing::error!("complete_turn: {}", e.message);
            }
            if status != "error" {
                let _ = me.store.upsert_provider_state(&sid, target, active_psid, ctx_turn.turn_index).await;
            }
            if let Ok(Some(t)) = me.store.get_turn(&tid).await {
                let found = context::key_files(&t);
                if !found.is_empty() {
                    if let Ok(mem) = me.store.memory(&sid).await {
                        let mut merged = context::dedupe(mem.key_files.into_iter().chain(found));
                        merged.truncate(30);
                        let _ = me.store.update_memory(&sid, MemoryPatch { key_files: Some(merged), ..Default::default() }).await;
                    }
                }
            }
            // Release the session only after the turn is fully saved.
            me.running.lock().remove(&sid);
            me.status(&sid, if status == "error" { "error" } else { "idle" });
            me.ctx.events.emit("ai:turnFinished", json!({ "sessionId": sid, "sessionTitle": title, "provider": target, "status": status }));
            let _ = tx.send((status.to_string(), text.trim().to_string()));
        });
        Ok(TurnHandle { turn_id: turn.id, completion: rx })
    }

    pub async fn stop(&self, session_id: &str) {
        self.cancelled_pipelines.lock().insert(session_id.to_string());
        *self.cancel_epoch.lock().entry(session_id.to_string()).or_insert(0) += 1;
        let job = self.running.lock().get(session_id).map(|j| (j.pid, j.stopped.clone()));
        if let Some((pid, stopped)) = job {
            stopped.store(true, Ordering::SeqCst);
            if let Some(pid) = pid {
                tokio::task::spawn_blocking(move || mas_proc::kill_tree(pid));
            }
        }
    }

    pub async fn stop_all(&self) {
        let ids: Vec<String> = self.running.lock().keys().cloned().collect();
        for id in ids {
            self.stop(&id).await;
        }
        self.jobs.terminate();
        let _ = self.writer.flush().await;
    }

    pub async fn flush(&self) -> Result<()> {
        self.writer.flush().await
    }

    pub fn writer(&self) -> &Arc<EventWriter> {
        &self.writer
    }
}

/// Claude reports the total of the resumed conversation, not of the turn: this is what earlier turns already used.
fn conversation_cost(turns: &[crate::model::Turn], psid: Option<&str>) -> f64 {
    let Some(psid) = psid else { return 0.0 };
    turns
        .iter()
        .rev()
        .filter(|t| t.events.iter().any(|e| matches!(&e.event, AgentEvent::SessionInit { provider_session_id, .. } if provider_session_id == psid)))
        .flat_map(|t| t.events.iter().rev())
        .find_map(|e| match &e.event {
            AgentEvent::TurnComplete { cost_usd, session_cost_usd, .. } => session_cost_usd.or(*cost_usd),
            _ => None,
        })
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversation_cost_uses_the_last_total_of_the_same_conversation() {
        let turn = |psid: &str, events: Vec<AgentEvent>| crate::model::Turn {
            id: "t".into(),
            session_id: "s".into(),
            turn_index: 1,
            provider: ProviderId::Claude,
            model: String::new(),
            user_prompt: String::new(),
            attachments: vec![],
            pre_tree_hash: None,
            post_tree_hash: None,
            untracked_backup_id: None,
            status: "completed".into(),
            duration_ms: None,
            input_tokens: None,
            output_tokens: None,
            cost_usd: None,
            events: std::iter::once(AgentEvent::init(psid))
                .chain(events)
                .map(|event| crate::model::StoredEvent { id: 1, turn_id: "t".into(), seq: 1, event, created_at: String::new() })
                .collect(),
            created_at: String::new(),
        };
        let done = |cost: f64, total: Option<f64>| {
            let mut v = json!({ "type": "turn.complete", "durationMs": 1, "isError": false, "costUsd": cost });
            if let Some(t) = total {
                v["sessionCostUsd"] = json!(t);
            }
            serde_json::from_value::<AgentEvent>(v).unwrap()
        };
        // The stopped turn reports no cost; the next one looks past it.
        let turns = [turn("a", vec![done(0.15, Some(0.15))]), turn("a", vec![done(0.01, Some(0.16))]), turn("a", vec![]), turn("b", vec![done(9.0, None)])];
        assert_eq!(conversation_cost(&turns, Some("a")), 0.16);
        assert_eq!(conversation_cost(&turns, Some("b")), 9.0);
        assert_eq!(conversation_cost(&turns, Some("new")), 0.0);
        assert_eq!(conversation_cost(&turns, None), 0.0);
    }

    fn session(worktree: Option<&str>) -> Session {
        Session {
            id: "s".into(),
            workspace_id: "w".into(),
            workspace_path: "C:/repo".into(),
            provider: ProviderId::Claude,
            provider_session_id: None,
            title: String::new(),
            model: String::new(),
            effort: "medium".into(),
            permission_mode: "edit".into(),
            worktree_path: worktree.map(String::from),
            worktree_branch: Some("ai/x".into()),
            worktree_base_branch: None,
            pinned: false,
            status: "idle".into(),
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    #[test]
    fn missing_worktree_never_falls_back_to_main_repo() {
        let e = session_work_dir(&session(Some("Z:/gone/worktree"))).unwrap_err();
        assert_eq!(e.code, "WORKTREE_MISSING");
        assert!(e.message.contains("ai/x"));
        assert_eq!(session_work_dir(&session(None)).unwrap(), PathBuf::from("C:/repo"));
    }

    #[test]
    fn recreated_plain_folder_is_not_the_worktree() {
        let d = tempfile::tempdir().unwrap();
        let wt = d.path().join("wt");
        std::fs::create_dir_all(&wt).unwrap();
        let path = wt.to_string_lossy().to_string();
        assert_eq!(session_work_dir(&session(Some(&path))).unwrap_err().code, "WORKTREE_MISSING");

        let admin = d.path().join("main/.git/worktrees/wt");
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        assert_eq!(session_work_dir(&session(Some(&path))).unwrap_err().code, "WORKTREE_MISSING", "admin dir pruned");
        std::fs::write(admin.join("HEAD"), "ref: refs/heads/ai/x\n").unwrap();
        assert_eq!(session_work_dir(&session(Some(&path))).unwrap(), wt);
    }
}
