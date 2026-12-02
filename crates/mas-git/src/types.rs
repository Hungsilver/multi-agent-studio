//! Wire types, matching `ui/src/shared/types/git.ts`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HeadCommit {
    pub short_hash: String,
    pub subject: String,
    pub author: String,
    pub date: String,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct IncomingChanges {
    pub files: u32,
    pub added: u32,
    pub modified: u32,
    pub deleted: u32,
    pub renamed: u32,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RepoSummary {
    pub is_repo: bool,
    pub root: String,
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub added_lines: u32,
    pub deleted_lines: u32,
    pub untracked_count: u32,
    pub dirty_count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head_commit: Option<HeadCommit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incoming_changes: Option<IncomingChanges>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub code: String,
    pub staged: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub additions: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deletions: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DiffResult {
    pub path: String,
    pub original: String,
    pub modified: String,
    pub unified_diff: String,
    pub is_binary: bool,
}

impl DiffResult {
    pub fn empty(path: &str) -> Self {
        Self { path: path.to_string(), ..Default::default() }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInfo {
    pub path: String,
    pub branch: String,
    pub head: String,
    pub is_main: bool,
    pub locked: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BranchInfo {
    pub kind: &'static str,
    pub name: String,
    pub current: bool,
    pub upstream: String,
    pub track: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GraphSegment {
    pub kind: u8,
    pub from_col: usize,
    pub to_col: usize,
    pub color_index: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitNode {
    pub hash: String,
    pub short_hash: String,
    pub author: String,
    pub date: String,
    pub refs: String,
    pub subject: String,
    pub is_merge: bool,
    pub col: usize,
    pub color_index: usize,
    pub lanes: usize,
    pub segments: Vec<GraphSegment>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NameStatus {
    pub code: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CommitDetail {
    pub hash: String,
    pub info: String,
    pub files: Vec<NameStatus>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RangeFile {
    pub code: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additions: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deletions: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitRangeDiff {
    pub from_hash: String,
    pub to_hash: String,
    pub files: Vec<RangeFile>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MergeConflictFile {
    pub file_path: String,
    pub ours_content: String,
    pub theirs_content: String,
    pub merged_content: String,
    pub base_content: Option<String>,
    pub conflict_kind: Option<&'static str>,
    pub conflict_count: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeWorktreeResult {
    pub status: &'static str,
    pub message: String,
    pub repo_root: String,
    pub source_branch: String,
    pub target_branch: String,
    pub conflicts: Vec<MergeConflictFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dirty_files: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StashEntry {
    #[serde(rename = "ref")]
    pub reference: String,
    pub index: u32,
    pub branch: String,
    pub message: String,
    pub date: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoOperationState {
    pub state: &'static str,
    pub head_branch: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incoming_ref: Option<String>,
    pub conflict_count: u32,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GitGraphQuery {
    pub count: Option<i64>,
    pub branch: Option<String>,
    pub search: Option<String>,
    pub author: Option<String>,
    pub file_path: Option<String>,
    pub first_parent: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GitMergeResult {
    pub status: &'static str,
    pub message: String,
    pub conflicts: Vec<MergeConflictFile>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GitActionResult {
    pub ok: bool,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflicts: Option<Vec<MergeConflictFile>>,
}

impl GitActionResult {
    pub fn ok(message: impl Into<String>) -> Self {
        Self { ok: true, message: message.into(), conflicts: None }
    }
    pub fn conflict(message: impl Into<String>, conflicts: Vec<MergeConflictFile>) -> Self {
        Self { ok: false, message: message.into(), conflicts: Some(conflicts) }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteInfo {
    pub name: String,
    pub fetch_url: String,
    pub push_url: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReflogEntry {
    pub hash: String,
    pub short_hash: String,
    pub selector: String,
    pub action: String,
    pub subject: String,
    pub date: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitPlanGroupInput {
    pub message: String,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CommittedGroup {
    pub message: String,
    pub files: Vec<String>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FailedGroup {
    pub index: usize,
    pub message: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExecuteCommitPlanResult {
    pub committed: Vec<CommittedGroup>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<FailedGroup>,
}
