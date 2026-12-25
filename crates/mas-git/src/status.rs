//! Working copy: summary, changes, diffs, staging, commit, revert.

use std::collections::HashMap;
use std::path::Path;

use mas_core::{fail, Result};
use once_cell::sync::Lazy;
use regex::Regex;

use crate::checkpoint::{changed_between, tree_file};
use crate::runner::{checked, ck, git, lines, repo_root, require_root, safe_path, Opts};
use crate::types::*;

const WORKTREE_DIR: &str = ".mas-worktrees";

static NUMSTAT: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(\d+|-)\t(\d+|-)\t(.+)$").unwrap());
static ST1: Lazy<Regex> = Lazy::new(|| Regex::new(r"^1 (\S)(\S) (?:\S+ ){6}(.+)$").unwrap());
static ST2: Lazy<Regex> = Lazy::new(|| Regex::new(r"^2 (\S)(\S) (?:\S+ ){7}(.+)$").unwrap());
static STU: Lazy<Regex> = Lazy::new(|| Regex::new(r"^u \S\S (?:\S+ ){8}(.+)$").unwrap());
static INS: Lazy<Regex> = Lazy::new(|| Regex::new(r"(\d+)\s+insertion").unwrap());
static DEL: Lazy<Regex> = Lazy::new(|| Regex::new(r"(\d+)\s+deletion").unwrap());
static CRED: Lazy<Regex> = Lazy::new(|| Regex::new(r"(://)[^/@\s]+@").unwrap());

/// Text of a file on disk for diffing; large or binary files get a placeholder.
pub fn read_text_safe(full: &Path) -> (String, bool) {
    let Ok(meta) = std::fs::metadata(full) else { return (String::new(), false) };
    if !meta.is_file() {
        return (String::new(), false);
    }
    if meta.len() > 1024 * 1024 {
        return (format!("(File quá lớn: {} KB)", meta.len() / 1024), true);
    }
    match std::fs::read(full) {
        Ok(b) if mas_core::text::looks_binary(&b) || b.contains(&0) => ("(File nhị phân)".into(), true),
        Ok(b) => (String::from_utf8_lossy(&b).into_owned(), false),
        Err(_) => (String::new(), false),
    }
}

pub async fn summary(dir: &str, details: bool) -> RepoSummary {
    let Some(root) = repo_root(dir).await else {
        return RepoSummary { is_repo: false, root: dir.to_string(), ..Default::default() };
    };
    let br = git(&root, &["rev-parse", "--abbrev-ref", "HEAD"]).await;
    let branch = if br.ok() { br.stdout.trim().to_string() } else { "HEAD".into() };
    let up = git(&root, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]).await;
    let upstream = up.ok().then(|| up.stdout.trim().to_string());
    let (mut ahead, mut behind) = (0, 0);
    if upstream.is_some() {
        let ab = git(&root, &["rev-list", "--left-right", "--count", "HEAD...@{u}"]).await;
        if ab.ok() {
            let mut it = ab.stdout.split_whitespace();
            ahead = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
            behind = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
        }
    }
    let (stat, untracked, status) = futures::join!(
        git(&root, &["diff", "--shortstat", "HEAD"]),
        git(&root, &["ls-files", "--others", "--exclude-standard"]),
        git(&root, &["status", "--porcelain"])
    );
    let cap = |re: &Regex| re.captures(&stat.stdout).and_then(|c| c[1].parse().ok()).unwrap_or(0);
    let mut s = RepoSummary {
        is_repo: true,
        root: root.to_string_lossy().to_string(),
        branch: branch.clone(),
        upstream,
        ahead,
        behind,
        added_lines: cap(&INS),
        deleted_lines: cap(&DEL),
        untracked_count: lines(&untracked.stdout).filter(|l| !l.trim().is_empty() && !l.starts_with(WORKTREE_DIR)).count() as u32,
        dirty_count: lines(&status.stdout).filter(|l| !l.trim().is_empty()).count() as u32,
        ..Default::default()
    };
    if details {
        let head_ref = format!("refs/heads/{branch}");
        let (head, remote_name) = futures::join!(
            git(&root, &["log", "-1", "--format=%h%x00%s%x00%an%x00%aI", "HEAD", "--"]),
            git(&root, &["for-each-ref", "--format=%(upstream:remotename)", "--", &head_ref])
        );
        if behind > 0 {
            let inc = git(&root, &["diff", "--find-renames", "--name-status", "-z", "HEAD...@{u}", "--"]).await;
            if inc.ok() {
                s.incoming_changes = Some(count_incoming(&inc.stdout));
            }
        }
        if head.ok() {
            let f: Vec<&str> = head.stdout.trim().split('\0').collect();
            s.head_commit = Some(HeadCommit {
                short_hash: f.first().unwrap_or(&"").to_string(),
                subject: f.get(1).unwrap_or(&"").to_string(),
                author: f.get(2).unwrap_or(&"").to_string(),
                date: f.get(3).unwrap_or(&"").to_string(),
            });
        }
        let rn = remote_name.stdout.trim();
        let rn = if rn.is_empty() { "origin" } else { rn };
        let remote = git(&root, &["remote", "get-url", "--", rn]).await;
        if remote.ok() {
            let url = CRED.replace(remote.stdout.trim(), "$1").to_string();
            s.remote_url = Some(url.split(['?', '#']).next().unwrap_or("").to_string());
        }
    }
    s
}

/// Count `--name-status -z` records; renames/copies carry two paths.
pub fn count_incoming(z: &str) -> IncomingChanges {
    let mut c = IncomingChanges::default();
    let parts: Vec<&str> = z.split('\0').collect();
    let mut i = 0;
    while i < parts.len() && !parts[i].is_empty() {
        let st = parts[i].chars().next().unwrap_or('M');
        c.files += 1;
        match st {
            'A' | 'C' => c.added += 1,
            'D' => c.deleted += 1,
            'R' => c.renamed += 1,
            _ => c.modified += 1,
        }
        i += if st == 'R' || st == 'C' { 3 } else { 2 };
    }
    c
}

pub(crate) fn parse_numstat(out: &str) -> HashMap<String, (u32, u32)> {
    lines(out)
        .filter_map(|l| {
            let m = NUMSTAT.captures(l)?;
            Some((m[3].to_string(), (m[1].parse().unwrap_or(0), m[2].parse().unwrap_or(0))))
        })
        .collect()
}

pub async fn working_changes(dir: &str) -> Vec<FileChange> {
    let Some(root) = repo_root(dir).await else { return vec![] };
    let (st, ns1, ns2) = futures::join!(
        git(
            &root,
            &["-c", "core.quotePath=false", "-c", "status.relativePaths=false", "status", "--porcelain=v2", "--untracked-files=all"]
        ),
        git(&root, &["-c", "core.quotePath=false", "diff", "--numstat"]),
        git(&root, &["-c", "core.quotePath=false", "diff", "--cached", "--numstat"])
    );
    if !st.ok() {
        return vec![];
    }
    parse_porcelain_v2(&st.stdout, &parse_numstat(&ns1.stdout), &parse_numstat(&ns2.stdout))
}

pub fn parse_porcelain_v2(
    out: &str,
    unstaged: &HashMap<String, (u32, u32)>,
    staged: &HashMap<String, (u32, u32)>,
) -> Vec<FileChange> {
    let mut v = Vec::new();
    let fc = |path: &str, code: &str, is_staged: bool, stats: Option<&(u32, u32)>| FileChange {
        path: path.to_string(),
        old_path: None,
        code: code.to_string(),
        staged: is_staged,
        additions: stats.map(|s| s.0),
        deletions: stats.map(|s| s.1),
    };
    for line in lines(out) {
        if line.is_empty() {
            continue;
        }
        if let Some(m) = ST1.captures(line).filter(|_| line.starts_with("1 ")) {
            let (x, y, p) = (&m[1], &m[2], &m[3]);
            if x != "." {
                v.push(fc(p, x, true, staged.get(p)));
            }
            if y != "." {
                v.push(fc(p, y, false, unstaged.get(p)));
            }
        } else if let Some(m) = ST2.captures(line).filter(|_| line.starts_with("2 ")) {
            let (x, y) = (&m[1], &m[2]);
            let mut it = m[3].split('\t');
            let p = it.next().unwrap_or("");
            let old = it.next().map(String::from);
            if x != "." {
                v.push(FileChange { old_path: old, ..fc(p, x, true, None) });
            }
            if y != "." {
                v.push(fc(p, y, false, None));
            }
        } else if let Some(m) = STU.captures(line).filter(|_| line.starts_with("u ")) {
            v.push(fc(&m[1], "U", false, None));
        } else if let Some(p) = line.strip_prefix("? ") {
            if !p.starts_with(WORKTREE_DIR) {
                v.push(fc(p, "?", false, None));
            }
        }
    }
    v
}

pub async fn file_diff(dir: &str, file: &str, staged: bool, code: &str) -> Result<DiffResult> {
    let Some(root) = repo_root(dir).await else { return Ok(DiffResult::empty(file)) };
    let norm = file.replace('\\', "/");
    let full = safe_path(&root, &norm)?;
    if code == "?" {
        let (modified, is_binary) = read_text_safe(&full);
        return Ok(DiffResult { path: norm, modified, is_binary, ..Default::default() });
    }
    let head_spec = format!("HEAD:{norm}");
    let idx_spec = format!(":{norm}");
    let (original, modified, is_binary) = if staged {
        let (h, i) = futures::join!(git(&root, &["show", &head_spec]), git(&root, &["show", &idx_spec]));
        (if h.ok() { h.stdout } else { String::new() }, if i.ok() { i.stdout } else { String::new() }, false)
    } else {
        let base = git(&root, &["show", &idx_spec]).await;
        let original = if base.ok() {
            base.stdout
        } else {
            let h = git(&root, &["show", &head_spec]).await;
            if h.ok() {
                h.stdout
            } else {
                String::new()
            }
        };
        let (m, b) = read_text_safe(&full);
        (original, m, b)
    };
    let mut args = vec!["-c", "core.quotePath=false", "diff"];
    if staged {
        args.push("--cached");
    }
    args.extend(["-M", "--", &norm]);
    let uni = git(&root, &args).await;
    Ok(DiffResult { path: norm, original, modified, unified_diff: uni.stdout, is_binary })
}

pub async fn turn_changed_files(dir: &str, pre: &str, post: Option<&str>) -> Vec<FileChange> {
    changed_between(dir, pre, post)
        .await
        .into_iter()
        .map(|c| FileChange { path: c.path, old_path: None, code: c.code, staged: false, additions: Some(c.additions), deletions: Some(c.deletions) })
        .collect()
}

pub async fn turn_file_diff(dir: &str, pre: &str, post: Option<&str>, file: &str) -> Result<DiffResult> {
    let Some(root) = repo_root(dir).await else { return Ok(DiffResult::empty(file)) };
    let norm = file.replace('\\', "/");
    let original = tree_file(&root, pre, &norm).await;
    let (modified, is_binary) = match post {
        Some(p) if !p.is_empty() => (tree_file(&root, p, &norm).await, false),
        _ => read_text_safe(&safe_path(&root, &norm)?),
    };
    Ok(DiffResult { path: norm, original, modified, unified_diff: String::new(), is_binary })
}

pub async fn stage(dir: &str, paths: &[String], stage: bool, all: bool) -> Result<()> {
    let root = require_root(dir).await?;
    if all {
        ck(&root, if stage { &["add", "-A"] } else { &["reset", "-q"] }).await?;
        return Ok(());
    }
    for chunk in paths.chunks(40) {
        let mut args: Vec<&str> = if stage { vec!["add", "-A", "--"] } else { vec!["reset", "-q", "--"] };
        args.extend(chunk.iter().map(String::as_str));
        ck(&root, &args).await?;
    }
    Ok(())
}

pub async fn commit(dir: &str, message: &str, amend: bool) -> Result<String> {
    let root = require_root(dir).await?;
    let msg = message.trim();
    if msg.is_empty() {
        fail!("INVALID_INPUT", "Commit message không được để trống");
    }
    if !amend && ck(&root, &["diff", "--cached", "--name-only"]).await?.trim().is_empty() {
        fail!("NOTHING_STAGED", "Chưa có file nào được stage");
    }
    let args: &[&str] = if amend { &["commit", "--amend", "-F", "-"] } else { &["commit", "-F", "-"] };
    let out = checked(&root, args, Opts::timeout(60).stdin(format!("{msg}\n"))).await?;
    let first = lines(&out).next().unwrap_or("").to_string();
    Ok(if first.is_empty() {
        if amend { "Đã amend commit thành công".into() } else { "Đã commit thành công".into() }
    } else {
        first
    })
}

pub async fn last_commit_message(dir: &str) -> String {
    let Some(root) = repo_root(dir).await else { return String::new() };
    let r = git(&root, &["log", "-1", "--pretty=%B"]).await;
    if r.ok() {
        r.stdout.trim().to_string()
    } else {
        String::new()
    }
}

pub async fn revert_file(dir: &str, change: &FileChange) -> Result<()> {
    let root = require_root(dir).await?;
    let full = safe_path(&root, &change.path)?;
    if change.code == "U" {
        fail!("GIT_CONFLICT", "{} đang xung đột merge", change.path);
    }
    let remove = |p: &Path| -> Result<()> {
        if p.is_dir() {
            std::fs::remove_dir_all(p)?;
        } else if p.exists() {
            std::fs::remove_file(p)?;
        }
        Ok(())
    };
    if !change.staged {
        if change.code == "?" {
            remove(&full)?;
        } else {
            ck(&root, &["restore", "--worktree", "--", &change.path]).await?;
        }
        return Ok(());
    }
    if change.code == "A" {
        ck(&root, &["rm", "--cached", "-q", "-f", "--", &change.path]).await?;
        remove(&full)?;
    } else {
        ck(&root, &["restore", "--source=HEAD", "--staged", "--worktree", "--", &change.path]).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::testutil::{s, temp_repo, write};

    #[test]
    fn parses_porcelain_v2() {
        let out = "1 .M N... 100644 100644 100644 abc def README.md\n\
                   1 A. N... 000000 100644 100644 000 abc src/new file.ts\n\
                   2 R. N... 100644 100644 100644 abc def R100 b.txt\ta.txt\n\
                   u UU N... 100644 100644 100644 100644 a b c conflict.txt\n\
                   ? notes.md\n\
                   ? .mas-worktrees/x/y\n";
        let mut un = HashMap::new();
        un.insert("README.md".to_string(), (2, 1));
        let v = parse_porcelain_v2(out, &un, &HashMap::new());
        assert_eq!(v.len(), 5);
        assert_eq!((v[0].path.as_str(), v[0].code.as_str(), v[0].staged, v[0].additions), ("README.md", "M", false, Some(2)));
        assert_eq!((v[1].path.as_str(), v[1].staged), ("src/new file.ts", true));
        assert_eq!((v[2].path.as_str(), v[2].old_path.as_deref()), ("b.txt", Some("a.txt")));
        assert_eq!(v[3].code, "U");
        assert_eq!(v[4].code, "?");
    }

    #[test]
    fn counts_incoming_with_renames() {
        let z = "M\0a.txt\0R100\0old\0new\0A\0b\0D\0c\0";
        assert_eq!(count_incoming(z), IncomingChanges { files: 4, added: 1, modified: 1, deleted: 1, renamed: 1 });
    }

    #[tokio::test]
    async fn stage_commit_amend_revert_cycle() {
        let (_d, root) = temp_repo().await;
        let dir = s(&root);
        write(&root, "README.md", "hello\nworld\n");
        write(&root, "new.txt", "n\n");
        let ch = working_changes(&dir).await;
        assert_eq!(ch.len(), 2);
        assert!(commit(&dir, "x", false).await.is_err(), "nothing staged");
        stage(&dir, &["README.md".into()], true, false).await.unwrap();
        let d = file_diff(&dir, "README.md", true, "M").await.unwrap();
        assert!(d.unified_diff.contains("+world"));
        assert_eq!(d.original, "hello\n");
        commit(&dir, "second", false).await.unwrap();
        assert_eq!(last_commit_message(&dir).await, "second");
        commit(&dir, "second amended", true).await.unwrap();
        assert_eq!(last_commit_message(&dir).await, "second amended");
        revert_file(&dir, &FileChange { path: "new.txt".into(), old_path: None, code: "?".into(), staged: false, additions: None, deletions: None }).await.unwrap();
        assert!(!root.join("new.txt").exists());
        let sum = summary(&dir, true).await;
        assert!(sum.is_repo);
        assert_eq!(sum.branch, "main");
        assert_eq!(sum.head_commit.unwrap().subject, "second amended");
        assert!(!summary("C:/definitely/not/a/repo", false).await.is_repo);
    }
}
