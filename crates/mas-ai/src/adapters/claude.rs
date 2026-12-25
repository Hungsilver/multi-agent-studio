use serde_json::Value;

use super::{classify_tool, extract_questions_from_tool_input, json_or_text, last_lines, summarize_input, Adapter, BuildInput, CommandSpec, ProcessError, StreamState};
use crate::events::{js_string, take, AgentEvent, JsonExt};
use crate::providers::ProviderId;

const CLAUDE_ENV_VARS: &[&str] = &["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_BASE_URL"];

pub struct Claude;

/// The CLI remembers API keys the user rejected; passing one again fails every turn.
pub fn env_key_rejected() -> bool {
    let key = std::env::var("ANTHROPIC_API_KEY").unwrap_or_default();
    if key.chars().count() < 20 {
        return false;
    }
    let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) else { return false };
    let Ok(raw) = std::fs::read_to_string(std::path::Path::new(&home).join(".claude.json")) else { return false };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else { return false };
    let suffix: String = key.chars().rev().take(20).collect::<Vec<_>>().into_iter().rev().collect();
    v.pointer("/customApiKeyResponses/rejected")
        .and_then(Value::as_array)
        .map(|a| a.iter().any(|x| x.as_str() == Some(&suffix)))
        .unwrap_or(false)
}

pub fn error_hint(text: &str) -> Option<String> {
    let t = text.to_lowercase();
    if t.contains("invalid api key") || t.contains("fix external api key") {
        return Some("ANTHROPIC_API_KEY trong biến môi trường đang bị từ chối. Bạn có thể chuyển sang \"Dùng tài khoản /login\" trong Cài đặt.".into());
    }
    if t.contains("oauth session expired") || t.contains("not logged in") || t.contains("please run /login") || t.contains("claude auth login") {
        return Some("Phiên đăng nhập Claude Code đã hết hạn. Bấm nút Terminal để mở interactive CLI rồi chạy /login.".into());
    }
    if t.contains("issue with the selected model") || (t.contains("model") && t.contains("may not exist")) {
        return Some("Model đã chọn không khả dụng trên tài khoản hiện tại — hãy đổi model khác.".into());
    }
    None
}

fn content_items(j: &Value) -> Vec<Value> {
    j.get("message").and_then(|m| m.a("content")).cloned().unwrap_or_default()
}

impl Adapter for Claude {
    fn provider(&self) -> ProviderId {
        ProviderId::Claude
    }

    fn build_headless(&self, i: &BuildInput) -> CommandSpec {
        let perm = match i.mode.as_str() {
            "plan" => "plan",
            "full" => "bypassPermissions",
            _ => "acceptEdits",
        };
        let mut args: Vec<String> =
            ["-p", "--output-format", "stream-json", "--verbose", "--permission-mode", perm].iter().map(|s| s.to_string()).collect();
        if !i.model.is_empty() {
            args.extend(["--model".into(), i.model.clone()]);
        }
        if let Some(sid) = &i.provider_session_id {
            args.extend(["--resume".into(), sid.clone()]);
        }
        for d in &i.extra_dirs {
            args.extend(["--add-dir".into(), d.clone()]);
        }
        let unset_env = if i.claude_auth_mode == "account" {
            CLAUDE_ENV_VARS.iter().map(|s| s.to_string()).collect()
        } else if env_key_rejected() {
            vec!["ANTHROPIC_API_KEY".into()]
        } else {
            vec![]
        };
        CommandSpec { args, stdin: i.prompt.clone(), unset_env }
    }

    fn interactive_args(&self, session_id: Option<&str>, model: &str) -> Vec<String> {
        let mut a = Vec::new();
        if !model.is_empty() {
            a.extend(["--model".into(), model.into()]);
        }
        if let Some(s) = session_id {
            a.extend(["--resume".into(), s.into()]);
        }
        a
    }

    fn parse_line(&self, line: &str, st: &mut StreamState) -> Vec<AgentEvent> {
        let j = match json_or_text(line) {
            Ok(j) => j,
            Err(e) => return e,
        };
        let mut ev = Vec::new();
        match j.s("type").unwrap_or("") {
            "system" if j.s("subtype") == Some("init") && j.s("session_id").is_some() => {
                ev.push(AgentEvent::SessionInit {
                    provider_session_id: j.s("session_id").unwrap().into(),
                    model: j.s("model").map(String::from),
                    tools: j.a("tools").map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()),
                });
            }
            "assistant" => {
                // Every API call reports its own usage; the last one is what the context holds now.
                if let Some(u) = j.get("message").and_then(|m| m.get("usage")).filter(|u| u.is_object()) {
                    let sum = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens", "output_tokens"].iter().map(|k| u.u(k).unwrap_or(0)).sum::<u64>();
                    if sum > 0 {
                        st.last_context_tokens = Some(sum);
                    }
                }
                for c in content_items(&j) {
                    match c.s("type") {
                        // Redacted thinking has an empty body; it carries nothing to show.
                        Some("thinking") if c.s("thinking").is_some_and(|t| !t.trim().is_empty()) => ev.push(AgentEvent::thinking(c.s("thinking").unwrap())),
                        Some("text") if c.s("text").is_some() => ev.push(AgentEvent::text(c.s("text").unwrap())),
                        Some("tool_use") => {
                            let name = js_string(c.get("name"), "tool");
                            let call_id = match c.get("id") {
                                Some(v) if !v.is_null() => js_string(Some(v), ""),
                                _ => st.next_id(&name),
                            };
                            let input = c.get("input").cloned().filter(|v| v.is_object()).unwrap_or_else(|| Value::Object(Default::default()));
                            let cat = classify_tool(&name);
                            st.active_tool_calls.insert(call_id.clone(), (name.clone(), cat.into()));
                            let maybe_questions = extract_questions_from_tool_input(&name, &input);
                            ev.push(AgentEvent::tool_start(call_id, name, cat, summarize_input(&input, None), input));
                            if let Some(questions) = maybe_questions {
                                ev.push(AgentEvent::QuestionAsked { questions });
                            }
                        }
                        _ => {}
                    }
                }
            }
            "user" => {
                for c in content_items(&j) {
                    if c.s("type") != Some("tool_result") {
                        continue;
                    }
                    let out = match c.get("content") {
                        Some(Value::String(s)) => s.clone(),
                        Some(Value::Array(a)) => a.iter().map(|x| x.s("text").unwrap_or("").to_string()).collect::<Vec<_>>().join("\n"),
                        _ => String::new(),
                    };
                    let is_err = c.get("is_error").map(truthy).unwrap_or(false);
                    ev.push(AgentEvent::tool_result(js_string(c.get("tool_use_id"), ""), !is_err, take(&out, 2000)));
                }
            }
            "result" => {
                if let Some(sid) = j.s("session_id") {
                    ev.push(AgentEvent::init(sid));
                }
                let subtype_err = j.get("subtype").map(|s| s.as_str() != Some("success")).unwrap_or(false);
                let is_error = j.get("is_error").map(truthy).unwrap_or(false) || subtype_err;
                let usage = j.get("usage").cloned().unwrap_or(Value::Null);
                let denials = j.a("permission_denials").map(|a| a.iter().filter(|x| truthy(x)).count() as u32).unwrap_or(0);
                let result_text = j.s("result").unwrap_or("").to_string();
                let hint = if is_error { error_hint(&result_text) } else { None };
                let (inp, cc, cr) = (usage.u("input_tokens").unwrap_or(0), usage.u("cache_creation_input_tokens").unwrap_or(0), usage.u("cache_read_input_tokens").unwrap_or(0));
                let total = inp + cc + cr;
                ev.push(AgentEvent::TurnComplete {
                    duration_ms: j.u("duration_ms").unwrap_or(0),
                    input_tokens: (total > 0).then_some(total),
                    output_tokens: usage.u("output_tokens"),
                    cache_read_tokens: (cr > 0).then_some(cr),
                    cost_usd: j.f("total_cost_usd"),
                    session_cost_usd: j.f("total_cost_usd"),
                    is_error,
                    error_hint: hint.or_else(|| (is_error && !result_text.is_empty()).then(|| result_text.clone())),
                    permission_denials: Some(denials),
                    context_tokens: st.last_context_tokens,
                });
            }
            _ => {}
        }
        ev
    }

    fn format_process_error(&self, code: i32, stderr: &str) -> ProcessError {
        let clean = last_lines(stderr, 10);
        ProcessError {
            message: format!("Claude Code thoát mã {code}{}", if clean.is_empty() { String::new() } else { format!(":\n{clean}") }),
            hint: error_hint(&clean),
        }
    }
}

pub(crate) fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_command() {
        let spec = Claude.build_headless(&BuildInput {
            mode: "edit".into(),
            model: "opus".into(),
            provider_session_id: Some("s1".into()),
            prompt: "hi".into(),
            extra_dirs: vec!["C:/x".into()],
            claude_auth_mode: "account".into(),
            ..Default::default()
        });
        assert_eq!(
            spec.args,
            vec!["-p", "--output-format", "stream-json", "--verbose", "--permission-mode", "acceptEdits", "--model", "opus", "--resume", "s1", "--add-dir", "C:/x"]
        );
        assert_eq!(spec.stdin, "hi");
        assert_eq!(spec.unset_env.len(), 3);
    }

    #[test]
    fn parses_stream() {
        let mut st = StreamState::default();
        let init = Claude.parse_line(r#"{"type":"system","subtype":"init","session_id":"abc","model":"opus"}"#, &mut st);
        assert!(matches!(&init[0], AgentEvent::SessionInit { provider_session_id, .. } if provider_session_id == "abc"));
        let a = Claude.parse_line(
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Hi"},{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"a.ts"}}]}}"#,
            &mut st,
        );
        assert_eq!(a.len(), 2);
        assert!(matches!(&a[1], AgentEvent::ToolStart { category, summary, .. } if category == "read" && summary == "a.ts"));
        let u = Claude.parse_line(r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":[{"text":"ok"}]}]}}"#, &mut st);
        assert_eq!(u[0], AgentEvent::tool_result("t1", true, "ok"));
        let r = Claude.parse_line(
            r#"{"type":"result","subtype":"success","session_id":"abc","duration_ms":1200,"total_cost_usd":0.01,"usage":{"input_tokens":10,"cache_read_input_tokens":5,"output_tokens":7}}"#,
            &mut st,
        );
        match &r[1] {
            AgentEvent::TurnComplete { input_tokens, output_tokens, cache_read_tokens, is_error, .. } => {
                assert_eq!((*input_tokens, *output_tokens, *cache_read_tokens, *is_error), (Some(15), Some(7), Some(5), false));
            }
            e => panic!("{e:?}"),
        }
        assert_eq!(Claude.parse_line("plain text", &mut st), vec![AgentEvent::text("plain text\n")]);

        // Context = last call's usage, not the turn total (3 calls of ~30k would read as 90k).
        let mut st = StreamState::default();
        for n in [30_000, 31_000, 32_000] {
            Claude.parse_line(&format!(r#"{{"type":"assistant","message":{{"usage":{{"input_tokens":3,"cache_read_input_tokens":{n},"output_tokens":50}},"content":[]}}}}"#), &mut st);
        }
        let r = Claude.parse_line(r#"{"type":"result","subtype":"success","usage":{"input_tokens":9,"cache_read_input_tokens":93000,"output_tokens":150}}"#, &mut st);
        assert!(matches!(r.last(), Some(AgentEvent::TurnComplete { input_tokens: Some(93_009), context_tokens: Some(32_053), .. })), "{r:?}");
        assert!(Claude.parse_line("{broken", &mut st).is_empty());
    }

    #[test]
    fn error_hints() {
        assert!(error_hint("Invalid API key · Fix external API key").unwrap().contains("ANTHROPIC_API_KEY"));
        assert!(error_hint("Failed to authenticate: this login reached its time limit. Run `claude auth login` to sign in again").unwrap().contains("/login"));
        assert!(error_hint("all good").is_none());
    }
}
