//! Import an existing Claude Code transcript (`~/.claude/projects/<slug>/<id>.jsonl`).

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::adapters::{claude::Claude, Adapter, StreamState};
use crate::events::AgentEvent;

pub fn find_transcript(dir: &str, session_id: &str, claude_home: &Path) -> Option<PathBuf> {
    let root = claude_home.join("projects");
    if !root.is_dir() || session_id.is_empty() || session_id.contains(['/', '\\', '.']) {
        return None;
    }
    let slug: String = dir.trim_end_matches(['\\', '/']).chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let file = format!("{session_id}.jsonl");
    let direct = root.join(slug).join(&file);
    if direct.exists() {
        return Some(direct);
    }
    std::fs::read_dir(&root).ok()?.flatten().filter(|e| e.path().is_dir()).map(|e| e.path().join(&file)).find(|p| p.exists())
}

pub struct ImportedTurn {
    pub user_prompt: String,
    pub events: Vec<AgentEvent>,
}

pub fn parse_transcript(path: &Path, max_lines: usize) -> Vec<ImportedTurn> {
    let Ok(raw) = std::fs::read_to_string(path) else { return vec![] };
    let lines: Vec<&str> = raw
        .lines()
        .filter(|l| l.starts_with("{\"") && (l.contains("\"type\":\"user\"") || l.contains("\"type\":\"assistant\"")))
        .collect();
    let slice = &lines[lines.len().saturating_sub(max_lines)..];
    let mut st = StreamState::default();
    let mut turns: Vec<ImportedTurn> = Vec::new();
    for line in slice {
        let Ok(j) = serde_json::from_str::<Value>(line) else { continue };
        let truthy = |k: &str| j.get(k).map(crate::adapters::claude::truthy).unwrap_or(false);
        if truthy("isSidechain") || truthy("isMeta") {
            continue;
        }
        let msg = j.get("message");
        if msg.and_then(|m| m.get("model")).and_then(Value::as_str) == Some("<synthetic>") {
            continue;
        }
        if j.get("type").and_then(Value::as_str) == Some("user") {
            if let Some(c) = msg.and_then(|m| m.get("content")).and_then(Value::as_str) {
                let p = c.trim();
                if !p.is_empty() && !p.starts_with('<') {
                    turns.push(ImportedTurn { user_prompt: p.into(), events: vec![] });
                }
                continue;
            }
        }
        let parsed = Claude.parse_line(line, &mut st);
        if !parsed.is_empty() {
            if turns.is_empty() {
                turns.push(ImportedTurn { user_prompt: "(Lịch sử trước đó)".into(), events: vec![] });
            }
            turns.last_mut().unwrap().events.extend(parsed);
        }
    }
    turns
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_and_parses() {
        let d = tempfile::tempdir().unwrap();
        let proj = d.path().join("projects").join("C--repo");
        std::fs::create_dir_all(&proj).unwrap();
        let f = proj.join("abc.jsonl");
        std::fs::write(
            &f,
            [
                r#"{"type":"user","message":{"content":"Fix bug"}}"#,
                r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Done"}]}}"#,
                r#"{"type":"user","message":{"content":"<command>x</command>"}}"#,
                r#"{"type":"assistant","isSidechain":true,"message":{"content":[{"type":"text","text":"side"}]}}"#,
            ]
            .join("\n"),
        )
        .unwrap();
        let found = find_transcript("C:\\repo", "abc", d.path()).unwrap();
        assert_eq!(found, f);
        assert!(find_transcript("C:\\repo", "../x", d.path()).is_none());
        let t = parse_transcript(&found, 120);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].user_prompt, "Fix bug");
        assert_eq!(t[0].events, vec![AgentEvent::text("Done")]);
    }
}
