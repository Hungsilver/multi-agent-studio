//! Turn checkpoints: snapshot the whole working tree (tracked, staged and
//! untracked-but-not-ignored files) as a git tree object using a temporary
//! index. Never touches the real index, the stash list or the commit log.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

use mas_core::{fail, AppError, Result};

use crate::runner::{checked, git, lines, repo_root, run, safe_path, Opts, TempIndex};

const WORKTREE_DIR: &str = ".mas-worktrees";

pub fn is_tree_hash(h: &str) -> bool {
    h.len() == 40 && h.chars().all(|c| c.is_ascii_hexdigit())
}

/// Checkpoint to restore later: tree hash of the current working tree, or `None` outside a repository.
pub async fn capture(dir: &str) -> Option<String> {
    let root = repo_root(dir).await?;
    let (tree, idx) = snapshot(&root).await.ok()?;
    if let Err(e) = LineEndings::save(&root, &tree, &idx).await {
        tracing::warn!("checkpoint line endings not saved: {}", e.message);
    }
    Some(tree)
}

/// Tree hash of the current working tree, only to compare with a checkpoint.
pub async fn current_tree(dir: &str) -> Option<String> {
    capture_root(&repo_root(dir).await?).await.ok()
}

pub async fn capture_root(root: &Path) -> Result<String> {
    Ok(snapshot(root).await?.0)
}

async fn snapshot(root: &Path) -> Result<(String, TempIndex)> {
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
    let tree = checked(root, &["write-tree"], wt).await?.trim().to_string();
    Ok((tree, idx))
}

/// Line endings of a file on disk: "lf", "crlf" or "mixed"; `None` when it has none or is binary.
fn ending_of(path: &Path) -> Option<&'static str> {
    if !std::fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let mut file = std::fs::File::open(path).ok()?;
    let (mut lf, mut crlf, mut last) = (false, false, 0u8);
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            match b {
                0 => return None,
                b'\n' if last == b'\r' => crlf = true,
                b'\n' => lf = true,
                _ => {}
            }
            last = b;
        }
    }
    match (lf, crlf) {
        (true, true) => Some("mixed"),
        (true, false) => Some("lf"),
        (false, true) => Some("crlf"),
        (false, false) => None,
    }
}

/// Line endings on disk of every text file in `idx`. Reads the files itself: `ls-files --eol` also
/// unpacks every blob, which takes seconds in a large repository.
async fn endings_on_disk(root: &Path, idx: &TempIndex) -> Result<Vec<(String, String)>> {
    let out = checked(root, &["ls-files", "-z"], idx.env()).await?;
    let root = root.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let paths: Vec<&str> = out.split('\0').filter(|p| !p.is_empty()).collect();
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
        let root = &root;
        std::thread::scope(|s| {
            let jobs: Vec<_> = paths
                .chunks(paths.len().div_ceil(threads).max(1))
                .map(|chunk| s.spawn(move || chunk.iter().filter_map(|p| Some((p.to_string(), ending_of(&root.join(p))?.to_string()))).collect::<Vec<_>>()))
                .collect();
            jobs.into_iter().flat_map(|j| j.join().unwrap_or_default()).collect()
        })
    })
    .await
    .map_err(|e| AppError::new("GIT", e.to_string()))
}

/// Which of `paths` git stores with LF only, with what it just wrote to disk.
async fn stored_as_lf(root: &Path, idx: &TempIndex, paths: &[String]) -> Result<Vec<(String, String)>> {
    let mut found = Vec::new();
    // Chunked: Windows limits the length of a command line.
    for chunk in paths.chunks(100) {
        let mut args = vec!["--literal-pathspecs", "ls-files", "--eol", "-z", "--"];
        args.extend(chunk.iter().map(String::as_str));
        let out = checked(root, &args, idx.env()).await?;
        found.extend(out.split('\0').filter_map(|l| {
            let (info, path) = l.split_once('\t')?;
            let mut info = info.split_whitespace();
            (info.next()? == "i/lf").then_some(())?;
            Some((path.to_string(), info.next()?.strip_prefix("w/")?.to_string()))
        }));
    }
    Ok(found)
}

/// What git's LF normalisation drops from a checkpoint tree: each file's line endings on disk.
/// Kept in `.git/mas-checkpoints/<tree>`: the usual style, then the files that differ from it.
/// shortcut: these small files are never pruned, add a cleanup if they pile up.
struct LineEndings {
    usual: String,
    /// "lf", "crlf", or the blob id of a file mixing both.
    except: HashMap<String, String>,
}

impl LineEndings {
    async fn file(root: &Path, tree: &str) -> Result<PathBuf> {
        let dir = checked(root, &["rev-parse", "--git-common-dir"], Opts::default()).await?;
        Ok(root.join(dir.trim()).join("mas-checkpoints").join(tree))
    }

    /// Files without line endings are not listed; they have none to restore.
    async fn save(root: &Path, tree: &str, idx: &TempIndex) -> Result<()> {
        let mut files = endings_on_disk(root, idx).await?;
        let count = |style: &str| files.iter().filter(|(_, s)| s == style).count();
        let usual = if count("lf") > count("crlf") { "lf" } else { "crlf" };
        files.retain(|(_, s)| s != usual);

        let mixed: Vec<&str> = files.iter().filter(|(_, s)| s == "mixed").map(|(p, _)| p.as_str()).collect();
        if !mixed.is_empty() {
            let opts = Opts::default().stdin(mixed.join("\n") + "\n");
            let ids = checked(root, &["hash-object", "-w", "--no-filters", "--stdin-paths"], opts).await?;
            let mut ids = lines(&ids).map(String::from);
            for (_, style) in files.iter_mut().filter(|(_, s)| s == "mixed") {
                *style = ids.next().unwrap_or_default();
            }
        }
        let body: String = files.iter().map(|(p, s)| format!("\0{s}\t{p}")).collect();
        let file = Self::file(root, tree).await?;
        std::fs::create_dir_all(file.parent().unwrap_or(root))?;
        std::fs::write(file, format!("{usual}{body}"))?;
        Ok(())
    }

    /// `None` for checkpoints made before line endings were recorded.
    async fn load(root: &Path, tree: &str) -> Option<Self> {
        let text = std::fs::read_to_string(Self::file(root, tree).await.ok()?).ok()?;
        let mut parts = text.split('\0');
        let usual = parts.next()?.to_string();
        let except = parts.filter_map(|l| l.split_once('\t')).map(|(s, p)| (p.to_string(), s.to_string())).collect();
        Some(Self { usual, except })
    }

    fn of(&self, path: &str) -> &str {
        self.except.get(path).unwrap_or(&self.usual)
    }

    /// Whether `path` is known to have had other line endings than `now`.
    fn differs(&self, path: &str, now: &str) -> bool {
        let then = self.of(path);
        matches!(now, "lf" | "crlf" | "mixed") && then != now
    }
}

/// Write `paths` (all files when `None`) from the tree `pre`, with the line endings they had.
async fn write_files(root: &Path, pre: &str, endings: Option<&LineEndings>, paths: Option<&[String]>) -> Result<()> {
    let idx = TempIndex::new("restore");
    checked(root, &["read-tree", pre], idx.env()).await?;
    match paths {
        Some([]) => return Ok(()),
        Some(p) => checked(root, &["checkout-index", "-f", "-z", "--stdin"], idx.env().stdin(p.join("\0") + "\0")).await?,
        None => checked(root, &["checkout-index", "-a", "-f"], idx.env()).await?,
    };
    let Some(endings) = endings else { return Ok(()) };
    let written = match paths {
        Some(p) => p.to_vec(),
        None => endings_on_disk(root, &idx).await?.into_iter().map(|(p, _)| p).collect(),
    };
    for (path, now) in stored_as_lf(root, &idx, &written).await? {
        if !endings.differs(&path, &now) {
            continue;
        }
        let full = safe_path(root, &path)?;
        let style = endings.of(&path);
        if is_tree_hash(style) {
            let blob = git(root, &["cat-file", "blob", style]).await;
            if !blob.ok() {
                fail!("GIT", "Không đọc được nội dung gốc của {path}: {}", blob.error_text(""));
            }
            std::fs::write(&full, blob.raw)?;
            continue;
        }
        let bytes = std::fs::read(&full)?;
        let mut out = Vec::with_capacity(bytes.len());
        for (i, b) in bytes.iter().enumerate() {
            if *b == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                continue;
            }
            if *b == b'\n' && style == "crlf" {
                out.push(b'\r');
            }
            out.push(*b);
        }
        std::fs::write(&full, out)?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChangedFile {
    pub path: String,
    pub code: String,
    pub additions: u32,
    pub deletions: u32,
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
    let names = ["-c", "core.quotePath=false", "diff-tree", "-r", "--name-status", pre, &target];
    let counts = ["-c", "core.quotePath=false", "diff-tree", "-r", "--numstat", pre, &target];
    let (r, ns) = futures::join!(git(&root, &names), git(&root, &counts));
    if !r.ok() {
        return vec![];
    }
    let counts = crate::status::parse_numstat(&ns.stdout);
    lines(&r.stdout)
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| {
            let parts: Vec<&str> = l.split('\t').collect();
            (parts.len() >= 2).then(|| {
                let path = parts[parts.len() - 1].to_string();
                let (additions, deletions) = counts.get(&path).copied().unwrap_or_default();
                ChangedFile { code: parts[0].chars().next().map(String::from).unwrap_or_default(), path, additions, deletions }
            })
        })
        .collect()
}

/// Restore the whole working tree to `pre` (undo one AI turn): files changed
/// since are rewritten byte-for-byte, files created after it are removed.
pub async fn restore(dir: &str, pre: &str) -> Result<()> {
    let root = repo_root(dir).await.ok_or_else(|| AppError::new("NOT_A_REPO", "Thư mục không phải Git repository"))?;
    if !is_tree_hash(pre) {
        fail!("INVALID_INPUT", "Mã checkpoint tree không hợp lệ");
    }
    let endings = LineEndings::load(&root, pre).await;
    let Ok((cur, cur_idx)) = snapshot(&root).await else {
        return write_files(&root, pre, endings.as_ref(), None).await;
    };
    let diff = checked(&root, &["diff-tree", "-r", "-z", "--name-status", pre, &cur], Opts::default()).await?;
    let mut changed: Vec<String> = Vec::new();
    let mut fields = diff.split('\0');
    while let (Some(code), Some(rel)) = (fields.next(), fields.next()) {
        if code != "A" {
            changed.push(rel.to_string());
            continue;
        }
        let full = safe_path(&root, rel)?;
        if full.is_file() {
            std::fs::remove_file(&full)?;
        }
    }
    if let Some(e) = &endings {
        // Same text, other line endings: invisible to the tree diff. A file that mixed both then and now is left alone.
        let seen: HashSet<String> = diff.split('\0').map(String::from).collect();
        let now = endings_on_disk(&root, &cur_idx).await?;
        changed.extend(now.into_iter().filter(|(p, s)| !seen.contains(p) && !(s == "mixed" && is_tree_hash(e.of(p))) && e.differs(p, s)).map(|(p, _)| p));
    }
    write_files(&root, pre, endings.as_ref(), Some(&changed)).await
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
    if let Some(p) = full.parent() {
        std::fs::create_dir_all(p)?;
    }
    let endings = LineEndings::load(&root, pre).await;
    write_files(&root, pre, endings.as_ref(), Some(&[normalized])).await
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
        let a = changed.iter().find(|c| c.path == "a.txt").unwrap();
        assert_eq!((a.additions, a.deletions), (1, 1));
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

    /// `core.autocrlf` and `text=auto` store LF only, so a plain checkout would turn every file into CRLF.
    #[tokio::test]
    async fn restore_keeps_line_endings() {
        for attributes in ["", "* text=auto\n"] {
            let (_d, root) = temp_repo().await;
            let dir = s(&root);
            crate::runner::ck(&root, &["config", "core.autocrlf", "true"]).await.unwrap();
            write(&root, ".gitattributes", attributes);
            let before = [
                ("edited-lf.txt", "một\nhai\n"),
                ("edited-crlf.txt", "một\r\nhai\r\n"),
                ("edited-mixed.txt", "một\nhai\r\nba\n"),
                ("rewritten-as-lf.txt", "same\r\ntext\r\n"),
                ("rewritten-as-mixed.txt", "same\ntext\n"),
                ("sub/deleted có dấu.txt", "x\ny\n"),
                ("one-file.txt", "p\nq\n"),
                ("untouched.txt", "a\nb\n"),
            ];
            for (p, text) in before {
                write(&root, p, text);
            }
            let untouched = root.join("untouched.txt");
            let written = std::fs::metadata(&untouched).unwrap().modified().unwrap();
            let pre = capture(&dir).await.unwrap();

            for p in ["edited-lf.txt", "edited-crlf.txt", "edited-mixed.txt", "one-file.txt"] {
                write(&root, p, "changed\n");
            }
            write(&root, "rewritten-as-lf.txt", "same\ntext\n");
            write(&root, "rewritten-as-mixed.txt", "same\r\ntext\n");
            std::fs::remove_file(root.join("sub/deleted có dấu.txt")).unwrap();

            restore_file(&dir, &pre, "one-file.txt").await.unwrap();
            assert_eq!(std::fs::read_to_string(root.join("one-file.txt")).unwrap(), "p\nq\n");
            restore(&dir, &pre).await.unwrap();
            for (p, text) in before {
                assert_eq!(std::fs::read_to_string(root.join(p)).unwrap(), text, "{p} with attributes {attributes:?}");
            }
            assert_eq!(std::fs::metadata(&untouched).unwrap().modified().unwrap(), written, "untouched files are not rewritten");

            // Checkpoints from older versions have no record: other files must still be left alone.
            std::fs::remove_file(LineEndings::file(&root, &pre).await.unwrap()).unwrap();
            write(&root, "edited-crlf.txt", "changed\n");
            restore(&dir, &pre).await.unwrap();
            for (p, text) in before {
                assert_eq!(std::fs::read_to_string(root.join(p)).unwrap(), text, "{p} without a record");
            }
        }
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
