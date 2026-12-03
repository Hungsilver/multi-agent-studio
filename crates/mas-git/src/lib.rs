//! Git Studio module. Also a library for the AI module (checkpoints, worktrees, conflicts).

pub mod checkpoint;
pub mod graph;
pub mod hunks;
pub mod ops;
pub mod runner;
pub mod status;
pub mod types;
pub mod worktree;

use std::sync::Arc;

use mas_core::{route, Args, Module, Result, Router};
use serde::Deserialize;
use serde_json::Value;

use crate::hunks::HunkAction;
use crate::types::{CommitPlanGroupInput, FileChange, GitGraphQuery};

pub struct GitModule;

impl GitModule {
    pub fn new() -> Arc<Self> {
        Arc::new(Self)
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Flags {
    amend: Option<bool>,
    rebase: Option<bool>,
    force_with_lease: Option<bool>,
    push_tags: Option<bool>,
    start_point: Option<String>,
    checkout: Option<bool>,
    no_fast_forward: Option<bool>,
    allow_markers: Option<bool>,
}

fn flags(a: &Args, i: usize) -> Result<Flags> {
    Ok(a.opt::<Flags>(i)?.unwrap_or_default())
}

/// `getCommitGraph(dir, countOrQuery)` accepts a number or a query object.
fn graph_query(a: &Args, i: usize) -> Result<GitGraphQuery> {
    Ok(match a.opt::<Value>(i)? {
        None => GitGraphQuery::default(),
        Some(Value::Number(n)) => GitGraphQuery { count: n.as_i64(), ..Default::default() },
        Some(v) => serde_json::from_value(v)?,
    })
}

impl Module for GitModule {
    fn id(&self) -> &'static str {
        "git"
    }

    fn routes(self: Arc<Self>, r: &mut Router) {
        let s = self;
        // Working copy
        route!(r, s, "getRepoSummary", |_s, a| Ok(status::summary(&a.get::<String>(0)?, a.or(1, false)?).await));
        route!(r, s, "getWorkingChanges", |_s, a| Ok(status::working_changes(&a.get::<String>(0)?).await));
        route!(r, s, "getFileDiff", |_s, a| status::file_diff(&a.get::<String>(0)?, &a.get::<String>(1)?, a.get(2)?, &a.get::<String>(3)?).await);
        route!(r, s, "getTurnDiff", |_s, a| {
            let post: Option<String> = a.opt(2)?;
            Ok(status::turn_changed_files(&a.get::<String>(0)?, &a.get::<String>(1)?, post.as_deref()).await)
        });
        route!(r, s, "getTurnFileDiff", |_s, a| {
            let post: Option<String> = a.opt(2)?;
            status::turn_file_diff(&a.get::<String>(0)?, &a.get::<String>(1)?, post.as_deref(), &a.get::<String>(3)?).await
        });
        route!(r, s, "stageFiles", |_s, a| status::stage(&a.get::<String>(0)?, &a.or::<Vec<String>>(1, vec![])?, a.get(2)?, a.or(3, false)?).await);
        route!(r, s, "commitChanges", |_s, a| status::commit(&a.get::<String>(0)?, &a.get::<String>(1)?, flags(&a, 2)?.amend.unwrap_or(false)).await);
        route!(r, s, "getLastCommitMessage", |_s, a| Ok(status::last_commit_message(&a.get::<String>(0)?).await));
        route!(r, s, "revertWorkingFile", |_s, a| status::revert_file(&a.get::<String>(0)?, &a.get::<FileChange>(1)?).await);
        route!(r, s, "applyHunkPatch", |_s, a| {
            let action = HunkAction::parse(&a.get::<String>(3)?)?;
            let expected: Option<Vec<String>> = a.opt(5)?;
            ops::apply_patch(&a.get::<String>(0)?, &a.get::<String>(1)?, a.get(2)?, action, a.get(4)?, None, expected.as_deref()).await
        });
        route!(r, s, "applyLinesPatch", |_s, a| {
            let action = HunkAction::parse(&a.get::<String>(3)?)?;
            let sel: Vec<usize> = a.get(5)?;
            let expected: Option<Vec<String>> = a.opt(6)?;
            ops::apply_patch(&a.get::<String>(0)?, &a.get::<String>(1)?, a.get(2)?, action, a.get(4)?, Some(&sel), expected.as_deref()).await
        });

        // History & branches
        route!(r, s, "listBranches", |_s, a| Ok(graph::branches(&a.get::<String>(0)?).await));
        route!(r, s, "getCommitGraph", |_s, a| Ok(graph::graph(&a.get::<String>(0)?, graph_query(&a, 1)?).await));
        route!(r, s, "getCommitDetail", |_s, a| graph::commit_detail(&a.get::<String>(0)?, &a.get::<String>(1)?).await);
        route!(r, s, "getCommitFileDiff", |_s, a| graph::commit_file_diff(&a.get::<String>(0)?, &a.get::<String>(1)?, &a.get::<String>(2)?).await);
        route!(r, s, "getCommitRangeDiff", |_s, a| graph::range_diff(&a.get::<String>(0)?, &a.get::<String>(1)?, &a.get::<String>(2)?).await);
        route!(r, s, "getCommitRangeFileDiff", |_s, a| {
            graph::range_file_diff(&a.get::<String>(0)?, &a.get::<String>(1)?, &a.get::<String>(2)?, &a.get::<String>(3)?).await
        });
        route!(r, s, "getCommitPatch", |_s, a| graph::commit_patch(&a.get::<String>(0)?, &a.get::<String>(1)?).await);
        route!(r, s, "switchBranch", |_s, a| graph::switch_branch(&a.get::<String>(0)?, &a.get::<String>(1)?, a.or(2, false)?, a.or(3, false)?).await);
        route!(r, s, "createFlowBranch", |_s, a| {
            graph::create_flow_branch(&a.get::<String>(0)?, &a.get::<String>(1)?, &a.get::<String>(2)?, a.or(3, false)?).await
        });
        route!(r, s, "pushBranchForMr", |_s, a| graph::push_for_mr(&a.get::<String>(0)?).await);
        route!(r, s, "getRepoOperationState", |_s, a| Ok(ops::operation_state(&a.get::<String>(0)?).await));
        route!(r, s, "fetchAllRemotes", |_s, a| ops::fetch_all(&a.get::<String>(0)?, a.or(1, true)?).await);
        route!(r, s, "pullCurrentBranch", |_s, a| ops::pull(&a.get::<String>(0)?, flags(&a, 1)?.rebase.unwrap_or(false)).await);
        route!(r, s, "pushCurrentBranch", |_s, a| {
            let f = flags(&a, 1)?;
            ops::push(&a.get::<String>(0)?, f.force_with_lease.unwrap_or(false), f.push_tags.unwrap_or(false)).await
        });
        route!(r, s, "createGitBranch", |_s, a| {
            let f = flags(&a, 2)?;
            ops::create_branch(&a.get::<String>(0)?, &a.get::<String>(1)?, f.start_point, f.checkout != Some(false)).await
        });
        route!(r, s, "renameGitBranch", |_s, a| ops::rename_branch(&a.get::<String>(0)?, &a.get::<String>(1)?, &a.get::<String>(2)?).await);
        route!(r, s, "deleteGitBranch", |_s, a| ops::delete_branch(&a.get::<String>(0)?, &a.get::<String>(1)?, a.or(2, false)?).await);
        route!(r, s, "deleteRemoteBranch", |_s, a| ops::delete_remote_branch(&a.get::<String>(0)?, &a.get::<String>(1)?, &a.get::<String>(2)?).await);
        route!(r, s, "mergeGitBranch", |_s, a| ops::merge(&a.get::<String>(0)?, &a.get::<String>(1)?, flags(&a, 2)?.no_fast_forward.unwrap_or(false)).await);
        route!(r, s, "rebaseGitBranch", |_s, a| ops::rebase(&a.get::<String>(0)?, &a.get::<String>(1)?).await);
        route!(r, s, "continueOrAbortGitOp", |_s, a| ops::continue_or_abort(&a.get::<String>(0)?, &a.get::<String>(1)?, &a.get::<String>(2)?).await);

        // Stash, tags, remotes
        route!(r, s, "listGitStashes", |_s, a| Ok(ops::list_stashes(&a.get::<String>(0)?).await));
        route!(r, s, "saveGitStash", |_s, a| ops::save_stash(&a.get::<String>(0)?, a.opt(1)?, a.or(2, true)?).await);
        route!(r, s, "applyOrPopGitStash", |_s, a| ops::apply_stash(&a.get::<String>(0)?, &a.get::<String>(1)?, a.or(2, false)?).await);
        route!(r, s, "dropGitStash", |_s, a| ops::drop_stash(&a.get::<String>(0)?, &a.get::<String>(1)?).await);
        route!(r, s, "getGitStashDiff", |_s, a| ops::stash_diff(&a.get::<String>(0)?, &a.get::<String>(1)?).await);
        route!(r, s, "createGitTag", |_s, a| ops::create_tag(&a.get::<String>(0)?, &a.get::<String>(1)?, a.opt(2)?, a.opt(3)?).await);
        route!(r, s, "deleteGitTag", |_s, a| ops::delete_tag(&a.get::<String>(0)?, &a.get::<String>(1)?).await);
        route!(r, s, "pushGitTag", |_s, a| ops::push_tag(&a.get::<String>(0)?, &a.get::<String>(1)?, a.opt(2)?).await);
        route!(r, s, "deleteRemoteGitTag", |_s, a| ops::delete_remote_tag(&a.get::<String>(0)?, &a.get::<String>(1)?, a.opt(2)?).await);
        route!(r, s, "listGitRemotes", |_s, a| Ok(ops::list_remotes(&a.get::<String>(0)?).await));
        route!(r, s, "addGitRemote", |_s, a| ops::add_remote(&a.get::<String>(0)?, &a.get::<String>(1)?, &a.get::<String>(2)?).await);
        route!(r, s, "setGitRemoteUrl", |_s, a| ops::set_remote_url(&a.get::<String>(0)?, &a.get::<String>(1)?, &a.get::<String>(2)?).await);
        route!(r, s, "removeGitRemote", |_s, a| ops::remove_remote(&a.get::<String>(0)?, &a.get::<String>(1)?).await);
        route!(r, s, "cloneGitRepository", |_s, a| ops::clone(&a.get::<String>(0)?, &a.get::<String>(1)?, a.opt(2)?).await);
        route!(r, s, "listGitReflog", |_s, a| Ok(ops::reflog(&a.get::<String>(0)?, a.opt(1)?).await));
        route!(r, s, "addPathToGitignore", |_s, a| ops::add_to_gitignore(&a.get::<String>(0)?, &a.get::<String>(1)?).await);
        route!(r, s, "executeCommitPlan", |_s, a| ops::execute_commit_plan(&a.get::<String>(0)?, a.get::<Vec<CommitPlanGroupInput>>(1)?).await);
        route!(r, s, "cherryPickGitCommit", |_s, a| ops::cherry_pick(&a.get::<String>(0)?, &a.get::<String>(1)?).await);
        route!(r, s, "revertGitCommit", |_s, a| ops::revert_commit(&a.get::<String>(0)?, &a.get::<String>(1)?).await);
        route!(r, s, "resetGitToCommit", |_s, a| ops::reset_to(&a.get::<String>(0)?, &a.get::<String>(1)?, &a.get::<String>(2)?).await);
        route!(r, s, "checkoutGitCommit", |_s, a| ops::checkout_commit(&a.get::<String>(0)?, &a.get::<String>(1)?).await);

        // Worktrees & conflicts
        route!(r, s, "listWorktrees", |_s, a| Ok(worktree::list(&a.get::<String>(0)?).await));
        route!(r, s, "removeWorktree", |_s, a| worktree::remove(&a.get::<String>(0)?, &a.get::<String>(1)?, a.or(2, false)?, a.or(3, false)?).await);
        route!(r, s, "mergeWorktreeToCurrent", |_s, a| worktree::merge_branch(&a.get::<String>(0)?, &a.get::<String>(1)?).await);
        route!(r, s, "prepareAndMergeWorktree", |_s, a| {
            worktree::prepare_and_merge(&a.get::<String>(0)?, &a.get::<String>(1)?, &a.get::<String>(2)?, a.opt(3)?.unwrap_or_default()).await
        });
        route!(r, s, "getMergeConflictStatus", |_s, a| Ok(worktree::conflict_status(&a.get::<String>(0)?).await));
        route!(r, s, "resolveMergeConflictFile", |_s, a| {
            let allow = flags(&a, 4)?.allow_markers.unwrap_or(false);
            worktree::resolve_file(&a.get::<String>(0)?, &a.get::<String>(1)?, &a.get::<String>(2)?, a.opt(3)?, allow).await
        });
        route!(r, s, "unresolveConflictFile", |_s, a| worktree::unresolve_file(&a.get::<String>(0)?, &a.get::<String>(1)?, a.opt(2)?).await);
        route!(r, s, "finalizeWorktreeMerge", |_s, a| worktree::finalize(&a.get::<String>(0)?, &a.get::<String>(1)?, a.opt(2)?).await);
    }
}
