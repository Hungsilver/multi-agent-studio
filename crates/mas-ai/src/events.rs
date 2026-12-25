//! Normalized agent events shared across all AI CLI adapters and the UI.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QuestionOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QuestionItem {
    pub question: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub multi_select: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type")]
pub enum AgentEvent {
    #[serde(rename = "session.init", rename_all = "camelCase")]
    SessionInit {
        provider_session_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tools: Option<Vec<String>>,
    },
    #[serde(rename = "thinking.delta")]
    ThinkingDelta { text: String },
    #[serde(rename = "text.delta")]
    TextDelta { text: String },
    #[serde(rename = "tool.start", rename_all = "camelCase")]
    ToolStart { call_id: String, name: String, category: String, summary: String, input: Value },
    #[serde(rename = "tool.result", rename_all = "camelCase")]
    ToolResult { call_id: String, ok: bool, output: String },
    #[serde(rename = "plan.proposed", rename_all = "camelCase")]
    PlanProposed {
        title: String,
        markdown: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        executor_provider: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        executor_model: Option<String>,
    },
    #[serde(rename = "question.asked", rename_all = "camelCase")]
    QuestionAsked {
        questions: Vec<QuestionItem>,
    },
    #[serde(rename = "handoff", rename_all = "camelCase")]
    Handoff { from_provider: String, to_provider: String, synced_turns_count: u32, summary: String },
    #[serde(rename = "orchestrator.phase", rename_all = "camelCase")]
    OrchestratorPhase {
        phase: String,
        provider: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        summary: String,
    },
    #[serde(rename = "context.compacted", rename_all = "camelCase")]
    ContextCompacted {
        trigger: String,
        compacted_turns_count: u32,
        before_tokens: u64,
        after_tokens: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        threshold_percent: Option<u32>,
    },
    #[serde(rename = "turn.complete", rename_all = "camelCase")]
    TurnComplete {
        duration_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input_tokens: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output_tokens: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cache_read_tokens: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cost_usd: Option<f64>,
        /// What the CLI reported: the running total of the whole conversation.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_cost_usd: Option<f64>,
        is_error: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error_hint: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        permission_denials: Option<u32>,
        /// Tokens in the context window on the turn's last model call (prompt + reply).
        /// `input_tokens` sums every call of the turn, so it overstates context use.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context_tokens: Option<u64>,
    },
    #[serde(rename = "error")]
    Error {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hint: Option<String>,
    },
}

impl AgentEvent {
    pub fn text(t: impl Into<String>) -> Self {
        Self::TextDelta { text: t.into() }
    }
    pub fn thinking(t: impl Into<String>) -> Self {
        Self::ThinkingDelta { text: t.into() }
    }
    pub fn error(m: impl Into<String>) -> Self {
        Self::Error { message: m.into(), hint: None }
    }
    pub fn init(id: impl Into<String>) -> Self {
        Self::SessionInit { provider_session_id: id.into(), model: None, tools: None }
    }
    pub fn tool_start(call_id: impl Into<String>, name: impl Into<String>, category: &str, summary: impl Into<String>, input: Value) -> Self {
        Self::ToolStart { call_id: call_id.into(), name: name.into(), category: category.into(), summary: summary.into(), input }
    }
    pub fn tool_result(call_id: impl Into<String>, ok: bool, output: impl Into<String>) -> Self {
        Self::ToolResult { call_id: call_id.into(), ok, output: output.into() }
    }
    pub fn complete(is_error: bool) -> Self {
        Self::TurnComplete {
            duration_ms: 0,
            input_tokens: None,
            output_tokens: None,
            cache_read_tokens: None,
            cost_usd: None,
            session_cost_usd: None,
            is_error,
            error_hint: None,
            permission_denials: None,
            context_tokens: None,
        }
    }
    pub fn is_text_delta(&self) -> bool {
        matches!(self, Self::TextDelta { .. })
    }
}

/// Helpers for reading loosely typed CLI JSON.
pub trait JsonExt {
    fn s(&self, k: &str) -> Option<&str>;
    fn u(&self, k: &str) -> Option<u64>;
    fn f(&self, k: &str) -> Option<f64>;
    fn o(&self, k: &str) -> Option<&Map<String, Value>>;
    fn a(&self, k: &str) -> Option<&Vec<Value>>;
}

impl JsonExt for Value {
    fn s(&self, k: &str) -> Option<&str> {
        self.get(k).and_then(Value::as_str)
    }
    fn u(&self, k: &str) -> Option<u64> {
        self.get(k).and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)))
    }
    fn f(&self, k: &str) -> Option<f64> {
        self.get(k).and_then(Value::as_f64)
    }
    fn o(&self, k: &str) -> Option<&Map<String, Value>> {
        self.get(k).and_then(Value::as_object)
    }
    fn a(&self, k: &str) -> Option<&Vec<Value>> {
        self.get(k).and_then(Value::as_array)
    }
}

/// `String(x ?? fallback)` from JS: strings as-is, numbers formatted, else fallback.
pub fn js_string(v: Option<&Value>, fallback: &str) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Null) | None => fallback.to_string(),
        Some(other) => other.to_string(),
    }
}

/// First `n` chars (JS `slice(0, n)` on UTF-16 is close enough for display text).
pub fn take(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_format_matches_v1() {
        let e = AgentEvent::tool_start("c1", "Bash", "bash", "ls", serde_json::json!({"command": "ls"}));
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["type"], "tool.start");
        assert_eq!(v["callId"], "c1");
        let c = serde_json::to_value(AgentEvent::complete(true)).unwrap();
        assert_eq!(c, serde_json::json!({"type": "turn.complete", "durationMs": 0, "isError": true}));
        let back: AgentEvent = serde_json::from_value(v).unwrap();
        assert_eq!(back, e);
    }
}
