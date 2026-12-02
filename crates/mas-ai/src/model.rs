//! AI wire types (match `ui/src/shared/types/ai.ts`).

use serde::{Deserialize, Serialize};

use crate::events::AgentEvent;
use crate::providers::ProviderId;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Attachment {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub workspace_id: String,
    pub workspace_path: String,
    pub provider: ProviderId,
    pub provider_session_id: Option<String>,
    pub title: String,
    pub model: String,
    pub effort: String,
    pub permission_mode: String,
    pub worktree_path: Option<String>,
    pub worktree_branch: Option<String>,
    pub worktree_base_branch: Option<String>,
    pub pinned: bool,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StoredEvent {
    pub id: i64,
    pub turn_id: String,
    pub seq: i64,
    pub event: AgentEvent,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    pub id: String,
    pub session_id: String,
    pub turn_index: i64,
    pub provider: ProviderId,
    pub model: String,
    pub user_prompt: String,
    pub attachments: Vec<Attachment>,
    pub pre_tree_hash: Option<String>,
    pub post_tree_hash: Option<String>,
    pub untracked_backup_id: Option<String>,
    pub status: String,
    pub duration_ms: Option<i64>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub cost_usd: Option<f64>,
    pub events: Vec<StoredEvent>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    pub session_id: String,
    pub goal: String,
    pub summary: String,
    pub decisions: Vec<String>,
    pub pinned_notes: Vec<String>,
    pub key_files: Vec<String>,
    pub active_skill_ids: Vec<String>,
    pub compacted_up_to_turn_index: i64,
    pub updated_at: String,
}

/// Partial update for [`Memory`].
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MemoryPatch {
    pub goal: Option<String>,
    pub summary: Option<String>,
    pub decisions: Option<Vec<String>>,
    pub pinned_notes: Option<Vec<String>>,
    pub key_files: Option<Vec<String>>,
    pub active_skill_ids: Option<Vec<String>>,
    pub compacted_up_to_turn_index: Option<i64>,
}

impl MemoryPatch {
    pub fn apply(self, m: &mut Memory) {
        if let Some(v) = self.goal {
            m.goal = v;
        }
        if let Some(v) = self.summary {
            m.summary = v;
        }
        if let Some(v) = self.decisions {
            m.decisions = v;
        }
        if let Some(v) = self.pinned_notes {
            m.pinned_notes = v;
        }
        if let Some(v) = self.key_files {
            m.key_files = v;
        }
        if let Some(v) = self.active_skill_ids {
            m.active_skill_ids = v;
        }
        if let Some(v) = self.compacted_up_to_turn_index {
            m.compacted_up_to_turn_index = v;
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderState {
    pub session_id: String,
    pub provider: ProviderId,
    pub provider_session_id: Option<String>,
    pub last_synced_turn_index: i64,
    pub updated_at: String,
}

/// Partial update for a session coming from the UI or the orchestrator.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SessionPatch {
    pub title: Option<String>,
    pub provider: Option<ProviderId>,
    #[serde(default, deserialize_with = "double_option")]
    pub provider_session_id: Option<Option<String>>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    pub pinned: Option<bool>,
}

/// Distinguishes "absent" (outer None) from explicit `null` (Some(None)).
fn double_option<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Ok(Some(Option::<String>::deserialize(d)?))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDetail {
    pub session: Session,
    pub turns: Vec<Turn>,
    pub memory: Memory,
    pub provider_states: Vec<ProviderState>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OrchestratorConfig {
    pub enabled: bool,
    pub planner_provider: Option<ProviderId>,
    #[serde(default)]
    pub planner_model: String,
    pub executor_provider: Option<ProviderId>,
    #[serde(default)]
    pub executor_model: String,
    #[serde(default)]
    pub auto_execute: bool,
    #[serde(default)]
    pub verify_after_execute: bool,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SendPromptRequest {
    pub session_id: String,
    pub prompt: String,
    pub provider: Option<ProviderId>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    pub orchestrator: Option<OrchestratorConfig>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSessionRequest {
    pub workspace_path: String,
    pub provider: ProviderId,
    pub title: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    #[serde(default)]
    pub use_worktree: bool,
    pub worktree_branch_name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactResult {
    pub memory: Memory,
    pub provider_states: Vec<ProviderState>,
    pub compacted_turns_count: u32,
    pub before_tokens: u64,
    pub after_tokens: u64,
    pub trigger: String,
}
