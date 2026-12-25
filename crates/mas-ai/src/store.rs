//! Persistence for sessions, turns, events, memory and provider sync state.
//!
//! Uses indexes and foreign keys (cascade deletes), a single query for the
//! session list, and batched stream event writes (see [`EventWriter`]).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use mas_core::{now_iso, new_id, AppError, Migration, Result, Storage};
use parking_lot::Mutex;
use rusqlite::{params, OptionalExtension, Row};
use serde_json::Value;

use crate::events::AgentEvent;
use crate::model::*;
use crate::providers::{ProviderId, ALL};

pub const MIGRATIONS: &[Migration] = &[Migration {
    id: "ai/001_init",
    sql: "
        CREATE TABLE ai_sessions (
            id TEXT PRIMARY KEY,
            workspace_id TEXT NOT NULL,
            workspace_path TEXT NOT NULL,
            provider TEXT NOT NULL,
            provider_session_id TEXT,
            title TEXT NOT NULL,
            model TEXT NOT NULL DEFAULT '',
            effort TEXT NOT NULL DEFAULT 'medium',
            permission_mode TEXT NOT NULL DEFAULT 'edit',
            worktree_path TEXT,
            worktree_branch TEXT,
            worktree_base_branch TEXT,
            pinned INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX ai_sessions_order ON ai_sessions(pinned DESC, updated_at DESC);

        CREATE TABLE session_provider_states (
            session_id TEXT NOT NULL REFERENCES ai_sessions(id) ON DELETE CASCADE,
            provider TEXT NOT NULL,
            provider_session_id TEXT,
            last_synced_turn_index INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL,
            PRIMARY KEY (session_id, provider)
        );

        CREATE TABLE session_memories (
            session_id TEXT PRIMARY KEY REFERENCES ai_sessions(id) ON DELETE CASCADE,
            goal TEXT NOT NULL DEFAULT '',
            summary TEXT NOT NULL DEFAULT '',
            decisions_json TEXT NOT NULL DEFAULT '[]',
            pinned_notes_json TEXT NOT NULL DEFAULT '[]',
            key_files_json TEXT NOT NULL DEFAULT '[]',
            active_skills_json TEXT NOT NULL DEFAULT '[]',
            compacted_up_to_turn_index INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE ai_turns (
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL REFERENCES ai_sessions(id) ON DELETE CASCADE,
            turn_index INTEGER NOT NULL,
            provider TEXT NOT NULL,
            model TEXT NOT NULL DEFAULT '',
            user_prompt TEXT NOT NULL,
            attachments_json TEXT NOT NULL DEFAULT '[]',
            pre_tree_hash TEXT,
            post_tree_hash TEXT,
            untracked_backup_id TEXT,
            status TEXT NOT NULL,
            duration_ms INTEGER,
            input_tokens INTEGER,
            output_tokens INTEGER,
            cost_usd REAL,
            created_at TEXT NOT NULL
        );
        CREATE UNIQUE INDEX ai_turns_session_index ON ai_turns(session_id, turn_index);
        CREATE INDEX ai_turns_created ON ai_turns(created_at);
        CREATE INDEX ai_turns_status ON ai_turns(status);

        CREATE TABLE ai_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            turn_id TEXT NOT NULL REFERENCES ai_turns(id) ON DELETE CASCADE,
            seq INTEGER NOT NULL,
            event_type TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE INDEX ai_events_turn ON ai_events(turn_id, seq);
    ",
}, Migration {
    // Claude reports the running total of a resumed conversation and older versions stored it as the turn's cost.
    // Only conversations whose cost never goes down are totals; the others already hold per-turn costs.
    id: "ai/002_claude_turn_cost",
    sql: "
        CREATE TEMP TABLE cost_fix AS
        WITH t AS (
            SELECT id, session_id, turn_index, cost_usd AS total,
                (SELECT json_extract(e.payload_json, '$.providerSessionId') FROM ai_events e
                 WHERE e.turn_id = ai_turns.id AND e.event_type = 'session.init' ORDER BY e.seq DESC LIMIT 1) AS psid
            FROM ai_turns WHERE provider = 'claude' AND cost_usd IS NOT NULL
        ), d AS (
            SELECT *, LAG(total) OVER (PARTITION BY session_id, psid ORDER BY turn_index) AS prev FROM t WHERE psid IS NOT NULL
        )
        SELECT id, total, total - prev AS cost FROM d
        WHERE prev IS NOT NULL
          AND NOT EXISTS (SELECT 1 FROM d x WHERE x.session_id = d.session_id AND x.psid = d.psid AND x.total < x.prev);
        UPDATE ai_turns SET cost_usd = (SELECT cost FROM cost_fix f WHERE f.id = ai_turns.id)
        WHERE id IN (SELECT id FROM cost_fix);
        UPDATE ai_events SET payload_json = json_set(payload_json,
            '$.sessionCostUsd', (SELECT total FROM cost_fix f WHERE f.id = turn_id),
            '$.costUsd', (SELECT cost FROM cost_fix f WHERE f.id = turn_id))
        WHERE event_type = 'turn.complete' AND turn_id IN (SELECT id FROM cost_fix);
        DROP TABLE cost_fix;
    ",
}];

const SESSION_COLS: &str = "s.id, s.workspace_id, s.workspace_path, s.provider, s.provider_session_id, s.title, s.model, s.effort,
     s.permission_mode, s.worktree_path, s.worktree_branch, s.worktree_base_branch, s.pinned, s.created_at, s.updated_at,
     (SELECT t.status FROM ai_turns t WHERE t.session_id = s.id ORDER BY t.turn_index DESC LIMIT 1) AS last_status";

fn map_session(r: &Row<'_>) -> rusqlite::Result<Session> {
    let last: Option<String> = r.get(15)?;
    Ok(Session {
        id: r.get(0)?,
        workspace_id: r.get(1)?,
        workspace_path: r.get(2)?,
        provider: ProviderId::parse_lenient(&r.get::<_, String>(3)?),
        provider_session_id: r.get(4)?,
        title: r.get(5)?,
        model: r.get(6)?,
        effort: non_empty(r.get(7)?, "medium"),
        permission_mode: non_empty(r.get(8)?, "edit"),
        worktree_path: r.get(9)?,
        worktree_branch: r.get(10)?,
        worktree_base_branch: r.get(11)?,
        pinned: r.get::<_, i64>(12)? == 1,
        status: if last.as_deref() == Some("error") { "error".into() } else { "idle".into() },
        created_at: r.get(13)?,
        updated_at: r.get(14)?,
    })
}

fn non_empty(s: String, d: &str) -> String {
    if s.is_empty() {
        d.into()
    } else {
        s
    }
}

fn json_vec(s: String) -> Vec<String> {
    serde_json::from_str(&s).unwrap_or_default()
}

const TURN_COLS: &str = "id, session_id, turn_index, provider, model, user_prompt, attachments_json, pre_tree_hash, post_tree_hash,
     untracked_backup_id, status, duration_ms, input_tokens, output_tokens, cost_usd, created_at";

fn map_turn(r: &Row<'_>) -> rusqlite::Result<Turn> {
    Ok(Turn {
        id: r.get(0)?,
        session_id: r.get(1)?,
        turn_index: r.get(2)?,
        provider: ProviderId::parse_lenient(&r.get::<_, String>(3)?),
        model: r.get(4)?,
        user_prompt: r.get(5)?,
        attachments: serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default(),
        pre_tree_hash: r.get(7)?,
        post_tree_hash: r.get(8)?,
        untracked_backup_id: r.get(9)?,
        status: r.get(10)?,
        duration_ms: r.get(11)?,
        input_tokens: r.get(12)?,
        output_tokens: r.get(13)?,
        cost_usd: r.get(14)?,
        events: vec![],
        created_at: r.get(15)?,
    })
}

fn map_event(r: &Row<'_>) -> rusqlite::Result<StoredEvent> {
    let raw: String = r.get(3)?;
    Ok(StoredEvent {
        id: r.get(0)?,
        turn_id: r.get(1)?,
        seq: r.get(2)?,
        event: serde_json::from_str(&raw).unwrap_or_else(|_| AgentEvent::text("")),
        created_at: r.get(4)?,
    })
}

fn map_state(r: &Row<'_>) -> rusqlite::Result<ProviderState> {
    Ok(ProviderState {
        session_id: r.get(0)?,
        provider: ProviderId::parse_lenient(&r.get::<_, String>(1)?),
        provider_session_id: r.get(2)?,
        last_synced_turn_index: r.get(3)?,
        updated_at: r.get(4)?,
    })
}

pub struct NewSession {
    pub workspace_id: String,
    pub workspace_path: String,
    pub provider: ProviderId,
    pub provider_session_id: Option<String>,
    pub title: Option<String>,
    pub model: String,
    pub effort: String,
    pub permission_mode: String,
    pub worktree_path: Option<String>,
    pub worktree_branch: Option<String>,
    pub worktree_base_branch: Option<String>,
}

pub struct NewTurn {
    pub session_id: String,
    pub provider: ProviderId,
    pub model: String,
    pub user_prompt: String,
    pub attachments: Vec<Attachment>,
    pub pre_tree_hash: Option<String>,
    pub status: String,
}

#[derive(Debug, Default, Clone)]
pub struct TurnCompletion {
    pub status: String,
    pub post_tree_hash: Option<String>,
    pub duration_ms: Option<i64>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub cost_usd: Option<f64>,
}

#[derive(Clone)]
pub struct Store {
    pub db: Storage,
}

impl Store {
    pub fn new(db: Storage) -> Self {
        Self { db }
    }

    // ------------------------------------------------------------- sessions

    pub async fn list_sessions(&self, running: HashSet<String>) -> Result<Vec<Session>> {
        self.db
            .run(move |c| {
                let mut st = c.prepare(&format!("SELECT {SESSION_COLS} FROM ai_sessions s ORDER BY s.pinned DESC, s.updated_at DESC"))?;
                let rows = st.query_map([], map_session)?.collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows
                    .into_iter()
                    .map(|mut s| {
                        if running.contains(&s.id) {
                            s.status = "running".into();
                        }
                        s
                    })
                    .collect())
            })
            .await
    }

    pub async fn get_session(&self, id: &str, running: bool) -> Result<Option<Session>> {
        let id = id.to_string();
        let s = self
            .db
            .run(move |c| Ok(c.query_row(&format!("SELECT {SESSION_COLS} FROM ai_sessions s WHERE s.id = ?1"), [id], map_session).optional()?))
            .await?;
        Ok(s.map(|mut s| {
            if running {
                s.status = "running".into();
            }
            s
        }))
    }

    pub async fn require_session(&self, id: &str, running: bool) -> Result<Session> {
        self.get_session(id, running).await?.ok_or_else(|| AppError::not_found("Không tìm thấy phiên làm việc"))
    }

    pub async fn create_session(&self, n: NewSession) -> Result<Session> {
        let now = now_iso();
        let s = Session {
            id: new_id(),
            workspace_id: n.workspace_id,
            workspace_path: n.workspace_path,
            provider: n.provider,
            provider_session_id: n.provider_session_id,
            title: n.title.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Phiên làm việc mới".into()),
            model: n.model,
            effort: non_empty(n.effort, "medium"),
            permission_mode: non_empty(n.permission_mode, "edit"),
            worktree_path: n.worktree_path,
            worktree_branch: n.worktree_branch,
            worktree_base_branch: n.worktree_base_branch,
            pinned: false,
            status: "idle".into(),
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        let s2 = s.clone();
        self.db
            .tx(move |t| {
                t.execute(
                    "INSERT INTO ai_sessions (id, workspace_id, workspace_path, provider, provider_session_id, title, model, effort,
                     permission_mode, worktree_path, worktree_branch, worktree_base_branch, pinned, created_at, updated_at)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,0,?13,?14)",
                    params![
                        s2.id, s2.workspace_id, s2.workspace_path, s2.provider.as_str(), s2.provider_session_id, s2.title, s2.model,
                        s2.effort, s2.permission_mode, s2.worktree_path, s2.worktree_branch, s2.worktree_base_branch, s2.created_at, s2.updated_at
                    ],
                )?;
                t.execute("INSERT INTO session_memories (session_id, updated_at) VALUES (?1, ?2)", params![s2.id, now])?;
                if let Some(psid) = &s2.provider_session_id {
                    t.execute(
                        "INSERT OR REPLACE INTO session_provider_states VALUES (?1, ?2, ?3, 0, ?4)",
                        params![s2.id, s2.provider.as_str(), psid, now],
                    )?;
                }
                Ok(())
            })
            .await?;
        Ok(s)
    }

    pub async fn update_session(&self, id: &str, patch: SessionPatch) -> Result<Session> {
        let mut s = self.require_session(id, false).await?;
        if let Some(v) = patch.title {
            s.title = v;
        }
        if let Some(v) = patch.provider {
            s.provider = v;
        }
        if let Some(v) = patch.provider_session_id {
            s.provider_session_id = v;
        }
        if let Some(v) = patch.model {
            s.model = v;
        }
        if let Some(v) = patch.effort {
            s.effort = v;
        }
        if let Some(v) = patch.permission_mode {
            s.permission_mode = v;
        }
        if let Some(v) = patch.pinned {
            s.pinned = v;
        }
        s.updated_at = now_iso();
        let s2 = s.clone();
        self.db
            .run(move |c| {
                c.execute(
                    "UPDATE ai_sessions SET title=?1, provider=?2, provider_session_id=?3, model=?4, effort=?5, permission_mode=?6,
                     pinned=?7, updated_at=?8 WHERE id=?9",
                    params![s2.title, s2.provider.as_str(), s2.provider_session_id, s2.model, s2.effort, s2.permission_mode, s2.pinned as i64, s2.updated_at, s2.id],
                )?;
                Ok(())
            })
            .await?;
        Ok(s)
    }

    /// Cascades to turns, events, memory and provider states.
    pub async fn delete_session(&self, id: &str) -> Result<()> {
        let id = id.to_string();
        self.db
            .run(move |c| {
                c.execute("DELETE FROM ai_sessions WHERE id=?1", [id])?;
                Ok(())
            })
            .await
    }

    // ------------------------------------------------------ provider states

    pub async fn provider_states(&self, session_id: &str) -> Result<Vec<ProviderState>> {
        let id = session_id.to_string();
        self.db
            .run(move |c| {
                let mut st = c.prepare("SELECT session_id, provider, provider_session_id, last_synced_turn_index, updated_at FROM session_provider_states WHERE session_id=?1")?;
                let v = st.query_map([id], map_state)?.collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(v)
            })
            .await
    }

    pub async fn provider_state(&self, session_id: &str, p: ProviderId) -> Result<Option<ProviderState>> {
        Ok(self.provider_states(session_id).await?.into_iter().find(|s| s.provider == p))
    }

    pub async fn upsert_provider_state(&self, session_id: &str, p: ProviderId, psid: Option<String>, synced: i64) -> Result<()> {
        let (id, now) = (session_id.to_string(), now_iso());
        self.db
            .run(move |c| {
                c.execute("INSERT OR REPLACE INTO session_provider_states VALUES (?1, ?2, ?3, ?4, ?5)", params![id, p.as_str(), psid, synced, now])?;
                Ok(())
            })
            .await
    }

    pub async fn reset_states_for_compact(&self, session_id: &str, up_to: i64) -> Result<Vec<ProviderState>> {
        let (id, now) = (session_id.to_string(), now_iso());
        self.db
            .tx(move |t| {
                t.execute("UPDATE ai_sessions SET provider_session_id=NULL, updated_at=?1 WHERE id=?2", params![now, id])?;
                for p in ALL {
                    t.execute("INSERT OR REPLACE INTO session_provider_states VALUES (?1, ?2, NULL, ?3, ?4)", params![id, p.as_str(), up_to, now])?;
                }
                Ok(())
            })
            .await?;
        self.provider_states(session_id).await
    }

    // --------------------------------------------------------------- memory

    pub async fn memory(&self, session_id: &str) -> Result<Memory> {
        let id = session_id.to_string();
        let row = self
            .db
            .run(move |c| {
                Ok(c.query_row(
                    "SELECT session_id, goal, summary, decisions_json, pinned_notes_json, key_files_json, active_skills_json,
                     compacted_up_to_turn_index, updated_at FROM session_memories WHERE session_id=?1",
                    [id],
                    |r| {
                        Ok(Memory {
                            session_id: r.get(0)?,
                            goal: r.get(1)?,
                            summary: r.get(2)?,
                            decisions: json_vec(r.get(3)?),
                            pinned_notes: json_vec(r.get(4)?),
                            key_files: json_vec(r.get(5)?),
                            active_skill_ids: json_vec(r.get(6)?),
                            compacted_up_to_turn_index: r.get(7)?,
                            updated_at: r.get(8)?,
                        })
                    },
                )
                .optional()?)
            })
            .await?;
        Ok(row.unwrap_or_else(|| Memory { session_id: session_id.into(), updated_at: now_iso(), ..Default::default() }))
    }

    pub async fn update_memory(&self, session_id: &str, patch: MemoryPatch) -> Result<Memory> {
        let mut m = self.memory(session_id).await?;
        patch.apply(&mut m);
        m.updated_at = now_iso();
        let m2 = m.clone();
        self.db
            .run(move |c| {
                c.execute(
                    "INSERT OR REPLACE INTO session_memories VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                    params![
                        m2.session_id,
                        m2.goal,
                        m2.summary,
                        serde_json::to_string(&m2.decisions).unwrap(),
                        serde_json::to_string(&m2.pinned_notes).unwrap(),
                        serde_json::to_string(&m2.key_files).unwrap(),
                        serde_json::to_string(&m2.active_skill_ids).unwrap(),
                        m2.compacted_up_to_turn_index,
                        m2.updated_at
                    ],
                )?;
                Ok(())
            })
            .await?;
        Ok(m)
    }

    // ---------------------------------------------------------------- turns

    /// All turns of a session with their events, two queries in total.
    pub async fn list_turns(&self, session_id: &str) -> Result<Vec<Turn>> {
        let id = session_id.to_string();
        self.db
            .run(move |c| {
                let mut st = c.prepare(&format!("SELECT {TURN_COLS} FROM ai_turns WHERE session_id=?1 ORDER BY turn_index ASC"))?;
                let mut turns = st.query_map([&id], map_turn)?.collect::<rusqlite::Result<Vec<_>>>()?;
                if turns.is_empty() {
                    return Ok(turns);
                }
                let mut ev = c.prepare(
                    "SELECT e.id, e.turn_id, e.seq, e.payload_json, e.created_at FROM ai_events e
                     JOIN ai_turns t ON t.id = e.turn_id WHERE t.session_id=?1 ORDER BY e.seq ASC, e.id ASC",
                )?;
                let mut by_turn: HashMap<String, Vec<StoredEvent>> = HashMap::new();
                for e in ev.query_map([&id], map_event)? {
                    let e = e?;
                    by_turn.entry(e.turn_id.clone()).or_default().push(e);
                }
                for t in &mut turns {
                    t.events = by_turn.remove(&t.id).unwrap_or_default();
                }
                Ok(turns)
            })
            .await
    }

    pub async fn get_turn(&self, turn_id: &str) -> Result<Option<Turn>> {
        let id = turn_id.to_string();
        self.db
            .run(move |c| {
                let Some(mut t) = c.query_row(&format!("SELECT {TURN_COLS} FROM ai_turns WHERE id=?1"), [&id], map_turn).optional()? else {
                    return Ok(None);
                };
                let mut st = c.prepare("SELECT id, turn_id, seq, payload_json, created_at FROM ai_events WHERE turn_id=?1 ORDER BY seq, id")?;
                t.events = st.query_map([&id], map_event)?.collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(Some(t))
            })
            .await
    }

    pub async fn turn_count(&self, session_id: &str) -> Result<i64> {
        let id = session_id.to_string();
        self.db.run(move |c| Ok(c.query_row("SELECT COUNT(*) FROM ai_turns WHERE session_id=?1", [id], |r| r.get(0))?)).await
    }

    pub async fn create_turn(&self, n: NewTurn) -> Result<Turn> {
        let now = now_iso();
        let id = new_id();
        let att = serde_json::to_string(&n.attachments)?;
        let (sid, prov, model, prompt, pre, status) =
            (n.session_id.clone(), n.provider, n.model.clone(), n.user_prompt.clone(), n.pre_tree_hash.clone(), n.status.clone());
        let (id2, now2) = (id.clone(), now.clone());
        let idx = self
            .db
            .tx(move |t| {
                let idx: i64 = t.query_row("SELECT COALESCE(MAX(turn_index), 0) + 1 FROM ai_turns WHERE session_id=?1", [&sid], |r| r.get(0))?;
                t.execute(
                    "INSERT INTO ai_turns (id, session_id, turn_index, provider, model, user_prompt, attachments_json, pre_tree_hash, status, created_at)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                    params![id2, sid, idx, prov.as_str(), model, prompt, att, pre, status, now2],
                )?;
                Ok(idx)
            })
            .await?;
        Ok(Turn {
            id,
            session_id: n.session_id,
            turn_index: idx,
            provider: n.provider,
            model: n.model,
            user_prompt: n.user_prompt,
            attachments: n.attachments,
            pre_tree_hash: n.pre_tree_hash,
            post_tree_hash: None,
            untracked_backup_id: None,
            status: n.status,
            duration_ms: None,
            input_tokens: None,
            output_tokens: None,
            cost_usd: None,
            events: vec![],
            created_at: now,
        })
    }

    pub async fn complete_turn(&self, turn_id: &str, p: TurnCompletion) -> Result<()> {
        let id = turn_id.to_string();
        self.db
            .run(move |c| {
                c.execute(
                    "UPDATE ai_turns SET status=?1, post_tree_hash=COALESCE(?2, post_tree_hash), duration_ms=COALESCE(?3, duration_ms),
                     input_tokens=COALESCE(?4, input_tokens), output_tokens=COALESCE(?5, output_tokens), cost_usd=COALESCE(?6, cost_usd)
                     WHERE id=?7",
                    params![p.status, p.post_tree_hash, p.duration_ms, p.input_tokens, p.output_tokens, p.cost_usd, id],
                )?;
                Ok(())
            })
            .await
    }

    /// Insert events for many turns in one transaction. Consecutive text or
    /// thinking deltas of the same turn are merged into one row.
    pub async fn append_events(&self, batch: Vec<(String, AgentEvent)>) -> Result<()> {
        if batch.is_empty() {
            return Ok(());
        }
        let merged = merge_deltas(batch);
        let now = now_iso();
        self.db
            .tx(move |t| {
                let mut next: HashMap<String, i64> = HashMap::new();
                let mut ins = t.prepare_cached("INSERT INTO ai_events (turn_id, seq, event_type, payload_json, created_at) VALUES (?1,?2,?3,?4,?5)")?;
                for (turn, ev) in merged {
                    let seq = match next.get_mut(&turn) {
                        Some(s) => {
                            *s += 1;
                            *s
                        }
                        None => {
                            let s: i64 = t.query_row("SELECT COALESCE(MAX(seq), 0) + 1 FROM ai_events WHERE turn_id=?1", [&turn], |r| r.get(0))?;
                            next.insert(turn.clone(), s);
                            s
                        }
                    };
                    let v = serde_json::to_value(&ev).unwrap_or(Value::Null);
                    let ty = v["type"].as_str().unwrap_or("").to_string();
                    ins.execute(params![turn, seq, ty, v.to_string(), now])?;
                }
                Ok(())
            })
            .await
    }

    /// Turns left `running` by a crash are marked `stopped` on startup.
    pub async fn recover_interrupted(&self) -> Result<usize> {
        self.db.run(|c| Ok(c.execute("UPDATE ai_turns SET status='stopped' WHERE status='running'", [])?)).await
    }

    // ---------------------------------------------------------------- usage

    pub async fn usage_summary(&self) -> Result<Value> {
        self.db
            .run(|c| {
                let tot = c.query_row(
                    "SELECT COUNT(*), COALESCE(SUM(input_tokens),0), COALESCE(SUM(output_tokens),0), COALESCE(SUM(cost_usd),0), COALESCE(SUM(duration_ms),0)
                     FROM ai_turns WHERE status != 'running'",
                    [],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, f64>(3)?, r.get::<_, i64>(4)?)),
                )?;
                let mut bp = c.prepare(
                    "SELECT provider, COUNT(*), COALESCE(SUM(input_tokens),0), COALESCE(SUM(output_tokens),0), COALESCE(SUM(cost_usd),0), COALESCE(SUM(duration_ms),0)
                     FROM ai_turns WHERE status != 'running' GROUP BY provider",
                )?;
                let by_provider: Vec<Value> = bp
                    .query_map([], |r| {
                        Ok(serde_json::json!({
                            "provider": r.get::<_, String>(0)?, "turns": r.get::<_, i64>(1)?, "inputTokens": r.get::<_, i64>(2)?,
                            "outputTokens": r.get::<_, i64>(3)?, "costUsd": r.get::<_, f64>(4)?, "durationMs": r.get::<_, i64>(5)?
                        }))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                let grouped = |key: &str| -> Result<Vec<Value>> {
                    let mut st = c.prepare(&format!(
                        "SELECT {key} k, MIN(t.provider), COUNT(*), COALESCE(SUM(t.input_tokens),0), COALESCE(SUM(t.output_tokens),0), COALESCE(SUM(t.cost_usd),0)
                         FROM ai_turns t JOIN ai_sessions s ON s.id = t.session_id WHERE t.status != 'running'
                         GROUP BY k {} ORDER BY COALESCE(SUM(t.input_tokens),0) + COALESCE(SUM(t.output_tokens),0) DESC LIMIT 12",
                        if key == "t.model" { ", t.provider" } else { "" }
                    ))?;
                    let rows = st.query_map([], |r| {
                        Ok(serde_json::json!({
                            "key": r.get::<_, String>(0)?, "provider": r.get::<_, String>(1)?, "turns": r.get::<_, i64>(2)?,
                            "inputTokens": r.get::<_, i64>(3)?, "outputTokens": r.get::<_, i64>(4)?, "costUsd": r.get::<_, f64>(5)?
                        }))
                    })?;
                    Ok(rows.collect::<rusqlite::Result<_>>()?)
                };
                let by_model = grouped("t.model")?;
                let by_workspace = grouped("s.workspace_path")?;
                let mut dq = c.prepare(
                    "SELECT date(created_at, 'localtime') d, COUNT(*), COALESCE(SUM(input_tokens),0), COALESCE(SUM(output_tokens),0), COALESCE(SUM(cost_usd),0)
                     FROM ai_turns WHERE status != 'running' GROUP BY d ORDER BY d DESC LIMIT 14",
                )?;
                let mut daily: Vec<Value> = dq
                    .query_map([], |r| {
                        Ok(serde_json::json!({
                            "date": r.get::<_, String>(0)?, "turns": r.get::<_, i64>(1)?, "inputTokens": r.get::<_, i64>(2)?,
                            "outputTokens": r.get::<_, i64>(3)?, "costUsd": r.get::<_, f64>(4)?
                        }))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                daily.reverse();
                Ok(serde_json::json!({
                    "totalTurns": tot.0, "totalInputTokens": tot.1, "totalOutputTokens": tot.2, "totalCostUsd": tot.3,
                    "totalDurationMs": tot.4, "byProvider": by_provider, "byModel": by_model, "byWorkspace": by_workspace, "daily": daily
                }))
            })
            .await
    }

    /// Turns whose prompt or reply contains `query` (case and diacritics ignored), newest first.
    /// shortcut: scans stored text on every call; switch to an FTS5 table if histories grow past ~100 MB.
    pub async fn search_history(&self, query: &str, limit: usize) -> Result<Vec<Value>> {
        let needle = mas_core::text::fold(query.trim());
        if needle.is_empty() {
            return Ok(vec![]);
        }
        self.db
            .run(move |c| {
                let mut turns = c.prepare(
                    "SELECT s.id, s.title, t.provider, t.id, t.turn_index, t.created_at, t.user_prompt
                     FROM ai_turns t JOIN ai_sessions s ON s.id = t.session_id ORDER BY t.created_at DESC",
                )?;
                let mut reply = c.prepare(
                    "SELECT json_extract(payload_json, '$.text') FROM ai_events WHERE turn_id=?1 AND event_type='text.delta' ORDER BY seq, id",
                )?;
                let mut out = Vec::new();
                let mut rows = turns.query([])?;
                while let Some(r) = rows.next()? {
                    let turn_id: String = r.get(3)?;
                    let mut role = "user";
                    let mut hit = mas_core::text::snippet(&r.get::<_, String>(6)?, &needle, 140);
                    if hit.is_none() {
                        role = "assistant";
                        let parts = reply.query_map([&turn_id], |e| e.get::<_, Option<String>>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                        hit = mas_core::text::snippet(&parts.into_iter().flatten().collect::<String>(), &needle, 140);
                    }
                    let Some(snippet) = hit else { continue };
                    out.push(serde_json::json!({
                        "sessionId": r.get::<_, String>(0)?, "sessionTitle": r.get::<_, String>(1)?, "provider": r.get::<_, String>(2)?,
                        "turnId": turn_id, "turnIndex": r.get::<_, i64>(4)?, "createdAt": r.get::<_, String>(5)?, "role": role, "snippet": snippet
                    }));
                    if out.len() >= limit {
                        break;
                    }
                }
                Ok(out)
            })
            .await
    }

    /// Per-provider turn/token counts since an ISO timestamp, plus the oldest turn time.
    pub async fn window_stats(&self, since: String) -> Result<HashMap<ProviderId, (i64, i64, f64, Option<String>)>> {
        self.db
            .run(move |c| {
                let mut st = c.prepare(
                    "SELECT provider, COUNT(*), COALESCE(SUM(input_tokens),0) + COALESCE(SUM(output_tokens),0), COALESCE(SUM(cost_usd),0), MIN(created_at)
                     FROM ai_turns WHERE status != 'running' AND created_at >= ?1 GROUP BY provider",
                )?;
                let mut out: HashMap<ProviderId, (i64, i64, f64, Option<String>)> = HashMap::new();
                for r in st.query_map([since], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, f64>(3)?, r.get::<_, Option<String>>(4)?))
                })? {
                    let (p, n, tok, cost, oldest) = r?;
                    let e = out.entry(ProviderId::parse_lenient(&p)).or_insert((0, 0, 0.0, None));
                    e.0 += n;
                    e.1 += tok;
                    e.2 += cost;
                    if let Some(o) = oldest {
                        if e.3.as_ref().is_none_or(|cur| &o < cur) {
                            e.3 = Some(o);
                        }
                    }
                }
                Ok(out)
            })
            .await
    }
}

/// Merge runs of the same delta kind within a turn (keeps order across turns).
pub fn merge_deltas(batch: Vec<(String, AgentEvent)>) -> Vec<(String, AgentEvent)> {
    let mut out: Vec<(String, AgentEvent)> = Vec::with_capacity(batch.len());
    for (turn, ev) in batch {
        if let Some((last_turn, last)) = out.last_mut() {
            if *last_turn == turn {
                match (last, &ev) {
                    (AgentEvent::TextDelta { text: a }, AgentEvent::TextDelta { text: b })
                    | (AgentEvent::ThinkingDelta { text: a }, AgentEvent::ThinkingDelta { text: b }) => {
                        a.push_str(b);
                        continue;
                    }
                    _ => {}
                }
            }
        }
        out.push((turn, ev));
    }
    out
}

/// Buffers stream events and writes them every `FLUSH` (or on demand), so a
/// fast stream costs a handful of transactions instead of thousands of writes.
pub struct EventWriter {
    store: Store,
    pending: Mutex<Vec<(String, AgentEvent)>>,
}

const FLUSH: Duration = Duration::from_millis(250);

impl EventWriter {
    pub fn new(store: Store) -> Arc<Self> {
        let w = Arc::new(Self { store, pending: Mutex::default() });
        let weak = Arc::downgrade(&w);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(FLUSH);
            loop {
                tick.tick().await;
                let Some(w) = weak.upgrade() else { break };
                if let Err(e) = w.flush().await {
                    tracing::error!("event flush failed: {}", e.message);
                }
            }
        });
        w
    }

    pub fn push(&self, turn_id: &str, ev: AgentEvent) {
        self.pending.lock().push((turn_id.to_string(), ev));
    }

    pub async fn flush(&self) -> Result<()> {
        let batch = std::mem::take(&mut *self.pending.lock());
        self.store.append_events(batch).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn store() -> Store {
        let db = Storage::in_memory().unwrap();
        db.migrate(MIGRATIONS).unwrap();
        Store::new(db)
    }

    #[test]
    fn migration_turns_running_totals_into_turn_costs() {
        let db = Storage::in_memory().unwrap();
        db.migrate(&MIGRATIONS[..1]).unwrap();
        db.sync(|c| {
            // s1 holds running totals, s2 holds real per-turn costs (they go down).
            for (sid, costs) in [("s1", [0.15, 0.16, 0.18]), ("s2", [0.15, 0.02, 0.03])] {
                c.execute(
                    "INSERT INTO ai_sessions (id, workspace_id, workspace_path, provider, title, model, effort, permission_mode, pinned, created_at, updated_at)
                     VALUES (?1, 'w', 'C:/w', 'claude', '', '', '', '', 0, '', '')",
                    [sid],
                )?;
                for (i, cost) in costs.iter().enumerate() {
                    let id = format!("{sid}-{i}");
                    c.execute(
                        "INSERT INTO ai_turns (id, session_id, turn_index, provider, user_prompt, status, cost_usd, created_at) VALUES (?1, ?2, ?3, 'claude', '', 'completed', ?4, '')",
                        params![id, sid, i as i64, cost],
                    )?;
                    for (seq, kind, body) in [
                        (0, "session.init", format!(r#"{{"type":"session.init","providerSessionId":"p-{sid}"}}"#)),
                        (1, "turn.complete", format!(r#"{{"type":"turn.complete","durationMs":1,"isError":false,"costUsd":{cost}}}"#)),
                    ] {
                        c.execute("INSERT INTO ai_events (turn_id, seq, event_type, payload_json, created_at) VALUES (?1, ?2, ?3, ?4, '')", params![id, seq, kind, body])?;
                    }
                }
            }
            Ok(())
        })
        .unwrap();
        db.migrate(MIGRATIONS).unwrap();
        let read = |sql: &str| -> Vec<i64> {
            db.sync(|c| Ok(c.prepare(sql)?.query_map([], |r| r.get::<_, f64>(0))?.map(|v| (v.unwrap() * 100.0).round() as i64).collect())).unwrap()
        };
        assert_eq!(read("SELECT cost_usd FROM ai_turns ORDER BY id"), [15, 1, 2, 15, 2, 3]);
        assert_eq!(read("SELECT json_extract(payload_json,'$.costUsd') FROM ai_events WHERE event_type='turn.complete' ORDER BY turn_id"), [15, 1, 2, 15, 2, 3]);
        assert_eq!(read("SELECT json_extract(payload_json,'$.sessionCostUsd') FROM ai_events WHERE turn_id='s1-2' AND seq=1"), [18]);
    }

    fn new_session() -> NewSession {
        NewSession {
            workspace_id: "w".into(),
            workspace_path: "C:/w".into(),
            provider: ProviderId::Claude,
            provider_session_id: None,
            title: None,
            model: String::new(),
            effort: String::new(),
            permission_mode: String::new(),
            worktree_path: None,
            worktree_branch: None,
            worktree_base_branch: None,
        }
    }

    #[tokio::test]
    async fn session_turn_event_lifecycle() {
        let st = store().await;
        let s = st.create_session(new_session()).await.unwrap();
        assert_eq!(s.title, "Phiên làm việc mới");
        assert_eq!(s.effort, "medium");
        let t1 = st
            .create_turn(NewTurn { session_id: s.id.clone(), provider: ProviderId::Claude, model: "".into(), user_prompt: "hi".into(), attachments: vec![], pre_tree_hash: None, status: "running".into() })
            .await
            .unwrap();
        assert_eq!(t1.turn_index, 1);
        st.append_events(vec![
            (t1.id.clone(), AgentEvent::text("He")),
            (t1.id.clone(), AgentEvent::text("llo")),
            (t1.id.clone(), AgentEvent::complete(true)),
        ])
        .await
        .unwrap();
        st.complete_turn(&t1.id, TurnCompletion { status: "error".into(), input_tokens: Some(5), ..Default::default() }).await.unwrap();
        let turns = st.list_turns(&s.id).await.unwrap();
        assert_eq!(turns[0].events.len(), 2, "deltas merged");
        assert_eq!(turns[0].events[0].event, AgentEvent::text("Hello"));
        assert_eq!(turns[0].events[1].seq, 2);
        let list = st.list_sessions(HashSet::new()).await.unwrap();
        assert_eq!(list[0].status, "error");
        let running: HashSet<String> = [s.id.clone()].into();
        assert_eq!(st.list_sessions(running).await.unwrap()[0].status, "running");

        let m = st.update_memory(&s.id, MemoryPatch { goal: Some("g".into()), ..Default::default() }).await.unwrap();
        assert_eq!(m.goal, "g");
        let states = st.reset_states_for_compact(&s.id, 1).await.unwrap();
        assert_eq!(states.len(), 3);

        let usage = st.usage_summary().await.unwrap();
        assert_eq!(usage["totalTurns"], 1);
        assert_eq!(usage["totalInputTokens"], 5);
        assert_eq!(usage["byWorkspace"][0]["key"], "C:/w");
        assert_eq!(usage["byModel"][0]["inputTokens"], 5);

        // "Hello" was streamed as two deltas; the prompt is "hi".
        let hits = st.search_history("HÉLLO", 10).await.unwrap();
        assert_eq!((hits[0]["role"].as_str(), hits[0]["snippet"].as_str()), (Some("assistant"), Some("Hello")));
        assert_eq!(st.search_history("hi", 10).await.unwrap()[0]["role"], "user");
        assert!(st.search_history("  ", 10).await.unwrap().is_empty());

        st.delete_session(&s.id).await.unwrap();
        let left: i64 = st.db.run(|c| Ok(c.query_row("SELECT COUNT(*) FROM ai_events", [], |r| r.get(0))?)).await.unwrap();
        assert_eq!(left, 0, "cascade delete");
    }

    #[tokio::test]
    async fn session_patch_can_null_provider_session() {
        let st = store().await;
        let mut n = new_session();
        n.provider_session_id = Some("x".into());
        let s = st.create_session(n).await.unwrap();
        let p: SessionPatch = serde_json::from_value(serde_json::json!({"providerSessionId": null})).unwrap();
        assert_eq!(st.update_session(&s.id, p).await.unwrap().provider_session_id, None);
        let p: SessionPatch = serde_json::from_value(serde_json::json!({"title": "t"})).unwrap();
        let u = st.update_session(&s.id, p).await.unwrap();
        assert_eq!(u.title, "t");
    }

    #[tokio::test]
    async fn writer_batches() {
        let st = store().await;
        let s = st.create_session(new_session()).await.unwrap();
        let t = st
            .create_turn(NewTurn { session_id: s.id.clone(), provider: ProviderId::Codex, model: "".into(), user_prompt: "x".into(), attachments: vec![], pre_tree_hash: None, status: "running".into() })
            .await
            .unwrap();
        let w = EventWriter::new(st.clone());
        for i in 0..500 {
            w.push(&t.id, AgentEvent::text(i.to_string()));
        }
        w.flush().await.unwrap();
        assert_eq!(st.get_turn(&t.id).await.unwrap().unwrap().events.len(), 1);
    }
}
