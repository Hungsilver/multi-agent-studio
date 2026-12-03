//! Turn checkpoints: snapshot the whole working tree (tracked, staged and
//! untracked-but-not-ignored files) as a git tree object using a temporary
//! index. Never touches the real index, the stash list or the commit log.

use std::path::Path;

use mas_core::{fail, AppError, Result};

use crate::runner::{checked, git, lines, repo_root, run, safe_path, Opts, TempIndex};

const WORKTREE_DIR: &str = ".ai-coding-worktrees";

pub fn is_tree_hash(h: &str) -> bool {
    h.len() == 40 && h.chars().all(|c| c.is_ascii_hexdigit())
}

/// Tree hash of the current working tree, or `None` outside a repository.
pub async fn capture(dir: &str) -> Option<String> {
    let root = repo_root(dir).await?;
    capture_root(&root).await.ok()
}

pub async fn capture_root(root: &Path) -> Result<String> {
    let idx = TempIndex::new("idx");
    let has_head = run(root, &["rev-parse", "--verify", "HEAD"], Opts::timeout(5)).await.ok();
    if has_head {
        checked(root, &["read-tree", "HEAD"], idx.env()).await?;
    }
    let mut add = idx.env();
    add.timeout = Some(std::time::Duration::from_secs(30));
    let pathspec = format!(":!{WORKTREE_DIR}");
    // A partial snapshot is worse than none: restoring it would silently drop local changes.
    checked(root, &["add", "-A", "--", ".", &pathspec], add).await?;
    let mut wt = idx.env();
    wt.timeout = Some(std::time::Duration::from_secs(15));
    Ok(checked(root, &["write-tree"], wt).await?.trim().to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChangedFile {
    pub path: String,
    pub code: String,
}

/// Files changed between `pre` and `post` (or the current working tree).
pub async fn changed_between(dir: &str, pre: &str, post: Option<&str>) -> Vec<ChangedFile> {
    let Some(root) = repo_root(dir).await else { return vec![] };
    if pre.is_empty() {
        return vec![];
    }
    let target = match post {
        Some(p) if !p.is_empty() => p.to_string(),
        _ => match capture_root(&root).await {
            Ok(t) => t,
            Err(_) => return vec![],
        },
    };
    if target == pre {
        return vec![];
    }
    let r = git(&root, &["-c", "core.quotePath=false", "diff-tree", "-r", "--name-status", pre, &target]).await;
    if !r.ok() {
        return vec![];
    }
    lines(&r.stdout)
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| {
            let parts: Vec<&str> = l.split('\t').collect();
            (parts.len() >= 2).then(|| ChangedFile {
                code: parts[0].chars().next().map(String::from).unwrap_or_default(),
                path: parts[parts.len() - 1].to_string(),
            })
        })
        .collect()
}

/// Restore the whole working tree to `pre` (undo one AI turn): files present
/// in `pre` are rewritten byte-for-byte, files created after it are removed.
pub async fn restore(dir: &str, pre: &str) -> Result<()> {
    let root = repo_root(dir).await.ok_or_else(|| AppError::new("NOT_A_REPO", "Thư mục không phải Git repository"))?;
    if !is_tree_hash(pre) {
        fail!("INVALID_INPUT", "Mã checkpoint tree không hợp lệ");
    }
    if let Ok(cur) = capture_root(&root).await {
        let added =
            git(&root, &["-c", "core.quotePath=false", "diff-tree", "-r", "--diff-filter=A", "--name-only", pre, &cur])
                .await;
        if added.ok() {
            for rel in lines(&added.stdout).map(str::trim).filter(|l| !l.is_empty()) {
                let full = safe_path(&root, rel)?;
                if full.is_file() {
                    std::fs::remove_file(&full)?;
                }
            }
        }
    }
    let idx = TempIndex::new("restore");
    checked(&root, &["read-tree", pre], idx.env()).await?;
    checked(&root, &["checkout-index", "-a", "-f"], idx.env()).await?;
    Ok(())
}

/// Restore one file to its state in `pre`. A read error is never treated as
/// "file absent" (that would delete the user's current file).
pub async fn restore_file(dir: &str, pre: &str, rel: &str) -> Result<()> {
    let root = repo_root(dir).await.ok_or_else(|| AppError::new("NOT_A_REPO", "Thư mục không phải Git repository"))?;
    if !is_tree_hash(pre) {
        fail!("INVALID_INPUT", "Mã checkpoint tree không hợp lệ");
    }
    let normalized = rel.replace('\\', "/");
    let full = safe_path(&root, &normalized)?;
    let kind = git(&root, &["cat-file", "-t", pre]).await;
    if !kind.ok() || kind.stdout.trim() != "tree" {
        fail!("GIT", "Không đọc được checkpoint {}: {}", &pre[..8], kind.error_text("không phải tree"));
    }
    let entry = git(&root, &["--literal-pathspecs", "ls-tree", "-z", pre, "--", &normalized]).await;
    if !entry.ok() {
        fail!("GIT", "Không tra cứu được file trong checkpoint: {}", entry.error_text(""));
    }
    let Some(line) = entry.stdout.split('\0').find(|s| !s.is_empty()) else {
        // Valid tree without this file: it was created after the checkpoint.
        if full.is_file() {
            std::fs::remove_file(&full)?;
        }
        return Ok(());
    };
    let mode = line.split(' ').next().unwrap_or("");
    if mode == "040000" || mode == "160000" {
        fail!("INVALID_INPUT", "Đường dẫn là thư mục hoặc submodule trong checkpoint, không khôi phục theo từng file: {normalized}");
    }
    let idx = TempIndex::new("restore-file");
    checked(&root, &["read-tree", pre], idx.env()).await?;
    if let Some(p) = full.parent() {
        std::fs::create_dir_all(p)?;
    }
    checked(&root, &["checkout-index", "-f", "--", &normalized], idx.env()).await?;
    Ok(())
}

/// Content of `rel` inside a tree, or "" when absent.
pub async fn tree_file(root: &Path, tree: &str, rel: &str) -> String {
    let spec = format!("{tree}:{}", rel.replace('\\', "/"));
    if !git(root, &["cat-file", "-e", &spec]).await.ok() {
        return String::new();
    }
    let r = git(root, &["show", &spec]).await;
    if r.ok() {
        r.stdout
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::testutil::{s, temp_repo, write};

    #[tokio::test]
    async fn snapshot_restore_without_touching_stash_or_index() {
        let (_d, root) = temp_repo().await;
        let dir = s(&root);
        write(&root, "a.txt", "one\n");
        write(&root, "bin.dat", "\0\x01\x02");
        let pre = capture(&dir).await.unwrap();
        assert!(is_tree_hash(&pre));

        write(&root, "a.txt", "two\n");
        write(&root, "new.txt", "created later\n");
        std::fs::remove_file(root.join("bin.dat")).unwrap();
        let changed = changed_between(&dir, &pre, None).await;
        let mut paths: Vec<_> = changed.iter().map(|c| (c.code.as_str(), c.path.as_str())).collect();
        paths.sort();
        assert_eq!(paths, vec![("A", "new.txt"), ("D", "bin.dat"), ("M", "a.txt")]);

        restore_file(&dir, &pre, "a.txt").await.unwrap();
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "one\n");

        restore(&dir, &pre).await.unwrap();
        assert!(!root.join("new.txt").exists());
        assert_eq!(std::fs::read(root.join("bin.dat")).unwrap(), b"\0\x01\x02");

        let stash = git(&root, &["stash", "list"]).await.stdout;
        assert!(stash.trim().is_empty());
        let staged = git(&root, &["diff", "--cached", "--name-only"]).await.stdout;
        assert!(staged.trim().is_empty(), "real index must be untouched");
    }

    #[tokio::test]
    async fn restore_file_rejects_bad_input() {
        let (_d, root) = temp_repo().await;
        let dir = s(&root);
        assert_eq!(restore_file(&dir, "xyz", "a").await.unwrap_err().code, "INVALID_INPUT");
        let fake = "0".repeat(40);
        write(&root, "keep.txt", "mine");
        assert!(restore_file(&dir, &fake, "keep.txt").await.is_err());
        assert!(root.join("keep.txt").exists(), "unreadable checkpoint must not delete the file");
        let pre = capture(&dir).await.unwrap();
        assert!(restore_file(&dir, &pre, "../outside.txt").await.is_err());
    }

    /// A file git cannot read must fail the snapshot, not yield a tree missing that change.
    #[cfg(windows)]
    #[tokio::test]
    async fn capture_fails_when_add_fails() {
        use std::os::windows::fs::OpenOptionsExt;
        let (_d, root) = temp_repo().await;
        write(&root, "a.txt", "local change\n");
        let _lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(root.join("a.txt")).unwrap();
        assert!(capture_root(&root).await.is_err());
        assert!(capture(&s(&root)).await.is_none());
    }
}
