//! Worktrees and merge conflicts.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use mas_core::{fail, AppError, Result};

use crate::runner::{checked, ck, git, lines, repo_root, run, safe_path, Opts};
use crate::types::*;

pub const WORKTREE_DIR: &str = ".mas-worktrees";

fn ensure_exclude_rule(root: &Path) {
    let p = root.join(".git").join("info").join("exclude");
    let rule = format!("{WORKTREE_DIR}/");
    let _ = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(p.parent().unwrap())?;
        let cur = std::fs::read_to_string(&p).unwrap_or_default();
        if !lines(&cur).any(|l| l.trim() == rule) {
            let sep = if !cur.is_empty() && !cur.ends_with('\n') { "\n" } else { "" };
            std::fs::write(&p, format!("{cur}{sep}{rule}\n"))?;
        }
        Ok(())
    })();
}

pub fn sanitize_slug(raw: &str) -> String {
    let mut s = String::new();
    let mut dash = false;
    for c in raw.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            s.push(c);
            dash = false;
        } else if !dash {
            s.push('-');
            dash = true;
        }
    }
    let s: String = s.trim_matches('-').chars().take(36).collect();
    if s.is_empty() {
        format!("task-{}", base36(now_ms()))
    } else {
        s
    }
}

fn now_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

fn base36(mut n: u128) -> String {
    const D: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut v = Vec::new();
    while n > 0 {
        v.push(D[(n % 36) as usize]);
        n /= 36;
    }
    if v.is_empty() {
        v.push(b'0');
    }
    v.reverse();
    String::from_utf8(v).unwrap()
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedWorktree {
    pub repo_root: String,
    pub worktree_path: String,
    pub branch: String,
    pub base_branch: String,
}

pub async fn create_isolated(dir: &str, slug: Option<&str>) -> Result<CreatedWorktree> {
    let root = repo_root(dir)
        .await
        .ok_or_else(|| AppError::new("NOT_A_REPO", "Thư mục này chưa phải Git repository nên không thể tạo Worktree."))?;
    if !git(&root, &["rev-parse", "--verify", "HEAD"]).await.ok() {
        fail!("NO_COMMITS", "Repository chưa có commit nào — hãy tạo commit đầu tiên trước khi bật Worktree.");
    }
    ensure_exclude_rule(&root);
    let base = ck(&root, &["rev-parse", "--abbrev-ref", "HEAD"]).await?.trim().to_string();
    let slug = sanitize_slug(slug.unwrap_or(&format!("ai-{}", base36(now_ms()))));
    let mut branch = format!("ai/{slug}");
    let mut path = root.join(WORKTREE_DIR).join(&slug);
    let exists = git(&root, &["rev-parse", "--verify", &format!("refs/heads/{branch}")]).await.ok();
    if path.exists() || exists {
        let suffix = &mas_core::new_id()[..4];
        branch = format!("ai/{slug}-{suffix}");
        path = root.join(WORKTREE_DIR).join(format!("{slug}-{suffix}"));
    }
    std::fs::create_dir_all(path.parent().unwrap())?;
    let p = path.to_string_lossy().to_string();
    checked(&root, &["worktree", "add", "-b", &branch, &p, "HEAD"], Opts::timeout(30)).await?;
    Ok(CreatedWorktree { repo_root: root.to_string_lossy().into(), worktree_path: p, branch, base_branch: base })
}

pub async fn list(dir: &str) -> Vec<WorktreeInfo> {
    let Some(root) = repo_root(dir).await else { return vec![] };
    let r = git(&root, &["worktree", "list", "--porcelain"]).await;
    if !r.ok() {
        return vec![];
    }
    parse_worktree_list(&r.stdout)
}

pub fn parse_worktree_list(out: &str) -> Vec<WorktreeInfo> {
    let mut items: Vec<WorktreeInfo> = Vec::new();
    let (mut path, mut head, mut branch, mut locked) = (None::<String>, String::new(), None::<String>, false);
    let flush = |items: &mut Vec<WorktreeInfo>, path: &mut Option<String>, head: &mut String, branch: &mut Option<String>, locked: &mut bool| {
        if let Some(p) = path.take() {
            items.push(WorktreeInfo {
                path: p.replace('/', "\\"),
                branch: branch.take().unwrap_or_else(|| "(detached)".into()),
                head: std::mem::take(head),
                is_main: items.is_empty(),
                locked: std::mem::take(locked),
            });
        }
        *branch = None;
        head.clear();
        *locked = false;
    };
    for line in lines(out) {
        if line.trim().is_empty() {
            flush(&mut items, &mut path, &mut head, &mut branch, &mut locked);
            continue;
        }
        if let Some(v) = line.strip_prefix("worktree ") {
            path = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("HEAD ") {
            head = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("branch ") {
            branch = Some(v.trim_start_matches("refs/heads/").trim().to_string());
        } else if line == "locked" || line.starts_with("locked ") {
            locked = true;
        }
    }
    flush(&mut items, &mut path, &mut head, &mut branch, &mut locked);
    items
}

fn canonical(p: &str) -> String {
    mas_core::paths::dunce_canon(Path::new(p))
        .unwrap_or_else(|_| mas_core::paths::normalize(Path::new(p)))
        .to_string_lossy()
        .to_lowercase()
        .replace('/', "\\")
}

/// Remove a registered secondary worktree. Without `force`, git refuses when
/// there are uncommitted or untracked files; ignored files (e.g. `.env`) it would
/// delete silently, so those are refused here and need `force` too.
pub async fn remove(repo: &str, wt_path: &str, delete_branch: bool, force: bool) -> Result<()> {
    let root = repo_root(repo).await.ok_or_else(|| AppError::new("NOT_A_REPO", "Không tìm thấy repository gốc để xóa Worktree."))?;
    let target = canonical(wt_path);
    let all = list(&root.to_string_lossy()).await;
    let Some(found) = all.iter().find(|w| canonical(&w.path) == target) else {
        fail!("NOT_FOUND", "Đường dẫn không phải Worktree đã đăng ký của repository này: {wt_path}");
    };
    if found.is_main || target == canonical(&root.to_string_lossy()) {
        fail!("INVALID_INPUT", "Không thể xóa thư mục repository chính.");
    }
    let branch = (delete_branch && !found.branch.starts_with('(')).then(|| found.branch.clone());
    if !force {
        let st = ck(Path::new(&found.path), &["status", "--porcelain", "--ignored"]).await?;
        let ignored: Vec<&str> = lines(&st).filter_map(|l| l.strip_prefix("!! ")).collect();
        if !ignored.is_empty() {
            let sample = ignored.iter().take(5).copied().collect::<Vec<_>>().join(", ");
            fail!("IGNORED_FILES", "Worktree còn {} file/thư mục bị ignore ({sample}). Xóa Worktree sẽ xóa luôn chúng.", ignored.len());
        }
    }
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push(&found.path);
    checked(&root, &args, Opts::timeout(20)).await?;
    let _ = git(&root, &["worktree", "prune"]).await;
    if let Some(b) = branch {
        let r = git(&root, &["branch", if force { "-D" } else { "-d" }, &b]).await;
        if !r.ok() {
            fail!("GIT", "Đã xóa Worktree nhưng giữ lại nhánh {b}: {}", r.error_text(""));
        }
    }
    Ok(())
}

pub async fn merge_branch(repo: &str, branch: &str) -> Result<String> {
    let root = repo_root(repo).await.ok_or_else(|| AppError::new("NOT_A_REPO", "Không tìm thấy repository gốc"))?;
    if !ck(&root, &["status", "--porcelain", "--untracked-files=no"]).await?.trim().is_empty() {
        fail!("DIRTY", "Repo gốc đang có thay đổi chưa commit — hãy commit hoặc stash trước khi merge worktree.");
    }
    let r = run(&root, &["merge", "--no-edit", branch], Opts::timeout(30)).await;
    if !r.ok() {
        let _ = git(&root, &["merge", "--abort"]).await;
        fail!("GIT_CONFLICT", "Merge xung đột hoặc lỗi:\n{}", r.error_text(""));
    }
    Ok(if r.stdout.trim().is_empty() { format!("Đã merge nhánh {branch} vào nhánh hiện tại") } else { r.stdout.trim().to_string() })
}

/// Number of conflict markers (`<<<<<<<`, `|||||||`, `=======`, `>>>>>>>`).
pub fn count_markers(content: &str) -> u32 {
    let mut n = 0;
    let mut inside = false;
    for line in content.replace("\r\n", "\n").split('\n') {
        if line.starts_with("<<<<<<<") {
            n += 1;
            inside = true;
        } else if inside && (line.starts_with("|||||||") || line.starts_with("=======")) {
            n += 1;
        } else if line.starts_with(">>>>>>>") {
            n += 1;
            inside = false;
        }
    }
    n
}

pub async fn collect_conflicts(root: &Path) -> Vec<MergeConflictFile> {
    let (diff, ls) = futures::join!(
        git(root, &["-c", "core.quotePath=false", "diff", "--name-only", "--diff-filter=U"]),
        git(root, &["-c", "core.quotePath=false", "ls-files", "-u", "-z"])
    );
    if !diff.ok() || diff.stdout.trim().is_empty() {
        return vec![];
    }
    let mut stages: HashMap<String, HashSet<String>> = HashMap::new();
    if ls.ok() {
        for rec in ls.stdout.split('\0').filter(|r| !r.is_empty()) {
            if let Some((meta, rel)) = rec.split_once('\t') {
                let stage = meta.split_whitespace().nth(2).unwrap_or("").to_string();
                stages.entry(rel.to_string()).or_default().insert(stage);
            }
        }
    }
    let mut out = Vec::new();
    for rel in lines(&diff.stdout).map(str::trim).filter(|l| !l.is_empty()) {
        let (s1, s2, s3) = (format!(":1:{rel}"), format!(":2:{rel}"), format!(":3:{rel}"));
        let (base, ours, theirs) = futures::join!(git(root, &["show", &s1]), git(root, &["show", &s2]), git(root, &["show", &s3]));
        let mut binary = base.raw.contains(&0) || ours.raw.contains(&0) || theirs.raw.contains(&0);
        let mut merged = String::new();
        if let Ok(abs) = safe_path(root, rel) {
            if let Ok(b) = std::fs::read(&abs) {
                if b.contains(&0) {
                    binary = true;
                } else {
                    merged = String::from_utf8_lossy(&b).into_owned();
                }
            }
        }
        let st = stages.get(rel);
        let has = |n: &str, fallback: bool| st.map(|s| s.contains(n)).unwrap_or(fallback);
        let (h1, h2, h3) = (has("1", base.ok()), has("2", ours.ok()), has("3", theirs.ok()));
        let kind = if binary {
            "binary"
        } else if h1 && (!h2 || !h3) {
            "delete-modify"
        } else if !h1 && h2 && h3 {
            "both-added"
        } else {
            "content"
        };
        let bin_text = "(File nhị phân)".to_string();
        out.push(MergeConflictFile {
            file_path: rel.to_string(),
            ours_content: if binary { bin_text.clone() } else if ours.ok() { ours.stdout } else { String::new() },
            theirs_content: if binary { bin_text } else if theirs.ok() { theirs.stdout } else { String::new() },
            merged_content: if binary { "(File nhị phân — không thể hiển thị dạng text)".into() } else { merged.clone() },
            base_content: Some(if binary || !base.ok() { String::new() } else { base.stdout }),
            conflict_kind: Some(kind),
            conflict_count: Some(if binary { 0 } else { count_markers(&merged) / 3 }),
        });
    }
    out
}

pub async fn git_dir(root: &Path) -> PathBuf {
    let r = git(root, &["rev-parse", "--git-dir"]).await;
    let raw = r.stdout.trim();
    if !r.ok() || raw.is_empty() {
        return root.join(".git");
    }
    let p = PathBuf::from(raw);
    if p.is_absolute() {
        p
    } else {
        root.join(p)
    }
}

pub async fn active_op(root: &Path) -> &'static str {
    let gd = git_dir(root).await;
    if gd.join("MERGE_HEAD").exists() {
        "merge"
    } else if gd.join("rebase-merge").exists() || gd.join("rebase-apply").exists() {
        "rebase"
    } else if gd.join("CHERRY_PICK_HEAD").exists() {
        "cherry-pick"
    } else if gd.join("REVERT_HEAD").exists() {
        "revert"
    } else {
        "none"
    }
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictStatus {
    pub in_progress: bool,
    pub conflicts: Vec<MergeConflictFile>,
}

pub async fn conflict_status(repo: &str) -> ConflictStatus {
    let Some(root) = repo_root(repo).await else { return ConflictStatus { in_progress: false, conflicts: vec![] } };
    let op = active_op(&root).await;
    let conflicts = collect_conflicts(&root).await;
    ConflictStatus { in_progress: op != "none" || !conflicts.is_empty(), conflicts }
}

#[derive(Debug, serde::Serialize)]
pub struct Remaining {
    pub remaining: Vec<MergeConflictFile>,
}

pub async fn resolve_file(repo: &str, file: &str, strategy: &str, custom: Option<String>, allow_markers: bool) -> Result<Remaining> {
    let root = repo_root(repo).await.ok_or_else(|| AppError::new("NOT_A_REPO", "Không tìm thấy repository gốc"))?;
    safe_path(&root, file)?;
    match strategy {
        "delete" => {
            ck(&root, &["rm", "-f", "--", file]).await?;
            return Ok(Remaining { remaining: collect_conflicts(&root).await });
        }
        "ours" | "theirs" => {
            let stage = if strategy == "ours" { 2 } else { 3 };
            if !git(&root, &["show", &format!(":{stage}:{file}")]).await.ok() {
                ck(&root, &["rm", "-f", "--", file]).await?;
                return Ok(Remaining { remaining: collect_conflicts(&root).await });
            }
            ck(&root, &["checkout", &format!("--{strategy}"), "--", file]).await?;
        }
        "custom" => {
            let text = custom.unwrap_or_default();
            if !allow_markers && count_markers(&text) > 0 {
                fail!("CONFLICT_MARKERS", "File \"{file}\" vẫn còn conflict markers (<<<<<<< / ======= / >>>>>>>). Hãy xử lý hết trước khi lưu.");
            }
            let abs = safe_path(&root, file)?;
            if let Some(p) = abs.parent() {
                std::fs::create_dir_all(p)?;
            }
            std::fs::write(&abs, text)?;
        }
        other => fail!("INVALID_INPUT", "Chiến lược không hợp lệ: {other}"),
    }
    ck(&root, &["add", "--", file]).await?;
    Ok(Remaining { remaining: collect_conflicts(&root).await })
}

pub async fn unresolve_file(repo: &str, file: &str, backup: Option<String>) -> Result<Remaining> {
    let root = repo_root(repo).await.ok_or_else(|| AppError::new("NOT_A_REPO", "Không tìm thấy repository gốc"))?;
    let abs = safe_path(&root, file)?;
    ck(&root, &["checkout", "-m", "--", file]).await?;
    if let Some(b) = backup {
        if let Some(p) = abs.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(&abs, b)?;
    }
    Ok(Remaining { remaining: collect_conflicts(&root).await })
}

#[derive(Debug, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PrepareMergeOpts {
    pub auto_commit_worktree: Option<bool>,
    pub auto_commit_main: Option<bool>,
    pub commit_message: Option<String>,
}

pub async fn prepare_and_merge(repo: &str, wt_path: &str, wt_branch: &str, o: PrepareMergeOpts) -> Result<MergeWorktreeResult> {
    let root = repo_root(repo).await.ok_or_else(|| AppError::new("NOT_A_REPO", "Không tìm thấy repository gốc"))?;
    let target = ck(&root, &["rev-parse", "--abbrev-ref", "HEAD"]).await?.trim().to_string();
    // Committing "main" now would record the conflict markers of an unfinished merge.
    let op = active_op(&root).await;
    if op != "none" {
        let same = op == "merge" && ck(&root, &["rev-parse", "MERGE_HEAD"]).await?.trim() == ck(&root, &["rev-parse", wt_branch]).await?.trim();
        let conflicts = collect_conflicts(&root).await;
        if !same || conflicts.is_empty() {
            fail!("OP_IN_PROGRESS", "Repo đang có {op} dở dang. Hãy hoàn tất hoặc hủy ở màn Git trước khi gộp.");
        }
        return Ok(MergeWorktreeResult {
            status: "conflict",
            message: format!("Còn {} file xung đột khi merge {wt_branch} → {target}", conflicts.len()),
            repo_root: root.to_string_lossy().into(),
            source_branch: wt_branch.into(),
            target_branch: target,
            conflicts,
            dirty_files: None,
        });
    }
    let wt = Path::new(wt_path);
    if o.auto_commit_worktree != Some(false) && !wt_path.is_empty() && wt.exists()
        && !ck(wt, &["status", "--porcelain"]).await?.trim().is_empty() {
            ck(wt, &["add", "-A"]).await?;
            let msg = o
                .commit_message
                .clone()
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| format!("chore(worktree): auto-save {wt_branch} before merge"));
            ck(wt, &["commit", "-m", msg.trim()]).await?;
        }
    let result = |status, message: String, conflicts, dirty_files| MergeWorktreeResult {
        status,
        message,
        repo_root: root.to_string_lossy().into(),
        source_branch: wt_branch.into(),
        target_branch: target.clone(),
        conflicts,
        dirty_files,
    };
    let main_status = ck(&root, &["status", "--porcelain"]).await?;
    if !main_status.trim().is_empty() {
        if o.auto_commit_main != Some(true) {
            let dirty: Vec<String> =
                lines(&main_status).filter(|l| l.trim().len() > 3).map(|l| l[3..].trim().to_string()).collect();
            return Ok(result(
                "main-dirty",
                "Nhánh chính đang có thay đổi chưa commit — hãy commit tạm trước khi merge.".into(),
                vec![],
                Some(dirty),
            ));
        }
        ck(&root, &["add", "-A"]).await?;
        ck(&root, &["commit", "-m", "wip: auto-save main branch before worktree merge"]).await?;
    }
    let m = run(&root, &["merge", "--no-edit", wt_branch], Opts::timeout(30)).await;
    if m.ok() {
        let msg = if m.stdout.trim().is_empty() { format!("Đã merge nhánh {wt_branch} vào {target}.") } else { m.stdout.trim().into() };
        return Ok(result("merged", msg, vec![], None));
    }
    let conflicts = collect_conflicts(&root).await;
    if !conflicts.is_empty() {
        let msg = format!("Phát hiện {} file xung đột khi merge {wt_branch} → {target}", conflicts.len());
        return Ok(result("conflict", msg, conflicts, None));
    }
    let _ = git(&root, &["merge", "--abort"]).await;
    fail!("GIT", "Merge lỗi:\n{}", m.error_text(""))
}

pub async fn finalize(repo: &str, action: &str, message: Option<String>) -> Result<String> {
    let root = repo_root(repo).await.ok_or_else(|| AppError::new("NOT_A_REPO", "Không tìm thấy repository gốc"))?;
    let op = active_op(&root).await;
    if action == "abort" {
        let (args, msg): (&[&str], &str) = match op {
            "rebase" => (&["rebase", "--abort"], "Đã hủy Rebase và khôi phục trạng thái trước đó."),
            "cherry-pick" => (&["cherry-pick", "--abort"], "Đã hủy Cherry-pick và khôi phục trạng thái trước đó."),
            "revert" => (&["revert", "--abort"], "Đã hủy Revert và khôi phục trạng thái trước đó."),
            "merge" => (&["merge", "--abort"], "Đã hủy quá trình merge và khôi phục trạng thái trước đó."),
            _ => (&["reset", "--merge"], "Đã hủy trạng thái xung đột và khôi phục working tree."),
        };
        ck(&root, args).await?;
        return Ok(msg.into());
    }
    let remaining = collect_conflicts(&root).await;
    if !remaining.is_empty() {
        let names: Vec<_> = remaining.iter().map(|c| c.file_path.as_str()).collect();
        fail!("GIT_CONFLICT", "Vẫn còn {} file chưa giải quyết xung đột ({}).", remaining.len(), names.join(", "));
    }
    match op {
        "rebase" | "cherry-pick" | "revert" => {
            let out = checked(&root, &["-c", "core.editor=true", op, "--continue"], Opts::timeout(60).env("GIT_EDITOR", "true")).await?;
            Ok(if out.trim().is_empty() { format!("Đã hoàn tất {op} thành công.") } else { out.trim().into() })
        }
        "none" => Ok("Đã giải quyết xong xung đột (các file đã được stage, sẵn sàng Commit).".into()),
        _ => {
            let msg = message.filter(|m| !m.trim().is_empty());
            let out = match &msg {
                Some(m) => checked(&root, &["commit", "-m", m.trim()], Opts::timeout(20)).await?,
                None => checked(&root, &["commit", "--no-edit"], Opts::timeout(20)).await?,
            };
            Ok(if out.trim().is_empty() { "Đã hoàn tất merge và commit thành công.".into() } else { out.trim().into() })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::testutil::{s, temp_repo, write};

    #[test]
    fn slug_and_markers() {
        assert_eq!(sanitize_slug("Fix: Login Bug!!"), "fix-login-bug");
        assert!(sanitize_slug("###").starts_with("task-"));
        assert_eq!(count_markers("a\n<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> b\n"), 3);
        assert_eq!(count_markers("======= not a marker outside\n"), 0);
    }

    #[test]
    fn parses_worktree_porcelain() {
        let out = "worktree C:/r\nHEAD abc\nbranch refs/heads/main\n\nworktree C:/r/.mas-worktrees/x\nHEAD def\nbranch refs/heads/ai/x\nlocked\n\n";
        let v = parse_worktree_list(out);
        assert_eq!(v.len(), 2);
        assert!(v[0].is_main && !v[1].is_main);
        assert_eq!(v[1].branch, "ai/x");
        assert!(v[1].locked);
    }

    #[tokio::test]
    async fn unfinished_merge_is_never_auto_committed() {
        let (_d, root) = temp_repo().await;
        let dir = s(&root);
        write(&root, "a.txt", "base\n");
        ck(&root, &["add", "-A"]).await.unwrap();
        ck(&root, &["commit", "-qm", "base"]).await.unwrap();
        let one = create_isolated(&dir, Some("one")).await.unwrap();
        let two = create_isolated(&dir, Some("two")).await.unwrap();
        write(Path::new(&one.worktree_path), "a.txt", "one\n");
        write(&root, "a.txt", "main\n");
        ck(&root, &["commit", "-qam", "main"]).await.unwrap();
        let force = || PrepareMergeOpts { auto_commit_main: Some(true), ..Default::default() };
        assert_eq!(prepare_and_merge(&dir, &one.worktree_path, &one.branch, force()).await.unwrap().status, "conflict");
        let head = ck(&root, &["rev-parse", "HEAD"]).await.unwrap();
        // Same branch: back to the conflict dialog. Another branch: refused.
        assert_eq!(prepare_and_merge(&dir, &one.worktree_path, &one.branch, force()).await.unwrap().status, "conflict");
        assert_eq!(prepare_and_merge(&dir, &two.worktree_path, &two.branch, force()).await.unwrap_err().code, "OP_IN_PROGRESS");
        assert_eq!(ck(&root, &["rev-parse", "HEAD"]).await.unwrap(), head);
    }

    #[tokio::test]
    async fn isolated_worktree_merge_and_cleanup() {
        let (_d, root) = temp_repo().await;
        let dir = s(&root);
        let wt = create_isolated(&dir, Some("Task One")).await.unwrap();
        assert_eq!(wt.branch, "ai/task-one");
        let st = git(&root, &["status", "--porcelain"]).await.stdout;
        assert!(st.trim().is_empty(), "worktree dir must be excluded: {st}");
        write(Path::new(&wt.worktree_path), "feature.txt", "f\n");
        let r = prepare_and_merge(&dir, &wt.worktree_path, &wt.branch, PrepareMergeOpts::default()).await.unwrap();
        assert_eq!(r.status, "merged");
        assert!(root.join("feature.txt").exists());
        write(Path::new(&wt.worktree_path), ".gitignore", ".env\n");
        ck(Path::new(&wt.worktree_path), &["add", ".gitignore"]).await.unwrap();
        ck(Path::new(&wt.worktree_path), &["commit", "-qm", "ignore"]).await.unwrap();
        write(Path::new(&wt.worktree_path), ".env", "SECRET=1\n");
        assert_eq!(remove(&dir, &wt.worktree_path, true, false).await.unwrap_err().code, "IGNORED_FILES");
        assert!(Path::new(&wt.worktree_path).join(".env").exists(), "ignored file kept");
        remove(&dir, &wt.worktree_path, true, true).await.unwrap();
        assert_eq!(list(&dir).await.len(), 1);
        assert!(remove(&dir, &dir, false, false).await.is_err(), "main repo cannot be removed");
    }

    #[tokio::test]
    async fn conflict_resolution_flow() {
        let (_d, root) = temp_repo().await;
        let dir = s(&root);
        ck(&root, &["checkout", "-q", "-b", "other"]).await.unwrap();
        write(&root, "README.md", "theirs\n");
        ck(&root, &["commit", "-qam", "theirs"]).await.unwrap();
        ck(&root, &["checkout", "-q", "main"]).await.unwrap();
        write(&root, "README.md", "ours\n");
        ck(&root, &["commit", "-qam", "ours"]).await.unwrap();
        let _ = git(&root, &["merge", "other"]).await;
        let st = conflict_status(&dir).await;
        assert!(st.in_progress);
        assert_eq!(st.conflicts.len(), 1);
        assert_eq!(st.conflicts[0].conflict_kind, Some("content"));
        assert_eq!(st.conflicts[0].conflict_count, Some(1));
        assert!(resolve_file(&dir, "README.md", "custom", Some("<<<<<<< x\n".into()), false).await.is_err());
        let r = resolve_file(&dir, "README.md", "custom", Some("merged\n".into()), false).await.unwrap();
        assert!(r.remaining.is_empty());
        finalize(&dir, "complete", Some("merge other".into())).await.unwrap();
        assert_eq!(std::fs::read_to_string(root.join("README.md")).unwrap(), "merged\n");
        assert_eq!(active_op(&root).await, "none");
    }
}
