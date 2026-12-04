//! Provider adapters: how to invoke each CLI headlessly and how to turn its
//! stream-json output into [`AgentEvent`]s. Adding a provider = one file here
//! plus an entry in [`adapter`] and [`crate::providers`].

pub mod agy;
pub mod claude;
pub mod codex;

use std::collections::HashMap;

use serde_json::Value;

use crate::events::AgentEvent;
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
        "multiedit",
        "write",
        "write_file",
        "write_to_file",
        "replace",
        "replace_file_content",
        "multi_replace_file_content",
        "notebookedit",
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
        &["file_path", "path", "TargetFile", "AbsolutePath", "command", "CommandLine", "pattern", "Query", "query", "url", "description", "prompt"];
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
        assert_eq!(classify_tool("Task"), "agent");
        assert_eq!(classify_tool("mcp__x__y"), "mcp");
        assert_eq!(classify_tool("WebFetch"), "other");
    }

    #[test]
    fn summaries() {
        let v = serde_json::json!({"file_path": "C:\\repo\\src\\a.ts", "x": 1});
        assert_eq!(summarize_input(&v, Some("C:\\repo")), "src\\a.ts");
        let long = "x".repeat(200);
        assert!(summarize_input(&serde_json::json!({ "command": long }), None).ends_with('…'));
        assert_eq!(summarize_input(&serde_json::json!({}), None), "");
    }
}
