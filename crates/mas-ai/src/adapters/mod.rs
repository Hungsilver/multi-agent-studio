//! Provider adapters: how to invoke each CLI headlessly and how to turn its
//! stream-json output into [`AgentEvent`]s. Adding a provider = one file here
//! plus an entry in [`adapter`] and [`crate::providers`].

pub mod agy;
pub mod claude;
pub mod codex;

use std::collections::HashMap;

use serde_json::Value;

use crate::events::{AgentEvent, QuestionItem, QuestionOption};
use crate::providers::ProviderId;

#[derive(Debug, Clone, Default)]
pub struct BuildInput {
    pub mode: String,
    pub model: String,
    pub effort: String,
    pub provider_session_id: Option<String>,
    pub prompt: String,
    pub image_paths: Vec<String>,
    pub extra_dirs: Vec<String>,
    pub claude_auth_mode: String,
    pub work_dir: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandSpec {
    pub args: Vec<String>,
    pub stdin: String,
    pub unset_env: Vec<String>,
}

#[derive(Debug, Default)]
pub struct StreamState {
    pub seen_text_delta: bool,
    pub active_tool_calls: HashMap<String, (String, String)>,
    /// Monotonic counter standing in for `Date.now()` in generated call ids.
    pub counter: u64,
    /// Context size (prompt + reply tokens) of the most recent model call in this turn.
    pub last_context_tokens: Option<u64>,
    /// Codex only: thread id and the thread's (input, output) totals before this turn.
    pub codex_thread: Option<(String, u64, u64)>,
}

impl StreamState {
    pub fn next_id(&mut self, prefix: &str) -> String {
        self.counter += 1;
        format!("{prefix}-{}", self.counter)
    }
}

pub struct ProcessError {
    pub message: String,
    pub hint: Option<String>,
}

pub trait Adapter: Send + Sync {
    fn provider(&self) -> ProviderId;
    fn build_headless(&self, input: &BuildInput) -> CommandSpec;
    fn interactive_args(&self, session_id: Option<&str>, model: &str) -> Vec<String>;
    fn parse_line(&self, line: &str, state: &mut StreamState) -> Vec<AgentEvent>;
    fn format_process_error(&self, exit_code: i32, stderr: &str) -> ProcessError;
}

pub fn adapter(p: ProviderId) -> &'static dyn Adapter {
    match p {
        ProviderId::Claude => &claude::Claude,
        ProviderId::Codex => &codex::Codex,
        ProviderId::Agy => &agy::Agy,
    }
}

/// Non-JSON output lines are emitted as plain text events.
pub(crate) fn json_or_text(line: &str) -> Result<Value, Vec<AgentEvent>> {
    let t = line.trim();
    if t.is_empty() {
        return Err(vec![]);
    }
    if !t.starts_with('{') {
        return Err(vec![AgentEvent::text(format!("{t}\n"))]);
    }
    serde_json::from_str(t).map_err(|_| vec![])
}

pub fn classify_tool(name: &str) -> &'static str {
    let n = name.to_lowercase();
    let any = |list: &[&str]| list.contains(&n.as_str());
    if any(&["read", "read_file", "view_file", "glob", "ls", "list_dir", "list_directory", "find_by_name"]) {
        "read"
    } else if any(&["grep", "search", "search_file_content", "grep_search", "ripgrep", "web_search"]) {
        "search"
    } else if any(&[
        "edit",
        "edit_file",
        "multiedit",
        "write",
        "write_file",
        "write_to_file",
        "replace",
        "replace_file_content",
        "multi_replace_file_content",
        "notebookedit",
        "notebook_edit",
        "sed_file",
        "sửa file",
    ]) {
        "edit"
    } else if any(&["bash", "run_command", "run_shell_command", "powershell", "chạy lệnh", "command_execution"]) {
        "bash"
    } else if n.contains("subagent") || n == "task" || n == "invoke_subagent" {
        "agent"
    } else if n.contains("mcp") || n.contains('·') {
        "mcp"
    } else {
        "other"
    }
}

pub fn summarize_input(input: &Value, cwd: Option<&str>) -> String {
    const KEYS: &[&str] =
        &["file_path", "path", "Path", "DirectoryPath", "TargetFile", "AbsolutePath", "command", "CommandLine", "pattern", "Query", "query", "url", "description", "prompt"];
    for k in KEYS {
        let Some(v) = input.get(*k).and_then(Value::as_str) else { continue };
        if v.trim().is_empty() {
            continue;
        }
        let mut clean = v.trim().lines().next().unwrap_or("").to_string();
        if let Some(cwd) = cwd {
            let prefix = format!("{}\\", cwd.trim_end_matches(['\\', '/']));
            if clean.to_lowercase().starts_with(&prefix.to_lowercase()) {
                clean = clean[prefix.len()..].to_string();
            }
        }
        return if clean.chars().count() > 140 { format!("{}…", crate::events::take(&clean, 140)) } else { clean };
    }
    String::new()
}

pub(crate) fn extract_questions_from_tool_input(name: &str, input: &Value) -> Option<Vec<QuestionItem>> {
    let n = name.trim().to_lowercase();
    if !matches!(n.as_str(), "ask_question" | "askuserquestion" | "ask_user_question") {
        return None;
    }
    let single;
    let items: &[Value] = if let Some(arr) = input.get("questions").and_then(Value::as_array) {
        arr
    } else if input.get("question").and_then(Value::as_str).is_some() {
        single = [input.clone()];
        &single
    } else {
        return None;
    };

    let mut out = Vec::new();
    for item in items {
        let Some(q_text) = item.get("question").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let header = item
            .get("header")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let multi_select = item
            .get("is_multi_select")
            .or_else(|| item.get("multiSelect"))
            .or_else(|| item.get("multi_select"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let options: Vec<QuestionOption> = item
            .get("options")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|opt| match opt {
                        Value::String(s) => {
                            let label = s.trim();
                            (!label.is_empty()).then(|| QuestionOption { label: label.to_string(), description: None })
                        }
                        Value::Object(_) => {
                            let label = opt
                                .get("label")
                                .or_else(|| opt.get("title"))
                                .or_else(|| opt.get("text"))
                                .or_else(|| opt.get("value"))
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())?;
                            let description = opt
                                .get("description")
                                .and_then(Value::as_str)
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty());
                            Some(QuestionOption { label: label.to_string(), description })
                        }
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !options.is_empty() {
            out.push(QuestionItem {
                question: q_text.to_string(),
                header,
                options,
                multi_select,
            });
        }
    }
    (!out.is_empty()).then_some(out)
}

pub(crate) fn last_lines(s: &str, n: usize) -> String {
    let v: Vec<&str> = s.trim().lines().collect();
    v[v.len().saturating_sub(n)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories() {
        assert_eq!(classify_tool("Read"), "read");
        assert_eq!(classify_tool("Bash"), "bash");
        assert_eq!(classify_tool("MultiEdit"), "edit");
        assert_eq!(classify_tool("edit_file"), "edit");
        assert_eq!(classify_tool("sed_file"), "edit");
        assert_eq!(classify_tool("notebook_edit"), "edit");
        assert_eq!(classify_tool("Task"), "agent");
        assert_eq!(classify_tool("mcp__x__y"), "mcp");
        assert_eq!(classify_tool("WebFetch"), "other");
    }

    #[test]
    fn summaries() {
        let v = serde_json::json!({"file_path": "C:\\repo\\src\\a.ts", "x": 1});
        assert_eq!(summarize_input(&v, Some("C:\\repo")), "src\\a.ts");
        assert_eq!(summarize_input(&serde_json::json!({"Path": "src/math.js"}), None), "src/math.js");
        let long = "x".repeat(200);
        assert!(summarize_input(&serde_json::json!({ "command": long }), None).ends_with('…'));
        assert_eq!(summarize_input(&serde_json::json!({}), None), "");
    }

    #[test]
    fn extracts_questions_for_agy_and_claude_shapes() {
        let agy_in = serde_json::json!({
            "questions": [{
                "question": "Bạn muốn format số kiểu nào?",
                "is_multi_select": false,
                "options": ["Tiền tệ VND", "Phần trăm (%)"]
            }]
        });
        let q1 = extract_questions_from_tool_input("ask_question", &agy_in).unwrap();
        assert_eq!(q1.len(), 1);
        assert_eq!(q1[0].options.len(), 2);
        assert_eq!(q1[0].options[0].label, "Tiền tệ VND");
        assert!(!q1[0].multi_select);

        let claude_in = serde_json::json!({
            "questions": [{
                "header": "Format",
                "question": "Chọn các định dạng hỗ trợ",
                "multiSelect": true,
                "options": [
                    { "label": "VND", "description": "Định dạng tiền Việt" },
                    { "label": "USD" }
                ]
            }]
        });
        let q2 = extract_questions_from_tool_input("AskUserQuestion", &claude_in).unwrap();
        assert_eq!(q2[0].header.as_deref(), Some("Format"));
        assert!(q2[0].multi_select);
        assert_eq!(q2[0].options[0].description.as_deref(), Some("Định dạng tiền Việt"));
        assert!(extract_questions_from_tool_input("read_file", &agy_in).is_none());
    }
}
