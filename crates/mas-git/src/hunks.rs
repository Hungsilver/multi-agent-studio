//! Unified diff parsing and partial patches (hunk / selected lines), used for
//! hunk- and line-level stage, unstage and discard. Port of v1 `diff-hunks.ts`.

use mas_core::{fail, Result};
use once_cell::sync::Lazy;
use regex::Regex;

static HUNK: Lazy<Regex> = Lazy::new(|| Regex::new(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@").unwrap());
static HUNK_TAIL: Lazy<Regex> = Lazy::new(|| Regex::new(r"^@@ -\d+(?:,\d+)? \+\d+(?:,\d+)? @@(.*)$").unwrap());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Add,
    Del,
    Meta,
}

#[derive(Debug, Clone)]
pub struct DiffLine {
    pub kind: LineKind,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct Hunk {
    pub header: String,
    pub old_start: u32,
    pub new_start: u32,
    pub lines: Vec<DiffLine>,
    /// Raw lines including the header (index 0), CR preserved.
    pub raw_lines: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ParsedDiff {
    pub header_lines: Vec<String>,
    pub hunks: Vec<Hunk>,
    pub crlf: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HunkAction {
    Stage,
    Unstage,
    Discard,
}

impl HunkAction {
    pub fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "stage" => Self::Stage,
            "unstage" => Self::Unstage,
            "discard" => Self::Discard,
            _ => fail!("INVALID_INPUT", "Hành động không hợp lệ: {s}"),
        })
    }
}

pub fn parse(diff: &str) -> ParsedDiff {
    if diff.trim().is_empty() {
        return ParsedDiff::default();
    }
    let crlf = diff.contains("\r\n");
    let mut raw: Vec<&str> = diff.split('\n').collect();
    if raw.last() == Some(&"") {
        raw.pop();
    }
    let mut out = ParsedDiff { crlf, ..Default::default() };
    for raw_line in raw {
        let clean = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some(m) = HUNK.captures(clean) {
            out.hunks.push(Hunk {
                header: clean.to_string(),
                old_start: m[1].parse().unwrap_or(0),
                new_start: m[3].parse().unwrap_or(0),
                lines: vec![],
                raw_lines: vec![raw_line.to_string()],
            });
            continue;
        }
        let Some(h) = out.hunks.last_mut() else {
            out.header_lines.push(raw_line.to_string());
            continue;
        };
        h.raw_lines.push(raw_line.to_string());
        let (kind, content) = if let Some(r) = clean.strip_prefix('+') {
            (LineKind::Add, r)
        } else if let Some(r) = clean.strip_prefix('-') {
            (LineKind::Del, r)
        } else if clean.starts_with('\\') {
            (LineKind::Meta, clean)
        } else {
            (LineKind::Context, clean.strip_prefix(' ').unwrap_or(clean))
        };
        h.lines.push(DiffLine { kind, content: content.to_string() });
    }
    out
}

pub fn single_hunk_patch(p: &ParsedDiff, idx: usize) -> Result<String> {
    let Some(h) = p.hunks.get(idx) else { fail!("NOT_FOUND", "Không tìm thấy hunk #{idx}") };
    let mut all = p.header_lines.clone();
    all.extend(h.raw_lines.iter().cloned());
    Ok(format!("{}\n", all.join("\n")))
}

/// Patch containing only the selected changed lines. Unselected changes turn
/// into context or disappear depending on the apply direction.
pub fn selected_lines_patch(p: &ParsedDiff, idx: usize, selected: &[usize], action: HunkAction) -> Result<String> {
    let Some(h) = p.hunks.get(idx) else { fail!("NOT_FOUND", "Không tìm thấy hunk #{idx}") };
    let sel: std::collections::HashSet<usize> = selected.iter().copied().collect();
    if !h.lines.iter().enumerate().any(|(i, l)| sel.contains(&i) && matches!(l.kind, LineKind::Add | LineKind::Del)) {
        fail!("INVALID_INPUT", "Chưa chọn dòng thêm hoặc xóa nào trong hunk.");
    }
    let reverse = matches!(action, HunkAction::Unstage | HunkAction::Discard);
    let suffix = if p.crlf { "\r" } else { "" };
    let mut body: Vec<String> = Vec::new();
    let (mut old_n, mut new_n) = (0u32, 0u32);
    for (i, line) in h.lines.iter().enumerate() {
        let raw = h.raw_lines.get(i + 1).cloned().unwrap_or_default();
        let picked = sel.contains(&i);
        match line.kind {
            LineKind::Meta => {
                if !body.is_empty() {
                    body.push(raw);
                }
            }
            LineKind::Context => {
                old_n += 1;
                new_n += 1;
                body.push(if raw.is_empty() { format!(" {}{suffix}", line.content) } else { raw });
            }
            LineKind::Add => {
                if picked {
                    new_n += 1;
                    body.push(if raw.is_empty() { format!("+{}{suffix}", line.content) } else { raw });
                } else if reverse {
                    // Still present in the target when reversing: becomes context.
                    old_n += 1;
                    new_n += 1;
                    body.push(format!(" {}{suffix}", line.content));
                }
            }
            LineKind::Del => {
                if picked {
                    old_n += 1;
                    body.push(if raw.is_empty() { format!("-{}{suffix}", line.content) } else { raw });
                } else if !reverse {
                    // Still present when applying forward: becomes context.
                    old_n += 1;
                    new_n += 1;
                    body.push(format!(" {}{suffix}", line.content));
                }
            }
        }
    }
    let old_start = if old_n == 0 { 0 } else { h.old_start };
    let new_start = if new_n == 0 { 0 } else { h.new_start };
    let tail = HUNK_TAIL.captures(&h.header).map(|c| c[1].to_string()).unwrap_or_default();
    let mut all = p.header_lines.clone();
    all.push(format!("@@ -{old_start},{old_n} +{new_start},{new_n} @@{tail}"));
    all.extend(body);
    Ok(format!("{}\n", all.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &str = "diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n@@ -1,3 +1,3 @@ fn x\n a\n-b\n+B\n c\n@@ -10,2 +10,3 @@\n x\n+y\n z\n";

    #[test]
    fn parses_hunks() {
        let p = parse(DIFF);
        assert_eq!(p.header_lines.len(), 4);
        assert_eq!(p.hunks.len(), 2);
        assert_eq!(p.hunks[0].lines.len(), 4);
        assert_eq!(p.hunks[1].new_start, 10);
        assert!(single_hunk_patch(&p, 1).unwrap().ends_with("@@ -10,2 +10,3 @@\n x\n+y\n z\n"));
        assert!(single_hunk_patch(&p, 9).is_err());
    }

    #[test]
    fn selected_lines_forward_and_reverse() {
        let p = parse(DIFF);
        // Stage only the "+B" line: the unselected "-b" becomes context.
        let fwd = selected_lines_patch(&p, 0, &[2], HunkAction::Stage).unwrap();
        assert!(fwd.contains("@@ -1,3 +1,4 @@ fn x\n a\n b\n+B\n c\n"), "{fwd}");
        // Unstage only "-b": the unselected "+B" becomes context.
        let rev = selected_lines_patch(&p, 0, &[1], HunkAction::Unstage).unwrap();
        assert!(rev.contains("@@ -1,4 +1,3 @@ fn x\n a\n-b\n B\n c\n"), "{rev}");
        assert!(selected_lines_patch(&p, 0, &[0], HunkAction::Stage).is_err());
    }

    #[test]
    fn crlf_is_preserved() {
        let crlf = DIFF.replace('\n', "\r\n");
        let p = parse(&crlf);
        assert!(p.crlf);
        let fwd = selected_lines_patch(&p, 0, &[2], HunkAction::Stage).unwrap();
        assert!(fwd.contains(" b\r\n"));
    }
}
