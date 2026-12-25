//! AI Workstation module.

pub mod adapters;
pub mod cli;
pub mod context;
pub mod events;
pub mod gitai;
pub mod model;
pub mod orchestrator;
pub mod providers;
pub mod quota;
pub mod store;
pub mod transcript;

use std::path::PathBuf;
use std::sync::Arc;

use mas_core::contracts::{SettingsReader, TerminalSpec, Terminals, Workspaces};
use mas_core::{fail, route, AppError, Ctx, Migration, Module, Result, Router};
use serde_json::{json, Value};

use crate::gitai::{GitAi, GitAiRequest};
use crate::model::*;
use crate::orchestrator::{session_work_dir, Orchestrator};
use crate::providers::ProviderId;
use crate::store::{NewSession, NewTurn, Store, TurnCompletion};

pub struct AiModule {
    ctx: Arc<Ctx>,
    pub orch: Arc<Orchestrator>,
    pub git_ai: Arc<GitAi>,
}

impl AiModule {
    pub fn new(ctx: Arc<Ctx>) -> Arc<Self> {
        let store = Store::new(ctx.storage.clone());
        Arc::new(Self { orch: Orchestrator::new(ctx.clone(), store), git_ai: GitAi::new(ctx.clone(), None), ctx })
    }

    fn store(&self) -> &Store {
        &self.orch.store
    }

    fn terminals(&self) -> Result<Arc<dyn Terminals>> {
        self.ctx.get::<dyn Terminals>().ok_or_else(|| AppError::internal("Terminal chưa sẵn sàng"))
    }

    async fn settings(&self) -> Value {
        match self.ctx.get::<dyn SettingsReader>() {
            Some(s) => s.settings().await.unwrap_or_default(),
            None => mas_core::studio::default_settings(),
        }
    }

    async fn create_session(&self, req: CreateSessionRequest) -> Result<Session> {
        let ws = self.ctx.get::<dyn Workspaces>().ok_or_else(|| AppError::internal("Workspaces chưa sẵn sàng"))?;
        let (ws_id, ws_path) = ws.upsert(&req.workspace_path).await?;
        let (mut wt_path, mut wt_branch, mut wt_base) = (None, None, None);
        if req.use_worktree {
            let wt = mas_git::worktree::create_isolated(&ws_path, req.worktree_branch_name.as_deref()).await?;
            wt_path = Some(wt.worktree_path);
            wt_branch = Some(wt.branch);
            wt_base = Some(wt.base_branch);
        }
        let default_mode = self.settings().await.get("defaultMode").and_then(Value::as_str).unwrap_or("edit").to_string();
        self.store()
            .create_session(NewSession {
                workspace_id: ws_id,
                workspace_path: ws_path,
                provider: req.provider,
                provider_session_id: None,
                title: req.title,
                model: req.model.unwrap_or_default(),
                effort: req.effort.unwrap_or_else(|| "medium".into()),
                permission_mode: req.permission_mode.unwrap_or(default_mode),
                worktree_path: wt_path,
                worktree_branch: wt_branch,
                worktree_base_branch: wt_base,
            })
            .await
    }

    async fn detail(&self, id: &str) -> Result<SessionDetail> {
        let s = self.store();
        Ok(SessionDetail {
            session: s.require_session(id, self.orch.is_running(id)).await?,
            turns: s.list_turns(id).await?,
            memory: s.memory(id).await?,
            provider_states: s.provider_states(id).await?,
        })
    }

    /// Copy a session (optionally up to a turn) so it can diverge; the fork re-syncs full context on its next turn.
    async fn fork(&self, id: &str, up_to: Option<i64>) -> Result<Session> {
        let st = self.store();
        let orig = st.get_session(id, false).await?.ok_or_else(|| AppError::not_found("Không tìm thấy phiên gốc"))?;
        let turns: Vec<Turn> = st.list_turns(id).await?.into_iter().filter(|t| up_to.is_none_or(|u| t.turn_index <= u)).collect();
        let mem = st.memory(id).await?;
        let forked = st
            .create_session(NewSession {
                workspace_id: orig.workspace_id,
                workspace_path: orig.workspace_path,
                provider: orig.provider,
                provider_session_id: None,
                title: Some(format!("{} (Nhánh)", orig.title)),
                model: orig.model,
                effort: orig.effort,
                permission_mode: orig.permission_mode,
                worktree_path: orig.worktree_path,
                worktree_branch: orig.worktree_branch,
                worktree_base_branch: orig.worktree_base_branch,
            })
            .await?;
        st.update_memory(
            &forked.id,
            MemoryPatch {
                goal: Some(mem.goal),
                summary: Some(mem.summary),
                decisions: Some(mem.decisions),
                pinned_notes: Some(mem.pinned_notes),
                key_files: Some(mem.key_files),
                active_skill_ids: Some(mem.active_skill_ids),
                compacted_up_to_turn_index: None,
            },
        )
        .await?;
        self.copy_turns(&forked.id, turns.into_iter().map(|t| (t.clone(), t.events.into_iter().map(|e| e.event).collect())).collect()).await?;
        Ok(forked)
    }

    /// Insert finished turns with their events: events go in one batched transaction.
    async fn copy_turns(&self, session_id: &str, turns: Vec<(Turn, Vec<events::AgentEvent>)>) -> Result<()> {
        let st = self.store();
        let mut batch = Vec::new();
        for (t, evs) in turns {
            let status = if t.status == "running" { "stopped".to_string() } else { t.status.clone() };
            let created = st
                .create_turn(NewTurn {
                    session_id: session_id.into(),
                    provider: t.provider,
                    model: t.model.clone(),
                    user_prompt: t.user_prompt.clone(),
                    attachments: t.attachments.clone(),
                    pre_tree_hash: t.pre_tree_hash.clone(),
                    status: status.clone(),
                })
                .await?;
            st.complete_turn(
                &created.id,
                TurnCompletion {
                    status,
                    post_tree_hash: t.post_tree_hash.clone(),
                    duration_ms: t.duration_ms,
                    input_tokens: t.input_tokens,
                    output_tokens: t.output_tokens,
                    cost_usd: t.cost_usd,
                },
            )
            .await?;
            batch.extend(evs.into_iter().map(|e| (created.id.clone(), e)));
        }
        st.append_events(batch).await
    }

    async fn switch_provider(&self, id: &str, target: ProviderId, model: Option<String>) -> Result<Value> {
        let st = self.store();
        st.require_session(id, false).await?;
        if self.orch.is_running(id) {
            fail!("BUSY", "Hãy dừng lượt chạy hiện tại trước khi đổi AI tool.");
        }
        let ts = st.provider_state(id, target).await?;
        let synced = ts.as_ref().map(|t| t.last_synced_turn_index).unwrap_or(0);
        let unsynced = st.list_turns(id).await?.iter().filter(|t| t.turn_index > synced).count();
        let session = st
            .update_session(
                id,
                SessionPatch { provider: Some(target), provider_session_id: Some(ts.and_then(|t| t.provider_session_id)), model: Some(model.unwrap_or_default()), ..Default::default() },
            )
            .await?;
        Ok(json!({ "session": session, "providerStates": st.provider_states(id).await?, "unsyncedTurnsCount": unsynced }))
    }

    async fn import_claude(&self, id: &str) -> Result<Vec<Turn>> {
        let st = self.store();
        let Some(s) = st.get_session(id, false).await? else { return Ok(vec![]) };
        let Some(psid) = s.provider_session_id.clone().filter(|_| s.provider == ProviderId::Claude) else { return Ok(vec![]) };
        let existing = st.list_turns(id).await?;
        if !existing.is_empty() {
            return Ok(existing);
        }
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default().join(".claude");
        let wp = s.workspace_path.clone();
        let parsed = tokio::task::spawn_blocking(move || transcript::find_transcript(&wp, &psid, &home).map(|f| transcript::parse_transcript(&f, 120)).unwrap_or_default()).await?;
        let mk = |p: String| Turn {
            id: String::new(),
            session_id: id.into(),
            turn_index: 0,
            provider: ProviderId::Claude,
            model: s.model.clone(),
            user_prompt: p,
            attachments: vec![],
            pre_tree_hash: None,
            post_tree_hash: None,
            untracked_backup_id: None,
            status: "completed".into(),
            duration_ms: None,
            input_tokens: None,
            output_tokens: None,
            cost_usd: None,
            events: vec![],
            created_at: String::new(),
        };
        self.copy_turns(id, parsed.into_iter().map(|t| (mk(t.user_prompt), t.events)).collect()).await?;
        let turns = st.list_turns(id).await?;
        if let Some(last) = turns.last() {
            st.upsert_provider_state(id, ProviderId::Claude, s.provider_session_id.clone(), last.turn_index).await?;
        }
        Ok(turns)
    }

    async fn turn_dir(&self, session_id: &str, turn_id: &str) -> Result<(String, String)> {
        let s = self.store().get_session(session_id, false).await?;
        let t = self.store().get_turn(turn_id).await?;
        let (Some(s), Some(t)) = (s, t) else { fail!("NOT_FOUND", "Không có checkpoint cho lượt này") };
        if t.session_id != s.id {
            fail!("NOT_FOUND", "Lượt này không thuộc phiên đã chọn");
        }
        let Some(pre) = t.pre_tree_hash else { fail!("NOT_FOUND", "Không có checkpoint cho lượt này") };
        Ok((session_work_dir(&s)?.to_string_lossy().to_string(), pre))
    }

    async fn interactive_pty(&self, id: &str) -> Result<mas_core::contracts::PtyInfo> {
        let s = self.store().get_session(id, false).await?.ok_or_else(|| AppError::not_found("Không tìm thấy phiên"))?;
        let st = self.settings().await;
        let ov = st.pointer(&format!("/cliOverrides/{}", s.provider.as_str())).and_then(Value::as_str).map(String::from);
        let cli = cli::resolve(s.provider, ov.as_deref()).ok_or_else(|| AppError::new("CLI_NOT_FOUND", format!("Chưa cài đặt {}", s.provider.name())))?;
        let args = adapters::adapter(s.provider).interactive_args(s.provider_session_id.as_deref(), &s.model);
        let dir = session_work_dir(&s)?;
        let short = match s.provider {
            ProviderId::Claude => "Claude",
            ProviderId::Codex => "Codex",
            ProviderId::Agy => "AGY",
        };
        let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let mut all = cli.args_prefix.clone();
        all.extend(args);
        self.terminals()?.spawn(TerminalSpec { id: None, cwd: dir, title: format!("{short} ({name})"), program: Some(cli.file), args: all, env_unset: vec![] })
    }

    async fn install_cli(&self, p: ProviderId) -> Result<Value> {
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        let info = self.terminals()?.spawn(TerminalSpec {
            id: None,
            cwd: home,
            title: format!("Cài đặt {}", p.name()),
            program: Some("powershell.exe".into()),
            args: vec!["-NoLogo".into(), "-NoExit".into(), "-Command".into(), p.install_command().into()],
            env_unset: vec![],
        })?;
        Ok(json!({ "ptyId": info.id, "command": p.install_command() }))
    }
}

#[mas_core::async_trait]
impl Module for AiModule {
    fn id(&self) -> &'static str {
        "ai"
    }
    fn migrations(&self) -> &'static [Migration] {
        store::MIGRATIONS
    }
    fn routes(self: Arc<Self>, r: &mut Router) {
        let s = self;
        route!(r, s, "listSessions", |m, _a| m.store().list_sessions(m.orch.running_ids()).await);
        route!(r, s, "createSession", |m, a| m.create_session(a.get(0)?).await);
        route!(r, s, "updateSession", |m, a| m.store().update_session(&a.get::<String>(0)?, a.get(1)?).await);
        route!(r, s, "deleteSession", |m, a| {
            let id: String = a.get(0)?;
            if m.orch.is_running(&id) {
                fail!("BUSY", "Phiên đang chạy — hãy dừng trước khi xóa.");
            }
            m.store().delete_session(&id).await
        });
        route!(r, s, "forkSession", |m, a| m.fork(&a.get::<String>(0)?, a.opt(1)?).await);
        route!(r, s, "getSessionDetail", |m, a| m.detail(&a.get::<String>(0)?).await);
        route!(r, s, "switchProvider", |m, a| m.switch_provider(&a.get::<String>(0)?, a.get(1)?, a.opt(2)?).await);
        route!(r, s, "updateMemory", |m, a| m.store().update_memory(&a.get::<String>(0)?, a.get(1)?).await);
        route!(r, s, "compactMemory", |m, a| {
            let id: String = a.get(0)?;
            let cur = m.store().memory(&id).await?;
            let turns = m.store().list_turns(&id).await?;
            m.store().update_memory(&id, context::compact_from_turns(&cur, &turns)).await
        });
        route!(r, s, "compactSessionContext", |m, a| m.orch.compact(&a.get::<String>(0)?, "manual").await);
        route!(r, s, "sendPrompt", |m, a| Ok(json!({ "turnId": m.orch.send_prompt(a.get(0)?).await? })));
        route!(r, s, "stopRun", |m, a| {
            m.orch.stop(&a.get::<String>(0)?).await;
            Ok(())
        });
        route!(r, s, "importClaudeTranscript", |m, a| m.import_claude(&a.get::<String>(0)?).await);
        route!(r, s, "getUsageSummary", |m, _a| m.store().usage_summary().await);
        route!(r, s, "searchHistory", |m, a| m.store().search_history(&a.get::<String>(0)?, 20).await);
        route!(r, s, "getProviderQuotas", |m, a| quota::provider_quotas(m.store(), a.or(0, false)?, a.opt(1)?).await);
        route!(r, s, "getCliStatuses", |m, a| {
            let st = m.settings().await;
            Ok(cli::inspect_all(&st["cliOverrides"], a.or(0, false)?).await)
        });
        route!(r, s, "installOrUpdateCli", |m, a| m.install_cli(a.get(0)?).await);
        route!(r, s, "openInteractiveSessionPty", |m, a| m.interactive_pty(&a.get::<String>(0)?).await);
        route!(r, s, "restoreTurnCheckpoint", |m, a| {
            let (dir, pre) = m.turn_dir(&a.get::<String>(0)?, &a.get::<String>(1)?).await?;
            mas_git::checkpoint::restore(&dir, &pre).await
        });
        route!(r, s, "restoreFileFromTurn", |m, a| {
            let (dir, pre) = m.turn_dir(&a.get::<String>(0)?, &a.get::<String>(1)?).await?;
            mas_git::checkpoint::restore_file(&dir, &pre, &a.get::<String>(2)?).await
        });
        // Git AI
        route!(r, s, "aiGenerateCommitMessage", |m, a| m.git_ai.generate_commit_message(&a.get::<String>(0)?, a.opt::<GitAiRequest>(1)?.unwrap_or_default()).await);
        route!(r, s, "aiPlanAtomicCommits", |m, a| m.git_ai.plan_commits(&a.get::<String>(0)?, a.opt::<GitAiRequest>(1)?.unwrap_or_default()).await);
        route!(r, s, "aiResolveConflictFile", |m, a| {
            m.git_ai.resolve_conflict(&a.get::<String>(0)?, &a.get::<String>(1)?, a.opt::<GitAiRequest>(2)?.unwrap_or_default()).await
        });
        route!(r, s, "aiResolveAllConflicts", |m, a| m.git_ai.resolve_all(&a.get::<String>(0)?, a.opt::<GitAiRequest>(1)?.unwrap_or_default()).await);
        route!(r, s, "aiCancelGitJob", |m, a| Ok(m.git_ai.cancel(&a.get::<String>(0)?)));
    }

    async fn start(&self) -> Result<()> {
        let n = self.store().recover_interrupted().await?;
        if n > 0 {
            tracing::warn!(n, "marked interrupted turns as stopped");
        }
        Ok(())
    }

    async fn shutdown(&self) {
        self.git_ai.cancel_all();
        self.orch.stop_all().await;
    }
}

