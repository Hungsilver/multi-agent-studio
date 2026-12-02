//! Branch list, commit graph with lane layout, commit and range diffs,
//! branch switching and the feature-branch / merge-request flow.

use std::collections::HashMap;

use mas_core::{fail, Result};
use once_cell::sync::Lazy;
use regex::Regex;

use crate::runner::{checked, ck, git, lines, repo_root, require_root, safe_path, Opts};
use crate::types::*;

static HASH: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[0-9a-fA-F]{7,40}$").unwrap());
static SAFE_REF: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[A-Za-z0-9._/-]+$").unwrap());
static NUMSTAT: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(\d+|-)\t(\d+|-)\t(.+)$").unwrap());
static FLOW_NAME: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[a-z0-9]+(-[a-z0-9]+)*$").unwrap());
static SSH_REMOTE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[\w.-]+@([^:]+):(.+?)(\.git)?$").unwrap());
static CRED: Lazy<Regex> = Lazy::new(|| Regex::new(r"://[^/@\s]+@").unwrap());
static REMOTE_HEAD: Lazy<Regex> = Lazy::new(|| Regex::new(r"^refs/remotes/[^/]+/HEAD$").unwrap());

fn check_hash(h: &str, msg: &str) -> Result<()> {
    if !HASH.is_match(h) {
        fail!("INVALID_REF", "{msg}");
    }
    Ok(())
}

pub async fn branches(dir: &str) -> Vec<BranchInfo> {
    let Some(root) = repo_root(dir).await else { return vec![] };
    let fmt = "--format=%(refname)%1f%(refname:short)%1f%(HEAD)%1f%(upstream:short)%1f%(upstream:track)";
    let r = git(&root, &["for-each-ref", fmt, "refs/heads", "refs/remotes", "refs/tags"]).await;
    if !r.ok() {
        return vec![];
    }
    lines(&r.stdout)
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\x1f').collect();
            if f.len() < 5 || REMOTE_HEAD.is_match(f[0]) {
                return None;
            }
            let kind = if f[0].starts_with("refs/heads/") {
                "local"
            } else if f[0].starts_with("refs/remotes/") {
                "remote"
            } else {
                "tag"
            };
            Some(BranchInfo { kind, name: f[1].into(), current: f[2] == "*", upstream: f[3].into(), track: f[4].into() })
        })
        .collect()
}

pub async fn graph(dir: &str, q: GitGraphQuery) -> Vec<CommitNode> {
    let Some(root) = repo_root(dir).await else { return vec![] };
    let count = q.count.unwrap_or(150).clamp(10, 1000).to_string();
    let mut args: Vec<String> = [
        "-c",
        "core.quotePath=false",
        "log",
        "--date-order",
        "--date=format:%d/%m/%Y %H:%M",
        "--pretty=format:%H%x1f%h%x1f%P%x1f%an%x1f%ad%x1f%D%x1f%s",
        "-n",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    args.push(count);
    if q.first_parent == Some(true) {
        args.push("--first-parent".into());
    }
    let scope = q.branch.unwrap_or_default().trim().to_string();
    if scope == "__head__" {
        args.push("HEAD".into());
    } else if !scope.is_empty() && scope != "__all__" && SAFE_REF.is_match(&scope) && !scope.starts_with('-') && !scope.contains("..") {
        args.push(scope);
    } else {
        args.extend(["--exclude=refs/stash".into(), "--all".into()]);
    }
    let author = q.author.unwrap_or_default().trim().to_string();
    if !author.is_empty() && !author.starts_with('-') {
        args.push(format!("--author={author}"));
    }
    let search = q.search.unwrap_or_default().trim().to_string();
    if !search.is_empty() && !search.starts_with('-') {
        let mut pushed = false;
        if HASH.is_match(&search) {
            let v = git(&root, &["rev-parse", "--verify", "--quiet", &format!("{search}^{{commit}}")]).await;
            if v.ok() {
                args.push(v.stdout.trim().into());
                pushed = true;
            }
        }
        if !pushed {
            args.push("--regexp-ignore-case".into());
            args.push(format!("--grep={search}"));
        }
    }
    let fp = q.file_path.unwrap_or_default().trim().replace('\\', "/");
    if !fp.is_empty() && !fp.starts_with('-') && safe_path(&root, &fp).is_ok() {
        args.push("--".into());
        args.push(fp);
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let r = git(&root, &refs).await;
    if !r.ok() {
        return vec![];
    }
    layout(&r.stdout)
}

/// Lane layout for `git log` output (`%H %h %P %an %ad %D %s`, 0x1f-separated).
pub fn layout(out: &str) -> Vec<CommitNode> {
    let mut lanes: Vec<Option<String>> = Vec::new();
    let mut colors: Vec<usize> = Vec::new();
    let mut next_color = 0usize;
    let mut nodes = Vec::new();
    for line in lines(out) {
        let f: Vec<&str> = line.split('\x1f').collect();
        if f.len() < 7 {
            continue;
        }
        let hash = f[0].to_string();
        let parents: Vec<&str> = f[2].split(' ').filter(|p| !p.is_empty()).collect();
        let mut segs = Vec::new();
        let width = lanes.len();
        let found = lanes.iter().position(|l| l.as_deref() == Some(hash.as_str()));
        let is_tip = found.is_none();
        let col = match found {
            Some(c) => c,
            None => {
                let c = match lanes.iter().position(Option::is_none) {
                    Some(c) => c,
                    None => {
                        lanes.push(None);
                        colors.push(0);
                        lanes.len() - 1
                    }
                };
                lanes[c] = Some(hash.clone());
                colors[c] = next_color;
                next_color += 1;
                c
            }
        };
        let color = colors[col];
        for k in 0..width {
            let Some(w) = lanes[k].clone() else { continue };
            if w != hash {
                segs.push(GraphSegment { kind: 0, from_col: k, to_col: k, color_index: colors[k] });
                continue;
            }
            if k != col {
                segs.push(GraphSegment { kind: 1, from_col: k, to_col: col, color_index: colors[k] });
                lanes[k] = None;
            } else if !is_tip {
                segs.push(GraphSegment { kind: 1, from_col: col, to_col: col, color_index: color });
            }
        }
        lanes[col] = None;
        for (i, p) in parents.iter().enumerate() {
            if let Some(e) = lanes.iter().position(|l| l.as_deref() == Some(*p)) {
                segs.push(GraphSegment { kind: 2, from_col: col, to_col: e, color_index: if i == 0 { color } else { colors[e] } });
                continue;
            }
            let e = if i == 0 {
                col
            } else {
                let e = match lanes.iter().position(Option::is_none) {
                    Some(e) => e,
                    None => {
                        lanes.push(None);
                        colors.push(0);
                        lanes.len() - 1
                    }
                };
                colors[e] = next_color;
                next_color += 1;
                e
            };
            lanes[e] = Some(p.to_string());
            segs.push(GraphSegment { kind: 2, from_col: col, to_col: e, color_index: colors[e] });
        }
        while matches!(lanes.last(), Some(None)) {
            lanes.pop();
            colors.pop();
        }
        nodes.push(CommitNode {
            hash,
            short_hash: f[1].into(),
            author: f[3].into(),
            date: f[4].into(),
            refs: f[5].into(),
            subject: f[6..].join(" "),
            is_merge: parents.len() > 1,
            col,
            color_index: color,
            lanes: width.max(lanes.len()).max(col + 1),
            segments: segs,
        });
    }
    nodes
}

fn name_status(out: &str) -> Vec<NameStatus> {
    lines(out)
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .filter(|f| f.len() >= 2)
        .map(|f| NameStatus {
            code: f[0].chars().next().map(String::from).unwrap_or_default(),
            path: f[f.len() - 1].into(),
            old_path: (f.len() > 2).then(|| f[1].to_string()),
        })
        .collect()
}

pub async fn commit_detail(dir: &str, hash: &str) -> Result<CommitDetail> {
    let root = require_root(dir).await?;
    check_hash(hash, "Mã commit không hợp lệ")?;
    let info = ck(
        &root,
        &["show", "-s", "--date=format:%d/%m/%Y %H:%M:%S", "--format=Commit:  %H%nTác giả: %an <%ae>%nNgày:    %ad%nCha:     %P%n%n%B", hash],
    )
    .await?;
    let files = ck(&root, &["-c", "core.quotePath=false", "show", "--format=", "--name-status", "-M", "-m", "--first-parent", hash]).await?;
    Ok(CommitDetail { hash: hash.into(), info, files: name_status(&files) })
}

fn bin_or(r: &crate::runner::GitOut) -> bool {
    r.raw.contains(&0)
}

pub async fn commit_file_diff(dir: &str, hash: &str, file: &str) -> Result<DiffResult> {
    let Some(root) = repo_root(dir).await else { return Ok(DiffResult::empty(file)) };
    check_hash(hash, "Mã commit không hợp lệ")?;
    let norm = file.replace('\\', "/");
    let parent = git(&root, &["rev-parse", &format!("{hash}^")]).await;
    let parent = if parent.ok() { parent.stdout.trim().to_string() } else { String::new() };
    let ns = git(&root, &["-c", "core.quotePath=false", "show", "--format=", "--numstat", "-M", "-m", "--first-parent", hash, "--", &norm]).await;
    if lines(&ns.stdout).any(|l| l.starts_with("-\t-\t")) {
        return Ok(DiffResult { path: norm, modified: "(File nhị phân)".into(), is_binary: true, ..Default::default() });
    }
    let orig = if parent.is_empty() { None } else { Some(git(&root, &["show", &format!("{parent}:{norm}")]).await) };
    let m = git(&root, &["show", &format!("{hash}:{norm}")]).await;
    let uni = git(&root, &["-c", "core.quotePath=false", "show", "--format=", "-M", "-m", "--first-parent", hash, "--", &norm]).await;
    let bin = orig.as_ref().map(bin_or).unwrap_or(false) || bin_or(&m);
    Ok(DiffResult {
        path: norm,
        original: if bin { String::new() } else { orig.filter(|o| o.ok()).map(|o| o.stdout).unwrap_or_default() },
        modified: if bin { "(File nhị phân)".into() } else if m.ok() { m.stdout } else { String::new() },
        unified_diff: if bin { String::new() } else { uni.stdout },
        is_binary: bin,
    })
}

pub async fn range_diff(dir: &str, from: &str, to: &str) -> Result<CommitRangeDiff> {
    let root = require_root(dir).await?;
    check_hash(from, "Mã commit so sánh không hợp lệ")?;
    check_hash(to, "Mã commit so sánh không hợp lệ")?;
    let (st, ns) = futures::join!(
        checked(&root, &["-c", "core.quotePath=false", "diff", "--name-status", "-M", from, to], Opts::default()),
        checked(&root, &["-c", "core.quotePath=false", "diff", "--numstat", "-M", from, to], Opts::default())
    );
    let (st, ns) = (st?, ns?);
    let mut stats: HashMap<String, (Option<u32>, Option<u32>)> = HashMap::new();
    for l in lines(&ns) {
        let Some(m) = NUMSTAT.captures(l) else { continue };
        let key = if m[3].contains(" => ") {
            m[3].rsplit(" => ").next().unwrap_or("").replace(['{', '}'], "")
        } else {
            m[3].to_string()
        };
        stats.insert(key, (m[1].parse().ok(), m[2].parse().ok()));
    }
    let files = name_status(&st)
        .into_iter()
        .map(|n| {
            let s = stats.get(&n.path).copied().unwrap_or((None, None));
            RangeFile { code: n.code, path: n.path, old_path: n.old_path, additions: s.0, deletions: s.1 }
        })
        .collect();
    Ok(CommitRangeDiff { from_hash: from.into(), to_hash: to.into(), files })
}

pub async fn range_file_diff(dir: &str, from: &str, to: &str, file: &str) -> Result<DiffResult> {
    let Some(root) = repo_root(dir).await else { return Ok(DiffResult::empty(file)) };
    check_hash(from, "Mã commit so sánh không hợp lệ")?;
    check_hash(to, "Mã commit so sánh không hợp lệ")?;
    let norm = file.replace('\\', "/");
    let (o, m, u) = futures::join!(
        git(&root, &["show", &format!("{from}:{norm}")]),
        git(&root, &["show", &format!("{to}:{norm}")]),
        git(&root, &["-c", "core.quotePath=false", "diff", "-M", from, to, "--", &norm])
    );
    let bin = bin_or(&o) || bin_or(&m);
    Ok(DiffResult {
        path: norm,
        original: if bin || !o.ok() { String::new() } else { o.stdout },
        modified: if bin { "(File nhị phân)".into() } else if m.ok() { m.stdout } else { String::new() },
        unified_diff: if bin { String::new() } else { u.stdout },
        is_binary: bin,
    })
}

pub async fn commit_patch(dir: &str, hash: &str) -> Result<String> {
    let root = require_root(dir).await?;
    check_hash(hash, "Mã commit không hợp lệ")?;
    ck(&root, &["-c", "core.quotePath=false", "format-patch", "-1", "--stdout", hash]).await
}

pub async fn switch_branch(dir: &str, name: &str, is_remote: bool, auto_stash: bool) -> Result<String> {
    let root = require_root(dir).await?;
    if !SAFE_REF.is_match(name) || name.contains("..") || name.starts_with('-') {
        fail!("INVALID_REF", "Tên nhánh không hợp lệ");
    }
    let target = if is_remote { name.split_once('/').map(|(_, b)| b).unwrap_or(name) } else { name };
    let dirty = !ck(&root, &["status", "--porcelain", "--untracked-files=no"]).await?.trim().is_empty();
    if dirty && !auto_stash {
        fail!("DIRTY", "Đang có thay đổi chưa commit — hãy commit, stash hoặc chọn Tự động Stash trước khi đổi nhánh");
    }
    let mut stashed = false;
    if dirty && auto_stash && !ck(&root, &["status", "--porcelain"]).await?.trim().is_empty() {
        ck(&root, &["stash", "push", "-u", "-m", &format!("auto-stash before switch to {target}")]).await?;
        stashed = true;
    }
    ck(&root, &["switch", target]).await?;
    if stashed {
        if !git(&root, &["stash", "pop"]).await.ok() {
            return Ok(format!("Đã chuyển sang nhánh {target}, nhưng khôi phục auto-stash gặp xung đột — hãy kiểm tra File Status."));
        }
        return Ok(format!("Đã auto-stash, chuyển sang nhánh {target} và khôi phục thay đổi."));
    }
    Ok(format!("Đã chuyển sang nhánh {target}"))
}

pub async fn create_flow_branch(dir: &str, kind: &str, name: &str, carry: bool) -> Result<String> {
    let root = require_root(dir).await?;
    if !["feature", "fix", "bugfix", "hotfix"].contains(&kind) {
        fail!("INVALID_INPUT", "Loại nhánh không hợp lệ: {kind}");
    }
    if !FLOW_NAME.is_match(name) {
        fail!("INVALID_INPUT", "Tên nhánh chỉ gồm chữ thường, số và dấu gạch ngang (vd: ai-workstation)");
    }
    let base = if kind == "hotfix" { "production" } else { "main" };
    let branch = format!("{kind}/{name}");
    if !ck(&root, &["status", "--porcelain"]).await?.trim().is_empty() && !carry {
        fail!("DIRTY", "Đang có thay đổi chưa commit — bật \"Mang theo thay đổi\" hoặc commit trước");
    }
    checked(&root, &["fetch", "origin", "--prune"], Opts::timeout(60)).await?;
    let origin_base = format!("origin/{base}");
    if !git(&root, &["rev-parse", "--verify", "--quiet", &origin_base]).await.ok() {
        fail!("NOT_FOUND", "Không tìm thấy {origin_base}");
    }
    ck(&root, &["switch", "--no-track", "-c", &branch, &origin_base]).await?;
    Ok(format!("Đã tạo nhánh {branch} từ {origin_base}"))
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PushMr {
    pub message: String,
    pub mr_url: Option<String>,
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'!' | b'*' | b'\'' | b'(' | b')' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn mr_url(remote: &str, branch: &str, target: &str) -> Option<String> {
    let web = if let Some(m) = SSH_REMOTE.captures(remote) {
        format!("https://{}/{}", &m[1], &m[2])
    } else if !remote.is_empty() {
        CRED.replace(remote, "://").trim_end_matches(".git").to_string()
    } else {
        return None;
    };
    if !(web.starts_with("http://") || web.starts_with("https://")) {
        return None;
    }
    Some(if web.contains("github.com") {
        format!("{web}/compare/{target}...{}?expand=1", encode(branch))
    } else {
        format!(
            "{web}/-/merge_requests/new?merge_request%5Bsource_branch%5D={}&merge_request%5Btarget_branch%5D={target}",
            encode(branch)
        )
    })
}

pub async fn push_for_mr(dir: &str) -> Result<PushMr> {
    let root = require_root(dir).await?;
    let branch = ck(&root, &["rev-parse", "--abbrev-ref", "HEAD"]).await?.trim().to_string();
    if ["main", "production", "master", "HEAD", ""].contains(&branch.as_str()) {
        fail!("INVALID_INPUT", "Đang ở '{branch}' — chỉ push nhánh feature/fix/bugfix/hotfix/ai");
    }
    let target = if branch.starts_with("hotfix/") { "production" } else { "main" };
    checked(&root, &["push", "-u", "origin", &branch], Opts::timeout(120)).await?;
    let remote = git(&root, &["config", "--get", "remote.origin.url"]).await.stdout.trim().to_string();
    Ok(PushMr { message: format!("Đã push {branch} → đích {target}"), mr_url: mr_url(&remote, &branch, target) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::testutil::{s, temp_repo, write};

    #[test]
    fn lane_layout_for_a_merge() {
        // M merges B into A; B and A both come from R.
        let out = "M\x1fm\x1fA B\x1fx\x1fd\x1f\x1fmerge\nB\x1fb\x1fR\x1fx\x1fd\x1f\x1fb\nA\x1fa\x1fR\x1fx\x1fd\x1f\x1fa\nR\x1fr\x1f\x1fx\x1fd\x1f\x1froot";
        let n = layout(out);
        assert_eq!(n.len(), 4);
        assert!(n[0].is_merge);
        // Same algorithm as v1: R stays in the lane B opened, A joins it.
        assert_eq!((n[0].col, n[1].col, n[2].col, n[3].col), (0, 1, 0, 1));
        assert!(n[2].segments.iter().any(|s| s.kind == 2 && s.from_col == 0 && s.to_col == 1));
        assert_eq!(n[0].lanes, 2);
    }

    #[test]
    fn merge_request_urls() {
        assert_eq!(
            mr_url("git@github.com:me/repo.git", "feature/x", "main").unwrap(),
            "https://github.com/me/repo/compare/main...feature%2Fx?expand=1"
        );
        assert!(mr_url("https://user:tok@gitlab.com/g/p.git", "fix/y", "main").unwrap().starts_with("https://gitlab.com/g/p/-/merge_requests/new"));
        assert_eq!(mr_url("", "b", "main"), None);
    }

    #[tokio::test]
    async fn graph_detail_and_switch() {
        let (_d, root) = temp_repo().await;
        let dir = s(&root);
        write(&root, "a.txt", "a\n");
        ck(&root, &["add", "-A"]).await.unwrap();
        ck(&root, &["commit", "-qm", "add a"]).await.unwrap();
        let g = graph(&dir, GitGraphQuery::default()).await;
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].subject, "add a");
        let d = commit_detail(&dir, &g[0].hash).await.unwrap();
        assert_eq!(d.files[0].path, "a.txt");
        let fd = commit_file_diff(&dir, &g[0].hash, "a.txt").await.unwrap();
        assert_eq!(fd.modified, "a\n");
        let rd = range_diff(&dir, &g[1].hash, &g[0].hash).await.unwrap();
        assert_eq!(rd.files[0].additions, Some(1));
        assert!(commit_patch(&dir, &g[0].hash).await.unwrap().contains("Subject: [PATCH] add a"));
        let grep = graph(&dir, GitGraphQuery { search: Some("add".into()), ..Default::default() }).await;
        assert_eq!(grep.len(), 1);

        ck(&root, &["branch", "dev"]).await.unwrap();
        write(&root, "a.txt", "dirty\n");
        assert!(switch_branch(&dir, "dev", false, false).await.is_err());
        let msg = switch_branch(&dir, "dev", false, true).await.unwrap();
        assert!(msg.contains("auto-stash"), "{msg}");
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "dirty\n");
        assert!(branches(&dir).await.iter().any(|b| b.name == "dev" && b.current));
        assert!(commit_detail(&dir, "nothex!").await.is_err());
    }
}
