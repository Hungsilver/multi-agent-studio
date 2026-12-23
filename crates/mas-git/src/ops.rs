//! Branch, merge, rebase, stash, tag, remote and history operations.

use std::path::Path;

use mas_core::{fail, AppError, Result};
use once_cell::sync::Lazy;
use regex::Regex;

use crate::hunks::{self, HunkAction};
use crate::runner::{checked, ck, git, lines, repo_root, require_root, run, Opts};
use crate::status::{commit, file_diff};
use crate::types::*;
use crate::worktree::{collect_conflicts, git_dir};

static HASH: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[0-9a-fA-F]{7,40}$").unwrap());
static STASH: Lazy<Regex> = Lazy::new(|| Regex::new(r"^stash@\{(\d+)\}$").unwrap());
static REMOTE_V: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(\S+)\t(.+?)\s+\((fetch|push)\)$").unwrap());
static CLONE_URL: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^(https?://|ssh://|git@)\S+$").unwrap());

pub fn valid_ref(r: &str) -> Result<String> {
    let t = r.trim();
    let bad = t.is_empty()
        || t.starts_with('-')
        || t.starts_with('/')
        || t.ends_with('/')
        || t.ends_with('.')
        || t.ends_with(".lock")
        || t == "@"
        || t.contains("..")
        || t.contains("@{")
        || t.chars().any(|c| c.is_whitespace() || "~^:?*[]\\".contains(c));
    if bad {
        fail!("INVALID_REF", "Tên ref/nhánh không hợp lệ: \"{r}\"");
    }
    Ok(t.to_string())
}

pub fn valid_hash(h: &str) -> Result<String> {
    let t = h.trim();
    if !HASH.is_match(t) {
        fail!("INVALID_REF", "Mã commit không hợp lệ: \"{h}\"");
    }
    Ok(t.to_string())
}

pub fn valid_stash(r: &str) -> Result<String> {
    let t = r.trim();
    if !STASH.is_match(t) {
        fail!("INVALID_REF", "Mã stash không hợp lệ: \"{r}\"");
    }
    Ok(t.to_string())
}

fn ref_or_hash(r: &str) -> Result<String> {
    if HASH.is_match(r.trim()) {
        valid_hash(r)
    } else {
        valid_ref(r)
    }
}

pub async fn operation_state(dir: &str) -> RepoOperationState {
    let Some(root) = repo_root(dir).await else {
        return RepoOperationState { state: "none", head_branch: String::new(), incoming_ref: None, conflict_count: 0 };
    };
    let gd = git_dir(&root).await;
    let (head, conf) = futures::join!(
        git(&root, &["rev-parse", "--abbrev-ref", "HEAD"]),
        git(&root, &["diff", "--name-only", "--diff-filter=U"])
    );
    let head_branch = if head.ok() { head.stdout.trim().to_string() } else { "HEAD".into() };
    let conflict_count = lines(&conf.stdout).filter(|l| !l.trim().is_empty()).count() as u32;
    let state = if gd.join("MERGE_HEAD").exists() {
        "merge"
    } else if gd.join("rebase-merge").exists() || gd.join("rebase-apply").exists() {
        "rebase"
    } else if gd.join("CHERRY_PICK_HEAD").exists() {
        "cherry-pick"
    } else if gd.join("REVERT_HEAD").exists() {
        "revert"
    } else {
        "none"
    };
    let incoming_ref = if state == "merge" {
        let refs = git(&root, &["for-each-ref", "--points-at", "MERGE_HEAD", "--format=%(refname:short)", "refs/heads", "refs/remotes"]).await;
        let first = lines(&refs.stdout).map(str::trim).find(|l| !l.is_empty()).map(String::from);
        first
    } else {
        None
    };
    RepoOperationState { state, head_branch, incoming_ref, conflict_count }
}

/// Shared tail for operations that can stop on conflicts.
async fn conflict_or_err(root: &Path, out: &crate::runner::GitOut, conflict_msg: impl Fn(usize) -> String, fallback: &str) -> Result<GitActionResult> {
    let c = collect_conflicts(root).await;
    if !c.is_empty() {
        return Ok(GitActionResult::conflict(conflict_msg(c.len()), c));
    }
    Err(AppError::new("GIT", out.error_text(fallback)))
}

pub async fn fetch_all(dir: &str, prune: bool) -> Result<String> {
    let root = require_root(dir).await?;
    let mut args = vec!["fetch", "--all", "--tags"];
    if prune {
        args.push("--prune");
    }
    checked(&root, &args, Opts::timeout(90)).await?;
    Ok(if prune { "Đã fetch toàn bộ remote (--prune).".into() } else { "Đã fetch toàn bộ remote.".into() })
}

pub async fn pull(dir: &str, rebase: bool) -> Result<GitActionResult> {
    let root = require_root(dir).await?;
    let mut args = vec!["pull"];
    if rebase {
        args.push("--rebase");
    }
    let r = run(&root, &args, Opts::timeout(90)).await;
    if r.ok() {
        let m = r.stdout.trim();
        return Ok(GitActionResult::ok(if m.is_empty() { "Đã pull cập nhật mới nhất." } else { m }));
    }
    conflict_or_err(&root, &r, |n| format!("Pull phát sinh {n} file xung đột — hãy giải quyết xung đột."), "Pull thất bại").await
}

pub async fn push(dir: &str, force_with_lease: bool, push_tags: bool) -> Result<String> {
    let root = require_root(dir).await?;
    let branch = ck(&root, &["rev-parse", "--abbrev-ref", "HEAD"]).await?.trim().to_string();
    if branch.is_empty() || branch == "HEAD" {
        fail!("DETACHED", "HEAD đang detached — hãy checkout một nhánh local trước khi push.");
    }
    let has_up = git(&root, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]).await.ok();
    let mut args = vec!["push"];
    if force_with_lease {
        args.push("--force-with-lease");
    }
    if push_tags {
        args.push("--tags");
    }
    if !has_up {
        args.extend(["-u", "origin", &branch]);
    }
    let out = checked(&root, &args, Opts::timeout(120)).await?;
    Ok(if out.trim().is_empty() { format!("Đã push nhánh {branch} lên remote.") } else { out.trim().into() })
}

pub async fn create_branch(dir: &str, name: &str, start: Option<String>, checkout: bool) -> Result<String> {
    let root = require_root(dir).await?;
    let name = valid_ref(name)?;
    let start = match start.filter(|s| !s.trim().is_empty()) {
        Some(s) => Some(ref_or_hash(&s)?),
        None => None,
    };
    let mut args: Vec<&str> = if checkout { vec!["checkout", "-b", &name] } else { vec!["branch", &name] };
    if let Some(s) = &start {
        args.push(s);
    }
    ck(&root, &args).await?;
    Ok(if checkout { format!("Đã tạo và chuyển sang nhánh {name}") } else { format!("Đã tạo nhánh {name}") })
}

pub async fn rename_branch(dir: &str, old: &str, new: &str) -> Result<String> {
    let root = require_root(dir).await?;
    let (o, n) = (valid_ref(old)?, valid_ref(new)?);
    ck(&root, &["branch", "-m", "--", &o, &n]).await?;
    Ok(format!("Đã đổi tên nhánh {o} → {n}"))
}

pub async fn delete_branch(dir: &str, name: &str, force: bool) -> Result<String> {
    let root = require_root(dir).await?;
    let n = valid_ref(name)?;
    if git(&root, &["rev-parse", "--abbrev-ref", "HEAD"]).await.stdout.trim() == n {
        fail!("INVALID_INPUT", "Không thể xóa nhánh đang checkout ({n})");
    }
    ck(&root, &["branch", if force { "-D" } else { "-d" }, "--", &n]).await?;
    Ok(format!("Đã xóa nhánh {n}"))
}

pub async fn merge(dir: &str, source: &str, no_ff: bool) -> Result<GitMergeResult> {
    let root = require_root(dir).await?;
    let src = valid_ref(source)?;
    let mut args = vec!["merge", "--no-edit"];
    if no_ff {
        args.push("--no-ff");
    }
    args.push(&src);
    let r = run(&root, &args, Opts::timeout(60)).await;
    if r.ok() {
        let out = r.stdout.trim();
        if out.to_lowercase().contains("already up to date") {
            return Ok(GitMergeResult { status: "up-to-date", message: format!("Nhánh hiện tại đã cập nhật theo {src}."), conflicts: vec![] });
        }
        let msg = if out.is_empty() { format!("Đã merge {src} vào nhánh hiện tại.") } else { out.into() };
        return Ok(GitMergeResult { status: "merged", message: msg, conflicts: vec![] });
    }
    let c = collect_conflicts(&root).await;
    if !c.is_empty() {
        return Ok(GitMergeResult { status: "conflict", message: format!("Phát sinh {} file xung đột khi merge {src}.", c.len()), conflicts: c });
    }
    fail!("GIT", "{}", r.error_text("Merge thất bại"))
}

pub async fn rebase(dir: &str, target: &str) -> Result<GitActionResult> {
    let root = require_root(dir).await?;
    let t = valid_ref(target)?;
    let r = run(&root, &["rebase", &t], Opts::timeout(90)).await;
    if r.ok() {
        return Ok(GitActionResult::ok(format!("Đã rebase nhánh hiện tại lên {t}.")));
    }
    conflict_or_err(&root, &r, |n| format!("Rebase gặp {n} file xung đột — hãy giải quyết rồi Tiếp tục hoặc Hủy rebase."), "Rebase thất bại").await
}

pub async fn continue_or_abort(dir: &str, op: &str, action: &str) -> Result<GitActionResult> {
    let root = require_root(dir).await?;
    if !["merge", "rebase", "cherry-pick", "revert"].contains(&op) || !["continue", "abort"].contains(&action) {
        fail!("INVALID_INPUT", "Thao tác không hợp lệ: {op} {action}");
    }
    let flag = if action == "abort" { "--abort" } else { "--continue" };
    let r = run(&root, &["-c", "core.editor=true", op, flag], Opts::timeout(60).env("GIT_EDITOR", "true")).await;
    if r.ok() {
        return Ok(GitActionResult::ok(if action == "abort" {
            format!("Đã hủy {op} và khôi phục trạng thái trước đó.")
        } else {
            format!("Đã hoàn tất {op}.")
        }));
    }
    let fallback = format!("Thao tác {op} {flag} thất bại");
    conflict_or_err(&root, &r, |n| format!("Vẫn còn {n} file xung đột cần xử lý."), &fallback).await
}

pub async fn list_stashes(dir: &str) -> Vec<StashEntry> {
    let Some(root) = repo_root(dir).await else { return vec![] };
    let r = git(&root, &["stash", "list", "--format=%gd%x1f%gs%x1f%cr"]).await;
    if !r.ok() {
        return vec![];
    }
    let mut v = Vec::new();
    for line in lines(&r.stdout).filter(|l| !l.trim().is_empty()) {
        let f: Vec<&str> = line.split('\x1f').collect();
        let (reference, subject, date) = (f.first().copied().unwrap_or(""), f.get(1).copied().unwrap_or(""), f.get(2).copied().unwrap_or(""));
        let index = STASH.captures(reference).and_then(|c| c[1].parse().ok()).unwrap_or(v.len() as u32);
        let (branch, message) = match subject.find(':') {
            Some(i) if i > 0 => {
                let b = subject[..i].trim();
                let b = b.strip_prefix("WIP on ").or_else(|| b.strip_prefix("On ")).unwrap_or(b);
                (b.trim().to_string(), subject[i + 1..].trim().to_string())
            }
            _ => (String::new(), subject.trim().to_string()),
        };
        v.push(StashEntry {
            reference: reference.into(),
            index,
            branch,
            message: if message.is_empty() { reference.into() } else { message },
            date: date.into(),
        });
    }
    v
}

pub async fn save_stash(dir: &str, message: Option<String>, include_untracked: bool) -> Result<String> {
    let root = require_root(dir).await?;
    let msg = message.unwrap_or_default().trim().to_string();
    let mut args = vec!["stash", "push"];
    if include_untracked {
        args.push("-u");
    }
    if !msg.is_empty() {
        args.extend(["-m", &msg]);
    }
    let out = ck(&root, &args).await?;
    if out.to_lowercase().contains("no local changes to save") {
        fail!("NOTHING_TO_STASH", "Không có thay đổi nào để Stash.");
    }
    Ok(if out.trim().is_empty() { "Đã lưu Stash thành công.".into() } else { out.trim().into() })
}

pub async fn apply_stash(dir: &str, stash: &str, pop: bool) -> Result<GitActionResult> {
    let root = require_root(dir).await?;
    let s = valid_stash(stash)?;
    let r = git(&root, &["stash", if pop { "pop" } else { "apply" }, &s]).await;
    let verb = if pop { "pop" } else { "apply" };
    if r.ok() {
        return Ok(GitActionResult::ok(format!("Đã {verb} {s}.")));
    }
    let cap = if pop { "Pop" } else { "Apply" };
    conflict_or_err(&root, &r, |n| format!("{cap} {s} phát sinh {n} file xung đột."), "Thao tác stash thất bại").await
}

pub async fn drop_stash(dir: &str, stash: &str) -> Result<String> {
    let root = require_root(dir).await?;
    let s = valid_stash(stash)?;
    ck(&root, &["stash", "drop", &s]).await?;
    Ok(format!("Đã xóa {s}."))
}

pub async fn stash_diff(dir: &str, stash: &str) -> Result<String> {
    let Some(root) = repo_root(dir).await else { return Ok(String::new()) };
    let s = valid_stash(stash)?;
    let r = git(&root, &["-c", "core.quotePath=false", "stash", "show", "-p", "--include-untracked", &s]).await;
    Ok(if r.ok() { r.stdout } else { String::new() })
}

pub async fn create_tag(dir: &str, name: &str, target: Option<String>, message: Option<String>) -> Result<String> {
    let root = require_root(dir).await?;
    let n = valid_ref(name)?;
    let t = match target.filter(|t| !t.trim().is_empty()) {
        Some(t) => ref_or_hash(&t)?,
        None => "HEAD".into(),
    };
    let msg = message.unwrap_or_default().trim().to_string();
    if msg.is_empty() {
        ck(&root, &["tag", &n, &t]).await?;
    } else {
        ck(&root, &["tag", "-a", &n, &t, "-m", &msg]).await?;
    }
    Ok(format!("Đã tạo tag {n}"))
}

pub async fn delete_tag(dir: &str, name: &str) -> Result<String> {
    let root = require_root(dir).await?;
    let n = valid_ref(name)?;
    ck(&root, &["tag", "-d", &n]).await?;
    Ok(format!("Đã xóa tag {n}"))
}

async fn is_merge_commit(root: &Path, hash: &str) -> bool {
    let r = git(root, &["rev-list", "--parents", "-n", "1", hash]).await;
    r.ok() && r.stdout.split_whitespace().count() > 2
}

pub async fn cherry_pick(dir: &str, hash: &str) -> Result<GitActionResult> {
    let root = require_root(dir).await?;
    let h = valid_hash(hash)?;
    let short = &h[..7];
    let r = if is_merge_commit(&root, &h).await {
        git(&root, &["cherry-pick", "-m", "1", &h]).await
    } else {
        git(&root, &["cherry-pick", &h]).await
    };
    if r.ok() {
        return Ok(GitActionResult::ok(format!("Đã cherry-pick commit {short}.")));
    }
    conflict_or_err(&root, &r, |n| format!("Cherry-pick {short} gặp {n} file xung đột."), "Cherry-pick thất bại").await
}

pub async fn revert_commit(dir: &str, hash: &str) -> Result<GitActionResult> {
    let root = require_root(dir).await?;
    let h = valid_hash(hash)?;
    let short = &h[..7];
    let r = if is_merge_commit(&root, &h).await {
        git(&root, &["revert", "--no-edit", "-m", "1", &h]).await
    } else {
        git(&root, &["revert", "--no-edit", &h]).await
    };
    if r.ok() {
        return Ok(GitActionResult::ok(format!("Đã tạo commit revert cho {short}.")));
    }
    conflict_or_err(&root, &r, |n| format!("Revert {short} gặp {n} file xung đột."), "Revert commit thất bại").await
}

pub async fn reset_to(dir: &str, hash: &str, mode: &str) -> Result<String> {
    let root = require_root(dir).await?;
    let h = valid_hash(hash)?;
    if !["soft", "mixed", "hard"].contains(&mode) {
        fail!("INVALID_INPUT", "Chế độ reset không hợp lệ: {mode}");
    }
    ck(&root, &["reset", &format!("--{mode}"), &h]).await?;
    Ok(format!("Đã reset (--{mode}) về commit {}.", &h[..7]))
}

pub async fn checkout_commit(dir: &str, hash: &str) -> Result<String> {
    let root = require_root(dir).await?;
    let h = valid_hash(hash)?;
    ck(&root, &["checkout", "--detach", &h]).await?;
    Ok(format!("Đã checkout detached HEAD tại {}.", &h[..7]))
}

/// `expected` is the hunk the user was looking at (raw lines incl. header). If the
/// file changed since, index `hunk` may point at a different hunk, so refuse.
pub async fn apply_patch(dir: &str, file: &str, staged: bool, action: HunkAction, hunk: usize, lines_sel: Option<&[usize]>, expected: Option<&[String]>) -> Result<()> {
    if (staged && action != HunkAction::Unstage) || (!staged && action == HunkAction::Unstage) {
        fail!("INVALID_INPUT", "Hành động không khớp với trạng thái staged={staged}");
    }
    let root = require_root(dir).await?;
    let diff = file_diff(&root.to_string_lossy(), file, staged, "M").await?;
    let parsed = hunks::parse(&diff.unified_diff);
    if let Some(exp) = expected {
        let norm = |l: &String| l.trim_end_matches('\r').to_string();
        let same = parsed.hunks.get(hunk).is_some_and(|h| h.raw_lines.iter().map(norm).eq(exp.iter().map(norm)));
        if !same {
            fail!("STALE_DIFF", "Diff của file đã thay đổi. Hãy tải lại rồi thử lại.");
        }
    }
    let patch = match lines_sel {
        Some(sel) => hunks::selected_lines_patch(&parsed, hunk, sel, action)?,
        None => hunks::single_hunk_patch(&parsed, hunk)?,
    };
    let args: &[&str] = match action {
        HunkAction::Stage => &["apply", "--cached", "--recount", "--whitespace=nowarn", "-"],
        HunkAction::Unstage => &["apply", "--cached", "--reverse", "--recount", "--whitespace=nowarn", "-"],
        HunkAction::Discard => &["apply", "--reverse", "--recount", "--whitespace=nowarn", "-"],
    };
    checked(&root, args, Opts::default().stdin(patch)).await?;
    Ok(())
}

fn valid_remote_url(url: &str) -> Result<String> {
    let t = url.trim();
    if t.is_empty() || t.starts_with('-') || t.chars().any(char::is_whitespace) {
        fail!("INVALID_INPUT", "URL remote không hợp lệ: \"{url}\"");
    }
    Ok(t.into())
}

pub async fn list_remotes(dir: &str) -> Vec<RemoteInfo> {
    let Some(root) = repo_root(dir).await else { return vec![] };
    let r = git(&root, &["remote", "-v"]).await;
    let mut out: Vec<RemoteInfo> = Vec::new();
    for l in lines(&r.stdout) {
        let Some(m) = REMOTE_V.captures(l) else { continue };
        let idx = match out.iter().position(|x| x.name == m[1]) {
            Some(i) => i,
            None => {
                out.push(RemoteInfo { name: m[1].into(), fetch_url: String::new(), push_url: String::new() });
                out.len() - 1
            }
        };
        if &m[3] == "fetch" {
            out[idx].fetch_url = m[2].into();
        } else {
            out[idx].push_url = m[2].into();
        }
    }
    out
}

pub async fn add_remote(dir: &str, name: &str, url: &str) -> Result<String> {
    let root = require_root(dir).await?;
    let (n, u) = (valid_ref(name)?, valid_remote_url(url)?);
    ck(&root, &["remote", "add", &n, &u]).await?;
    Ok(format!("Đã thêm remote \"{n}\""))
}

pub async fn set_remote_url(dir: &str, name: &str, url: &str) -> Result<String> {
    let root = require_root(dir).await?;
    let (n, u) = (valid_ref(name)?, valid_remote_url(url)?);
    ck(&root, &["remote", "set-url", &n, &u]).await?;
    Ok(format!("Đã cập nhật URL remote \"{n}\""))
}

pub async fn remove_remote(dir: &str, name: &str) -> Result<String> {
    let root = require_root(dir).await?;
    let n = valid_ref(name)?;
    ck(&root, &["remote", "remove", &n]).await?;
    Ok(format!("Đã xóa remote \"{n}\""))
}

pub async fn delete_remote_branch(dir: &str, remote: &str, branch: &str) -> Result<String> {
    let root = require_root(dir).await?;
    let (r, b) = (valid_ref(remote)?, valid_ref(branch)?);
    checked(&root, &["push", &r, "--delete", &b], Opts::timeout(60)).await?;
    Ok(format!("Đã xóa nhánh remote {r}/{b}"))
}

pub async fn push_tag(dir: &str, tag: &str, remote: Option<String>) -> Result<String> {
    let root = require_root(dir).await?;
    let (t, r) = (valid_ref(tag)?, valid_ref(&remote.unwrap_or_else(|| "origin".into()))?);
    checked(&root, &["push", &r, &format!("refs/tags/{t}")], Opts::timeout(60)).await?;
    Ok(format!("Đã push tag {t} lên {r}"))
}

pub async fn delete_remote_tag(dir: &str, tag: &str, remote: Option<String>) -> Result<String> {
    let root = require_root(dir).await?;
    let (t, r) = (valid_ref(tag)?, valid_ref(&remote.unwrap_or_else(|| "origin".into()))?);
    checked(&root, &["push", &r, &format!(":refs/tags/{t}")], Opts::timeout(60)).await?;
    Ok(format!("Đã xóa tag {t} trên {r}"))
}

#[derive(Debug, serde::Serialize)]
pub struct Cloned {
    pub path: String,
    pub message: String,
}

pub async fn clone(url: &str, parent: &str, folder: Option<String>) -> Result<Cloned> {
    let u = url.trim();
    if u.is_empty() || u.starts_with('-') || !CLONE_URL.is_match(u) {
        fail!("INVALID_INPUT", "URL repository không hợp lệ (hỗ trợ https://, ssh://, git@...).");
    }
    let parent = Path::new(parent);
    if !parent.is_dir() {
        fail!("NOT_FOUND", "Thư mục đích không tồn tại.");
    }
    let raw = folder.map(|f| f.trim().to_string()).filter(|f| !f.is_empty()).unwrap_or_else(|| {
        u.split(['/', ':']).rfind(|s| !s.is_empty()).unwrap_or("cloned-repo").trim_end_matches(".git").to_string()
    });
    let mut safe = String::new();
    let mut last_dash = false;
    for c in raw.chars() {
        if "<>:\"/\\|?*".contains(c) {
            if !last_dash {
                safe.push('-');
            }
            last_dash = true;
        } else {
            safe.push(c);
            last_dash = false;
        }
    }
    let safe = safe.trim_start_matches('.').to_string();
    if safe.is_empty() || safe == "." || safe == ".." {
        fail!("INVALID_INPUT", "Tên thư mục đích không hợp lệ: \"{raw}\"");
    }
    let target = parent.join(&safe);
    if target.exists() {
        fail!("CONFLICT", "Thư mục \"{}\" đã tồn tại.", target.display());
    }
    let t = target.to_string_lossy().to_string();
    checked(parent, &["clone", "--", u, &t], Opts::timeout(180)).await?;
    Ok(Cloned { message: format!("Đã clone repository về {t}"), path: t })
}

pub async fn reflog(dir: &str, count: Option<i64>) -> Vec<ReflogEntry> {
    let Some(root) = repo_root(dir).await else { return vec![] };
    let n = count.unwrap_or(80).clamp(10, 300).to_string();
    let r = git(&root, &["reflog", "-n", &n, "--format=%H%x1f%h%x1f%gd%x1f%gs%x1f%cr"]).await;
    if !r.ok() {
        return vec![];
    }
    lines(&r.stdout)
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.split('\x1f').collect();
            let g = |i: usize| f.get(i).copied().unwrap_or("").to_string();
            let raw = g(3);
            let (action, subject) = match raw.find(':') {
                Some(i) if i > 0 => (raw[..i].trim().to_string(), raw[i + 1..].trim().to_string()),
                _ => (raw.trim().to_string(), raw.trim().to_string()),
            };
            ReflogEntry { hash: g(0), short_hash: g(1), selector: g(2), action, subject, date: g(4) }
        })
        .collect()
}

pub async fn add_to_gitignore(dir: &str, pattern: &str) -> Result<String> {
    let root = require_root(dir).await?;
    let clean = pattern.trim().replace('\\', "/");
    if clean.is_empty() {
        fail!("INVALID_INPUT", "Pattern .gitignore không được để trống");
    }
    let p = root.join(".gitignore");
    let existing = std::fs::read_to_string(&p).unwrap_or_default();
    if lines(&existing).any(|l| l.trim() == clean) {
        return Ok(format!("\"{clean}\" đã có trong .gitignore."));
    }
    let eol = if existing.contains("\r\n") { "\r\n" } else { "\n" };
    let sep = if !existing.is_empty() && !existing.ends_with('\n') { eol } else { "" };
    std::fs::write(&p, format!("{existing}{sep}{clean}{eol}"))?;
    Ok(format!("Đã thêm \"{clean}\" vào .gitignore."))
}

pub async fn execute_commit_plan(dir: &str, groups: Vec<CommitPlanGroupInput>) -> Result<ExecuteCommitPlanResult> {
    let root = require_root(dir).await?;
    let rs = root.to_string_lossy().to_string();
    let mut committed = Vec::new();
    for (i, g) in groups.into_iter().enumerate() {
        let msg = g.message.trim().to_string();
        let files: Vec<String> = g.files.iter().map(|f| f.trim().to_string()).filter(|f| !f.is_empty()).collect();
        if msg.is_empty() || files.is_empty() {
            continue;
        }
        let step: Result<String> = async {
            let _ = git(&root, &["reset", "-q"]).await;
            for chunk in files.chunks(40) {
                let mut args = vec!["add", "-A", "--"];
                args.extend(chunk.iter().map(String::as_str));
                ck(&root, &args).await?;
            }
            if ck(&root, &["diff", "--cached", "--name-only"]).await?.trim().is_empty() {
                fail!("NOTHING_STAGED", "Không có thay đổi hợp lệ để stage cho nhóm này.");
            }
            commit(&rs, &msg, false).await
        }
        .await;
        match step {
            Ok(summary) => committed.push(CommittedGroup { message: msg, files, summary }),
            Err(e) => return Ok(ExecuteCommitPlanResult { committed, failed: Some(FailedGroup { index: i, message: msg, error: e.message }) }),
        }
    }
    Ok(ExecuteCommitPlanResult { committed, failed: None })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::testutil::{s, temp_repo, write};

    #[test]
    fn validators() {
        assert!(valid_ref("feature/x").is_ok());
        for bad in ["", "-x", "a..b", "a b", "x.lock", "@", "a@{1}", "x:y", "/a", "a/"] {
            assert!(valid_ref(bad).is_err(), "{bad}");
        }
        assert!(valid_hash("abc1234").is_ok());
        assert!(valid_hash("xyz").is_err());
        assert!(valid_stash("stash@{2}").is_ok());
        assert!(valid_stash("stash@{x}; rm").is_err());
    }

    #[tokio::test]
    async fn branches_stash_tags_and_hunks() {
        let (_d, root) = temp_repo().await;
        let dir = s(&root);
        create_branch(&dir, "feat/a", None, true).await.unwrap();
        assert!(delete_branch(&dir, "feat/a", false).await.is_err(), "cannot delete current branch");
        rename_branch(&dir, "feat/a", "feat/b").await.unwrap();

        write(&root, "README.md", "hello\nchanged\n");
        write(&root, "u.txt", "untracked\n");
        save_stash(&dir, Some("wip".into()), true).await.unwrap();
        let st = list_stashes(&dir).await;
        assert_eq!(st.len(), 1);
        assert_eq!(st[0].message, "wip");
        assert!(!root.join("u.txt").exists());
        assert!(stash_diff(&dir, "stash@{0}").await.unwrap().contains("changed"));
        assert!(apply_stash(&dir, "stash@{0}", true).await.unwrap().ok);
        assert!(root.join("u.txt").exists());
        assert!(save_stash(&dir, None, false).await.is_ok());
        drop_stash(&dir, "stash@{0}").await.unwrap();

        create_tag(&dir, "v1", None, Some("rel".into())).await.unwrap();
        delete_tag(&dir, "v1").await.unwrap();

        // Hunk staging: two separated hunks, stage only the second.
        let body: String = (1..=30).map(|i| format!("line{i}\n")).collect();
        write(&root, "h.txt", &body);
        ck(&root, &["add", "h.txt"]).await.unwrap();
        ck(&root, &["commit", "-qm", "h"]).await.unwrap();
        let changed = body.replace("line2\n", "LINE2\n").replace("line28\n", "LINE28\n");
        write(&root, "h.txt", &changed);
        apply_patch(&dir, "h.txt", false, HunkAction::Stage, 1, None, None).await.unwrap();
        let cached = git(&root, &["diff", "--cached"]).await.stdout;
        assert!(cached.contains("+LINE28") && !cached.contains("+LINE2\n"), "{cached}");
        apply_patch(&dir, "h.txt", true, HunkAction::Unstage, 0, None, None).await.unwrap();
        assert!(git(&root, &["diff", "--cached"]).await.stdout.is_empty());
        assert!(apply_patch(&dir, "h.txt", true, HunkAction::Stage, 0, None, None).await.is_err());
        apply_patch(&dir, "h.txt", false, HunkAction::Discard, 0, Some(&[1, 2]), None).await.unwrap();
        assert!(std::fs::read_to_string(root.join("h.txt")).unwrap().contains("line2\n"));

        // Stale index: user saw one hunk (LINE28); a new hunk appears above it before they click.
        write(&root, "h.txt", &body.replace("line28\n", "LINE28\n"));
        let shown = hunks::parse(&file_diff(&dir, "h.txt", false, "M").await.unwrap().unified_diff).hunks[0].raw_lines.clone();
        write(&root, "h.txt", &body.replace("line2\n", "NEW2\n").replace("line28\n", "LINE28\n"));
        for action in [HunkAction::Discard, HunkAction::Stage] {
            let e = apply_patch(&dir, "h.txt", false, action, 0, None, Some(&shown)).await.unwrap_err();
            assert_eq!(e.code, "STALE_DIFF");
        }
        let now = std::fs::read_to_string(root.join("h.txt")).unwrap();
        assert!(now.contains("NEW2\n") && now.contains("LINE28\n"), "nothing applied");
        assert!(git(&root, &["diff", "--cached"]).await.stdout.is_empty());
        let fresh = hunks::parse(&file_diff(&dir, "h.txt", false, "M").await.unwrap().unified_diff).hunks[1].raw_lines.clone();
        apply_patch(&dir, "h.txt", false, HunkAction::Discard, 1, None, Some(&fresh)).await.unwrap();
        let now = std::fs::read_to_string(root.join("h.txt")).unwrap();
        assert!(now.contains("NEW2\n") && now.contains("line28\n"));
    }

    #[tokio::test]
    async fn merge_conflict_then_abort_and_commit_plan() {
        let (_d, root) = temp_repo().await;
        let dir = s(&root);
        create_branch(&dir, "other", None, true).await.unwrap();
        write(&root, "README.md", "theirs\n");
        ck(&root, &["commit", "-qam", "t"]).await.unwrap();
        ck(&root, &["checkout", "-q", "main"]).await.unwrap();
        write(&root, "README.md", "ours\n");
        ck(&root, &["commit", "-qam", "o"]).await.unwrap();
        let m = merge(&dir, "other", false).await.unwrap();
        assert_eq!(m.status, "conflict");
        let op = operation_state(&dir).await;
        assert_eq!((op.state, op.incoming_ref.as_deref()), ("merge", Some("other")));
        assert!(continue_or_abort(&dir, "merge", "abort").await.unwrap().ok);
        assert_eq!(operation_state(&dir).await.state, "none");

        write(&root, "a.txt", "a\n");
        write(&root, "b.txt", "b\n");
        let r = execute_commit_plan(
            &dir,
            vec![
                CommitPlanGroupInput { message: "add a".into(), files: vec!["a.txt".into()] },
                CommitPlanGroupInput { message: "add b".into(), files: vec!["b.txt".into()] },
                CommitPlanGroupInput { message: "nothing".into(), files: vec!["zzz.txt".into()] },
            ],
        )
        .await
        .unwrap();
        assert_eq!(r.committed.len(), 2);
        assert_eq!(r.failed.unwrap().index, 2);
        assert!(reflog(&dir, None).await.len() >= 2);
        assert_eq!(add_to_gitignore(&dir, "dist/").await.unwrap(), "Đã thêm \"dist/\" vào .gitignore.");
        assert!(add_to_gitignore(&dir, "dist/").await.unwrap().contains("đã có"));
    }

    #[tokio::test]
    async fn remotes_push_pull_tags_and_clone_validation() {
        let (_d, root) = temp_repo().await;
        let dir = s(&root);
        let bare_dir = tempfile::tempdir().unwrap();
        let bare = mas_core::paths::dunce_canon(bare_dir.path()).unwrap();
        ck(&bare, &["init", "-q", "--bare", "-b", "main"]).await.unwrap();
        let url = s(&bare).replace('\\', "/");

        add_remote(&dir, "origin", &url).await.unwrap();
        assert!(add_remote(&dir, "bad", "has space").await.is_err());
        let r = list_remotes(&dir).await;
        assert_eq!((r[0].name.as_str(), r[0].fetch_url.as_str()), ("origin", url.as_str()));

        // First push sets upstream automatically.
        push(&dir, false, false).await.unwrap();
        assert_eq!(crate::status::summary(&dir, false).await.upstream.as_deref(), Some("origin/main"));

        create_tag(&dir, "v1.0", None, None).await.unwrap();
        push_tag(&dir, "v1.0", None).await.unwrap();
        assert!(git(&bare, &["tag"]).await.stdout.contains("v1.0"));
        delete_remote_tag(&dir, "v1.0", None).await.unwrap();
        assert!(!git(&bare, &["tag"]).await.stdout.contains("v1.0"));

        create_branch(&dir, "feature/x", None, true).await.unwrap();
        push(&dir, false, false).await.unwrap();
        assert!(git(&bare, &["branch"]).await.stdout.contains("feature/x"));
        delete_remote_branch(&dir, "origin", "feature/x").await.unwrap();
        assert!(!git(&bare, &["branch"]).await.stdout.contains("feature/x"));

        // Another clone pushes; we fetch and pull it.
        let other_dir = tempfile::tempdir().unwrap();
        let other = other_dir.path().join("o");
        ck(other_dir.path(), &["clone", "-q", &url, &s(&other)]).await.unwrap();
        for a in [vec!["config", "user.email", "o@e.st"], vec!["config", "user.name", "O"], vec!["config", "commit.gpgsign", "false"]] {
            ck(&other, &a).await.unwrap();
        }
        write(&other, "remote.txt", "from other\n");
        ck(&other, &["add", "-A"]).await.unwrap();
        ck(&other, &["commit", "-qm", "remote change"]).await.unwrap();
        ck(&other, &["push", "-q", "origin", "main"]).await.unwrap();
        ck(&root, &["checkout", "-q", "main"]).await.unwrap();
        fetch_all(&dir, true).await.unwrap();
        assert_eq!(crate::status::summary(&dir, false).await.behind, 1);
        assert!(pull(&dir, false).await.unwrap().ok);
        assert!(root.join("remote.txt").exists());

        set_remote_url(&dir, "origin", "https://example.com/x.git").await.unwrap();
        assert_eq!(list_remotes(&dir).await[0].push_url, "https://example.com/x.git");
        remove_remote(&dir, "origin").await.unwrap();
        assert!(list_remotes(&dir).await.is_empty());

        // Clone only accepts real remote URLs and never overwrites an existing folder.
        assert!(clone("--upload-pack=evil", &dir, None).await.is_err());
        assert!(clone("C:/local/path", &dir, None).await.is_err());
        assert!(clone("https://example.com/x.git", &dir, Some(".".into())).await.is_err());
    }
}
