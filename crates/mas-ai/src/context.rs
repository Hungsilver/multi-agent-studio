//! Session memory, cross-provider handoff prompts, compaction and context-window
//! estimates.

use std::collections::BTreeSet;

use crate::events::{take, AgentEvent};
use crate::model::{Memory, MemoryPatch, ProviderState, Turn};
use crate::providers::ProviderId;

pub const HANDOFF_HISTORY_CHAR_BUDGET: usize = 60_000;

#[derive(Debug, Clone)]
pub struct SkillBrief {
    pub id: String,
    pub name: String,
    pub body: String,
}

#[derive(Debug, Clone, Default)]
pub struct RepoBrief {
    pub is_repo: bool,
    pub branch: String,
    pub added: u32,
    pub deleted: u32,
    pub untracked: u32,
}

fn len(s: &str) -> usize {
    s.chars().count()
}

/// Keep head and tail (conclusions usually sit at the end).
pub fn clip_middle(text: &str, max: usize) -> String {
    let n = len(text);
    if n <= max {
        return text.to_string();
    }
    let head = (max as f64 * 0.6).floor() as usize;
    let tail = max - head;
    let chars: Vec<char> = text.chars().collect();
    format!("{}\n...(đã rút gọn)...\n{}", chars[..head].iter().collect::<String>(), chars[n - tail..].iter().collect::<String>())
}

pub fn summarize_turn(t: &Turn) -> (String, Vec<String>) {
    let mut text = String::new();
    let mut tools = Vec::new();
    for e in &t.events {
        match &e.event {
            AgentEvent::TextDelta { text: x } => text.push_str(x),
            AgentEvent::ToolStart { name, summary, .. } => {
                tools.push(if summary.is_empty() { name.clone() } else { format!("{name} ({summary})") })
            }
            _ => {}
        }
    }
    (text.trim().to_string(), tools)
}

pub fn key_files(t: &Turn) -> Vec<String> {
    let mut seen = Vec::<String>::new();
    let mut add = |s: &str| {
        let s = s.trim();
        if !s.is_empty() && !seen.iter().any(|x| x == s) {
            seen.push(s.to_string());
        }
    };
    for e in &t.events {
        if let AgentEvent::ToolStart { input, .. } = &e.event {
            for k in ["file_path", "path", "TargetFile", "AbsolutePath"] {
                if let Some(v) = input.get(k).and_then(|v| v.as_str()) {
                    add(v);
                }
            }
        }
    }
    for a in &t.attachments {
        if let Some(p) = &a.path {
            if a.kind == "file" || a.kind == "folder" {
                add(p);
            }
        }
    }
    seen
}

pub struct Handoff {
    pub prompt: String,
    pub unsynced: usize,
    pub is_handoff: bool,
}

fn first_line(s: &str) -> &str {
    s.split('\n').next().unwrap_or("").trim_end_matches('\r')
}

pub fn build_handoff(
    target: ProviderId,
    memory: &Memory,
    turns: &[Turn],
    target_state: Option<&ProviderState>,
    skills: &[SkillBrief],
    repo: Option<&RepoBrief>,
    user_prompt: &str,
) -> Handoff {
    let last_synced = target_state.map(|s| s.last_synced_turn_index).unwrap_or(0);
    let compacted = memory.compacted_up_to_turn_index;
    let effective = last_synced.max(compacted);
    let unsynced: Vec<&Turn> = turns.iter().filter(|t| t.turn_index > effective && t.status != "running").collect();
    let has_mem = !memory.goal.trim().is_empty() || !memory.summary.trim().is_empty() || !memory.decisions.is_empty() || !memory.pinned_notes.is_empty();
    let no_provider_session = target_state.and_then(|s| s.provider_session_id.as_ref()).is_none();
    let needs = !unsynced.is_empty() || (compacted > 0 && has_mem) || (no_provider_session && (has_mem || !skills.is_empty()));
    if !needs && skills.is_empty() {
        return Handoff { prompt: user_prompt.to_string(), unsynced: 0, is_handoff: false };
    }
    let mut sections: Vec<String> = Vec::new();
    if needs {
        sections.push("<session_context_handoff>".into());
        sections.push(format!(
            "Bạn đang tiếp quản phiên làm việc này trên công cụ **{}**. Dưới đây là toàn bộ bộ nhớ phiên và các lượt hội thoại trước để đảm bảo giữ nguyên 100% ngữ cảnh.",
            target.upper()
        ));
        if let Some(r) = repo.filter(|r| r.is_repo) {
            sections.push(format!(
                "### Trạng thái Git hiện tại\n- Nhánh: `{}`\n- Thay đổi chưa commit: +{} / -{}, {} file mới",
                r.branch, r.added, r.deleted, r.untracked
            ));
        }
        if has_mem {
            let mut m = vec!["### Bộ nhớ ngữ cảnh phiên (Session Memory)".to_string()];
            if !memory.goal.trim().is_empty() {
                m.push(format!("- **Mục tiêu:** {}", memory.goal.trim()));
            }
            if !memory.summary.trim().is_empty() {
                m.push(format!("- **Tóm tắt tiến độ:** {}", memory.summary.trim()));
            }
            if !memory.decisions.is_empty() {
                m.push(format!("- **Quyết định kỹ thuật đã chốt:**\n{}", memory.decisions.iter().map(|d| format!("  - {d}")).collect::<Vec<_>>().join("\n")));
            }
            if !memory.pinned_notes.is_empty() {
                m.push(format!("- **Lưu ý ghim:**\n{}", memory.pinned_notes.iter().map(|d| format!("  - {d}")).collect::<Vec<_>>().join("\n")));
            }
            if !memory.key_files.is_empty() {
                m.push(format!("- **File trọng tâm:** {}", memory.key_files.iter().take(15).map(|f| format!("`{f}`")).collect::<Vec<_>>().join(", ")));
            }
            sections.push(m.join("\n"));
        }
        if !unsynced.is_empty() {
            let header = format!("### Lịch sử {} lượt trao đổi chưa đồng bộ sang {}", unsynced.len(), target.as_str());
            // Newest first: recent turns keep detail; once the budget runs out older ones become one line.
            let mut budget = HANDOFF_HISTORY_CHAR_BUDGET as i64;
            let mut blocks: Vec<String> = Vec::new();
            for t in unsynced.iter().rev() {
                let (text, tools) = summarize_turn(t);
                let mut lines = vec![format!("#### Lượt #{} (trên {})", t.turn_index, t.provider.as_str())];
                if budget > 0 {
                    lines.push(format!("**Người dùng:**\n{}", clip_middle(&t.user_prompt, 3000)));
                    if !tools.is_empty() {
                        lines.push(format!("**Thao tác đã chạy:** {}", tools.iter().take(12).cloned().collect::<Vec<_>>().join("; ")));
                    }
                    if !text.is_empty() {
                        lines.push(format!("**Trợ lý trả lời:**\n{}", clip_middle(&text, 2600)));
                    }
                } else {
                    let head = take(first_line(&t.user_prompt), 140);
                    let reply = take(text.split('\n').find(|l| !l.trim().is_empty()).unwrap_or(""), 160);
                    lines.push(format!("- {head}{} (đã rút gọn)", if reply.is_empty() { String::new() } else { format!(" → {reply}") }));
                }
                let block = lines.join("\n\n");
                budget -= len(&block) as i64;
                blocks.insert(0, block);
            }
            let mut all = vec![header];
            all.extend(blocks);
            sections.push(all.join("\n\n"));
        }
        sections.push("</session_context_handoff>".into());
    }
    if !skills.is_empty() {
        sections.push(
            skills.iter().map(|s| format!("<active_skill name=\"{}\">\n{}\n</active_skill>", s.name, s.body.trim())).collect::<Vec<_>>().join("\n\n"),
        );
    }
    sections.push(user_prompt.to_string());
    Handoff { prompt: sections.join("\n\n"), unsynced: unsynced.len(), is_handoff: !unsynced.is_empty() }
}

pub fn compact_from_turns(memory: &Memory, turns: &[Turn]) -> MemoryPatch {
    let prev = memory.compacted_up_to_turn_index;
    let completed: Vec<&Turn> = turns.iter().filter(|t| t.status == "completed").collect();
    let newly: Vec<&Turn> = completed.iter().copied().filter(|t| t.turn_index > prev).collect();
    let mut key: Vec<String> = memory.key_files.clone();
    let existing: Vec<String> = {
        let v: Vec<String> = memory.summary.split('\n').map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        v[v.len().saturating_sub(8)..].to_vec()
    };
    let source: Vec<&Turn> = if !newly.is_empty() {
        newly[newly.len().saturating_sub(16)..].to_vec()
    } else {
        completed[completed.len().saturating_sub(12)..].to_vec()
    };
    let mut bullets = Vec::new();
    for t in &source {
        for f in key_files(t) {
            if !key.contains(&f) {
                key.push(f);
            }
        }
        let (text, tools) = summarize_turn(t);
        let first = take(first_line(&t.user_prompt), 90);
        let reply = take(text.split('\n').find(|l| !l.trim().is_empty()).unwrap_or(""), 110);
        let tool_note = if tools.is_empty() { String::new() } else { format!(" [{} tools]", tools.len()) };
        bullets.push(format!(
            "#{} ({}): {first}{tool_note}{}",
            t.turn_index,
            t.provider.as_str(),
            if reply.is_empty() { String::new() } else { format!(" → {reply}") }
        ));
    }
    let mut merged: Vec<String> = Vec::new();
    for b in existing.into_iter().chain(bullets) {
        if !merged.contains(&b) {
            merged.push(b);
        }
    }
    let merged = merged[merged.len().saturating_sub(24)..].to_vec();
    let latest = completed.last().map(|t| t.turn_index).unwrap_or(prev);
    let goal = if memory.goal.trim().is_empty() {
        completed.first().map(|t| take(first_line(&t.user_prompt), 140)).unwrap_or_default()
    } else {
        memory.goal.trim().to_string()
    };
    key.truncate(30);
    MemoryPatch {
        goal: Some(goal),
        summary: Some(merged.join("\n")),
        decisions: Some(memory.decisions.clone()),
        pinned_notes: Some(memory.pinned_notes.clone()),
        key_files: Some(key),
        active_skill_ids: Some(memory.active_skill_ids.clone()),
        compacted_up_to_turn_index: Some(latest),
    }
}

pub fn context_limit(p: ProviderId, model: &str) -> u64 {
    let m = model.to_lowercase();
    match p {
        ProviderId::Claude => {
            // Claude 4.5 and older; everything since has 1M.
            if ["-4-5", "-4-1", "-4-2025"].iter().any(|v| m.contains(v)) {
                200_000
            } else {
                1_000_000
            }
        }
        ProviderId::Codex => {
            let home = crate::cli::codex_home();
            let model = if model.is_empty() { crate::cli::codex_config_model(&home).unwrap_or_default() } else { model.to_string() };
            crate::cli::codex_context_windows(&home).get(&model).copied().unwrap_or(272_000)
        }
        ProviderId::Agy => {
            if m.contains("claude") {
                200_000
            } else if m.contains("gpt-oss") {
                128_000
            } else {
                1_000_000
            }
        }
    }
}

fn turn_chars(t: &Turn) -> usize {
    let mut n = len(&t.user_prompt);
    for e in &t.events {
        n += match &e.event {
            AgentEvent::TextDelta { text } | AgentEvent::ThinkingDelta { text } => len(text),
            AgentEvent::ToolResult { output, .. } => len(output).min(4000),
            AgentEvent::PlanProposed { markdown, .. } => len(markdown),
            _ => 0,
        };
    }
    n
}

#[derive(Debug, Clone, Copy)]
pub struct ContextUsage {
    pub used_tokens: u64,
    pub limit_tokens: u64,
    pub percent: f64,
    pub active_turns: usize,
}

pub fn estimate_usage(p: ProviderId, model: &str, turns: &[Turn], memory: &Memory, skills_chars: usize) -> ContextUsage {
    let limit = context_limit(p, model);
    let active: Vec<&Turn> = turns.iter().filter(|t| t.turn_index > memory.compacted_up_to_turn_index).collect();
    let mem_len = len(&memory.goal) + len(&memory.summary) + len(&memory.decisions.join("\n")) + len(&memory.pinned_notes.join("\n")) + len(&memory.key_files.join(","));
    let tok = |c: usize| (c as f64 / 3.8).ceil() as u64;
    let (mem_t, skill_t) = (tok(mem_len), tok(skills_chars));
    let last_reported = active.iter().rposition(|t| t.status == "completed" && t.input_tokens.unwrap_or(0) > 0);
    let used = match last_reported {
        Some(i) => {
            let t = active[i];
            // The last model call's size: input_tokens sums every call in a tool-using turn.
            let last_call = t.events.iter().rev().find_map(|e| match &e.event {
                AgentEvent::TurnComplete { context_tokens, .. } => *context_tokens,
                _ => None,
            });
            let mut h = last_call.unwrap_or((t.input_tokens.unwrap_or(0) + t.output_tokens.unwrap_or(0)) as u64);
            for t in &active[i + 1..] {
                h += tok(turn_chars(t));
            }
            h.max(mem_t + skill_t)
        }
        None => active.iter().map(|t| tok(turn_chars(t))).sum::<u64>() + mem_t + skill_t,
    };
    let percent = ((used as f64 / limit as f64) * 1000.0).round() / 10.0;
    ContextUsage { used_tokens: used, limit_tokens: limit, percent: percent.min(100.0), active_turns: active.len() }
}

/// Deduplicate while keeping order.
pub fn dedupe(v: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    v.into_iter().filter(|x| seen.insert(x.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::StoredEvent;

    fn turn(idx: i64, prompt: &str, reply: &str, p: ProviderId) -> Turn {
        Turn {
            id: format!("t{idx}"),
            session_id: "s".into(),
            turn_index: idx,
            provider: p,
            model: String::new(),
            user_prompt: prompt.into(),
            attachments: vec![],
            pre_tree_hash: None,
            post_tree_hash: None,
            untracked_backup_id: None,
            status: "completed".into(),
            duration_ms: None,
            input_tokens: None,
            output_tokens: None,
            cost_usd: None,
            events: vec![
                StoredEvent { id: 1, turn_id: format!("t{idx}"), seq: 1, event: AgentEvent::text(reply), created_at: String::new() },
                StoredEvent {
                    id: 2,
                    turn_id: format!("t{idx}"),
                    seq: 2,
                    event: AgentEvent::tool_start("c", "Edit", "edit", "a.ts", serde_json::json!({"file_path": "src/a.ts"})),
                    created_at: String::new(),
                },
            ],
            created_at: String::new(),
        }
    }

    #[test]
    fn no_handoff_when_synced_and_empty() {
        let state = ProviderState { session_id: "s".into(), provider: ProviderId::Claude, provider_session_id: Some("x".into()), last_synced_turn_index: 1, updated_at: String::new() };
        let h = build_handoff(ProviderId::Claude, &Memory::default(), &[turn(1, "a", "b", ProviderId::Claude)], Some(&state), &[], None, "next");
        assert_eq!(h.prompt, "next");
        assert!(!h.is_handoff);
    }

    #[test]
    fn handoff_includes_history_and_respects_budget() {
        let big = "x".repeat(5000);
        let turns: Vec<Turn> = (1..=40).map(|i| turn(i, &format!("prompt {i}\n{big}"), &big, ProviderId::Codex)).collect();
        let h = build_handoff(ProviderId::Claude, &Memory::default(), &turns, None, &[], None, "continue");
        assert!(h.is_handoff);
        assert_eq!(h.unsynced, 40);
        assert!(h.prompt.starts_with("<session_context_handoff>"));
        assert!(h.prompt.ends_with("continue"));
        assert!(h.prompt.contains("(đã rút gọn)"), "old turns collapse once over budget");
        assert!(len(&h.prompt) < HANDOFF_HISTORY_CHAR_BUDGET + 20_000);
        assert!(h.prompt.contains("#### Lượt #40"));
    }

    #[test]
    fn compaction_and_usage() {
        let turns = vec![turn(1, "Build login\nmore", "Done the login", ProviderId::Claude), turn(2, "Add tests", "Added", ProviderId::Codex)];
        let p = compact_from_turns(&Memory::default(), &turns);
        assert_eq!(p.goal.as_deref(), Some("Build login"));
        assert_eq!(p.compacted_up_to_turn_index, Some(2));
        assert!(p.summary.unwrap().contains("#1 (claude): Build login [1 tools] → Done the login"));
        assert_eq!(p.key_files.unwrap(), vec!["src/a.ts".to_string()]);
        let u = estimate_usage(ProviderId::Claude, "", &turns, &Memory::default(), 0);
        assert_eq!(u.limit_tokens, 1_000_000);
        assert_eq!(u.active_turns, 2);
        assert!(u.used_tokens > 0);
        assert_eq!(context_limit(ProviderId::Claude, "claude-haiku-4-5"), 200_000);

        let mut tool_turn = turn(3, "x", "y", ProviderId::Claude);
        tool_turn.input_tokens = Some(900_000);
        tool_turn.events.push(StoredEvent {
            id: 3,
            turn_id: "t3".into(),
            seq: 3,
            event: serde_json::from_value(serde_json::json!({"type": "turn.complete", "durationMs": 1, "isError": false, "contextTokens": 32_000})).unwrap(),
            created_at: String::new(),
        });
        assert_eq!(estimate_usage(ProviderId::Claude, "", &[tool_turn], &Memory::default(), 0).used_tokens, 32_000);
    }

    #[test]
    fn clip_keeps_head_and_tail() {
        let s: String = (0..100).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
        let c = clip_middle(&s, 10);
        assert!(c.starts_with("abcdef") && c.contains("đã rút gọn"));
    }
}
