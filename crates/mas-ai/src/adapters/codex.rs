use serde_json::Value;

use super::{json_or_text, last_lines, Adapter, BuildInput, CommandSpec, ProcessError, StreamState};
use crate::events::{js_string, take, AgentEvent, JsonExt};
use crate::providers::ProviderId;

pub struct Codex;

fn error_text(raw: &str) -> String {
    let t = raw.trim();
    if t.starts_with('{') {
        if let Ok(v) = serde_json::from_str::<Value>(t) {
            if let Some(m) = v.pointer("/error/message").and_then(Value::as_str) {
                return m.into();
            }
            if let Some(m) = v.s("message") {
                return m.into();
            }
        }
    }
    t.into()
}

impl Adapter for Codex {
    fn provider(&self) -> ProviderId {
        ProviderId::Codex
    }

    fn build_headless(&self, i: &BuildInput) -> CommandSpec {
        let mut a: Vec<String> = vec!["exec".into()];
        if let Some(w) = &i.work_dir {
            a.extend(["-C".into(), w.clone()]);
        }
        match i.mode.as_str() {
            "plan" => a.extend(["--sandbox".into(), "read-only".into()]),
            "edit" => a.extend(["--sandbox".into(), "workspace-write".into()]),
            _ => a.push("--dangerously-bypass-approvals-and-sandbox".into()),
        }
        a.extend(["--skip-git-repo-check".into(), "--json".into()]);
        if let Some(s) = &i.provider_session_id {
            a.extend(["resume".into(), s.clone()]);
        }
        // Empty model = respect ~/.codex/config.toml.
        if !i.model.trim().is_empty() {
            a.extend(["-m".into(), i.model.trim().into()]);
        }
        for img in &i.image_paths {
            a.extend(["-i".into(), img.clone()]);
        }
        if i.provider_session_id.is_none() {
            for d in &i.extra_dirs {
                a.extend(["--add-dir".into(), d.clone()]);
            }
        }
        a.push("-".into());
        CommandSpec { args: a, stdin: i.prompt.clone(), unset_env: vec![] }
    }

    fn interactive_args(&self, session_id: Option<&str>, model: &str) -> Vec<String> {
        let mut a = Vec::new();
        if !model.trim().is_empty() {
            a.extend(["-m".into(), model.trim().into()]);
        }
        if let Some(s) = session_id {
            a.extend(["resume".into(), s.into()]);
        }
        a
    }

    fn parse_line(&self, line: &str, st: &mut StreamState) -> Vec<AgentEvent> {
        let j = match json_or_text(line) {
            Ok(j) => j,
            Err(e) => return e,
        };
        // Legacy format: { msg: {...} }
        if let Some(m) = j.get("msg").filter(|m| m.is_object()) {
            return match m.s("type") {
                Some("agent_message") if m.s("message").is_some() => vec![AgentEvent::text(m.s("message").unwrap())],
                Some("exec_command_begin") => {
                    let cmd = match m.get("command") {
                        Some(Value::Array(a)) => a.iter().map(|x| js_string(Some(x), "")).collect::<Vec<_>>().join(" "),
                        other => js_string(other, ""),
                    };
                    vec![AgentEvent::tool_start(st.next_id("codex-cmd"), "Chạy lệnh", "bash", take(&cmd, 140), serde_json::json!({ "command": cmd }))]
                }
                Some("error") => vec![AgentEvent::error(error_text(&js_string(m.get("message"), "Codex error")))],
                _ => vec![],
            };
        }
        let mut ev = Vec::new();
        match j.s("type").unwrap_or("") {
            "thread.started" => {
                if let Some(t) = j.s("thread_id") {
                    ev.push(AgentEvent::init(t));
                }
            }
            "item.started" => {
                if let Some(it) = j.get("item").filter(|v| v.is_object()) {
                    if it.s("type") == Some("command_execution") {
                        let cmd = js_string(it.get("command"), "");
                        let id = match it.get("id") {
                            Some(v) if !v.is_null() => js_string(Some(v), ""),
                            _ => st.next_id("cmd"),
                        };
                        ev.push(AgentEvent::tool_start(id, "Chạy lệnh", "bash", take(&cmd, 140), serde_json::json!({ "command": cmd })));
                    }
                }
            }
            "item.completed" => {
                let Some(it) = j.get("item").filter(|v| v.is_object()) else { return ev };
                let id_or = |st: &mut StreamState, p: &str| match it.get("id") {
                    Some(v) if !v.is_null() => js_string(Some(v), ""),
                    _ => st.next_id(p),
                };
                match it.s("type").unwrap_or("") {
                    "agent_message" if it.s("text").is_some() => ev.push(AgentEvent::text(it.s("text").unwrap())),
                    "reasoning" if it.s("text").is_some() => ev.push(AgentEvent::thinking(it.s("text").unwrap())),
                    "command_execution" => {
                        let code = it.get("exit_code").and_then(Value::as_i64).unwrap_or(0);
                        ev.push(AgentEvent::tool_result(js_string(it.get("id"), ""), code == 0, take(&js_string(it.get("aggregated_output"), ""), 2000)));
                    }
                    "file_change" => {
                        let changes = it.a("changes").cloned().unwrap_or_default();
                        let summary = changes
                            .iter()
                            .map(|c| format!("{} {}", c.s("kind").unwrap_or("edit"), c.s("path").unwrap_or("")))
                            .collect::<Vec<_>>()
                            .join(", ");
                        let id = id_or(st, "file");
                        ev.push(AgentEvent::tool_start(id.clone(), "Sửa file", "edit", take(&summary, 140), serde_json::json!({ "changes": changes })));
                        ev.push(AgentEvent::tool_result(id, true, summary));
                    }
                    "mcp_tool_call" => {
                        let name = format!("{} · {}", js_string(it.get("server"), "mcp"), js_string(it.get("tool"), "call"));
                        let args = it.get("arguments").cloned().filter(|v| v.is_object()).unwrap_or_else(|| serde_json::json!({}));
                        ev.push(AgentEvent::tool_start(id_or(st, "mcp"), name, "mcp", "", args));
                    }
                    "web_search" => {
                        let q = js_string(it.get("query"), "");
                        ev.push(AgentEvent::tool_start(id_or(st, "web"), "Tìm web", "search", q.clone(), serde_json::json!({ "query": it.get("query") })));
                    }
                    "error" => {
                        let msg = error_text(&js_string(it.get("message"), ""));
                        let low = msg.to_lowercase();
                        // Codex reports some non-fatal notices as items of type "error".
                        if low.contains("will be omitted from requests") || low.contains("defaulting to fallback metadata") {
                            ev.push(AgentEvent::thinking(format!("[Codex notice] {msg}\n")));
                        } else {
                            ev.push(AgentEvent::error(msg));
                        }
                    }
                    _ => {}
                }
            }
            "turn.completed" => {
                let u = j.get("usage").cloned().unwrap_or(Value::Null);
                ev.push(AgentEvent::TurnComplete {
                    duration_ms: 0,
                    input_tokens: u.u("input_tokens"),
                    output_tokens: u.u("output_tokens"),
                    cache_read_tokens: u.u("cached_input_tokens"),
                    cost_usd: None,
                    is_error: false,
                    error_hint: None,
                    permission_denials: None,
                    context_tokens: None,
                });
            }
            "turn.failed" => {
                let msg = error_text(&js_string(j.pointer("/error/message"), "Codex turn failed"));
                ev.push(AgentEvent::error(msg.clone()));
                ev.push(AgentEvent::TurnComplete {
                    duration_ms: 0,
                    input_tokens: None,
                    output_tokens: None,
                    cache_read_tokens: None,
                    cost_usd: None,
                    is_error: true,
                    error_hint: Some(msg),
                    permission_denials: None,
                    context_tokens: None,
                });
            }
            "error" => ev.push(AgentEvent::error(error_text(&js_string(j.get("message"), "Codex error")))),
            _ => {}
        }
        ev
    }

    fn format_process_error(&self, code: i32, stderr: &str) -> ProcessError {
        let clean = last_lines(stderr, 12);
        let low = stderr.to_lowercase();
        let hint = if low.contains("models cache") || low.contains("model cache") || low.contains("base_instructions") {
            Some("Cache model Codex không tương thích. Hãy cập nhật @openai/codex trong Cài đặt.".to_string())
        } else if (low.contains("model") && low.contains("not supported")) || (low.contains("unsupported") && low.contains("model")) {
            Some("Model đã chọn không được tài khoản ChatGPT/API này hỗ trợ — hãy chọn \"Mặc định của CLI\" hoặc model khác.".into())
        } else if low.contains("login") || low.contains("log in") || low.contains("auth") || low.contains("401") || low.contains("credential") {
            Some("Codex chưa đăng nhập — mở Terminal nhúng và chạy `codex login`.".into())
        } else {
            None
        };
        ProcessError { message: format!("Codex thoát mã {code}{}", if clean.is_empty() { String::new() } else { format!(":\n{clean}") }), hint }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_and_stream() {
        let spec = Codex.build_headless(&BuildInput {
            mode: "plan".into(),
            model: " ".into(),
            prompt: "p".into(),
            work_dir: Some("C:/w".into()),
            image_paths: vec!["a.png".into()],
            extra_dirs: vec!["C:/x".into()],
            ..Default::default()
        });
        assert_eq!(spec.args, vec!["exec", "-C", "C:/w", "--sandbox", "read-only", "--skip-git-repo-check", "--json", "-i", "a.png", "--add-dir", "C:/x", "-"]);
        let mut st = StreamState::default();
        assert_eq!(Codex.parse_line(r#"{"type":"thread.started","thread_id":"t"}"#, &mut st), vec![AgentEvent::init("t")]);
        let fc = Codex.parse_line(r#"{"type":"item.completed","item":{"id":"i1","type":"file_change","changes":[{"kind":"add","path":"a.ts"}]}}"#, &mut st);
        assert_eq!(fc.len(), 2);
        let n = Codex.parse_line(r#"{"type":"item.completed","item":{"type":"error","message":"tier will be omitted from requests"}}"#, &mut st);
        assert!(matches!(&n[0], AgentEvent::ThinkingDelta { .. }));
        let f = Codex.parse_line(r#"{"type":"turn.failed","error":{"message":"{\"error\":{\"message\":\"quota\"}}"}}"#, &mut st);
        assert_eq!(f[0], AgentEvent::error("quota"));
        let legacy = Codex.parse_line(r#"{"msg":{"type":"exec_command_begin","command":["git","status"]}}"#, &mut st);
        assert!(matches!(&legacy[0], AgentEvent::ToolStart { summary, .. } if summary == "git status"));
    }
}
