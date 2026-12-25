use serde_json::Value;

use super::{classify_tool, extract_questions_from_tool_input, json_or_text, last_lines, summarize_input, Adapter, BuildInput, CommandSpec, ProcessError, StreamState};
use crate::events::{js_string, take, AgentEvent, JsonExt};
use crate::providers::ProviderId;

pub struct Agy;

fn has_effort_suffix(model: &str) -> bool {
    let m = model.trim().to_lowercase();
    ["-low", "-medium", "-high", "-xhigh", "-max"].iter().any(|s| m.ends_with(s))
}

impl Adapter for Agy {
    fn provider(&self) -> ProviderId {
        ProviderId::Agy
    }

    fn build_headless(&self, i: &BuildInput) -> CommandSpec {
        let mut a: Vec<String> = ["--input-format", "stream-json", "--output-format", "stream-json"].iter().map(|s| s.to_string()).collect();
        match i.mode.as_str() {
            "plan" => a.extend(["--mode".into(), "plan".into()]),
            "edit" => a.extend(["--mode".into(), "accept-edits".into()]),
            _ => a.push("--dangerously-skip-permissions".into()),
        }
        if !i.model.trim().is_empty() {
            a.extend(["--model".into(), i.model.trim().into()]);
        }
        // Models already carrying an effort suffix conflict with --effort.
        if !i.effort.is_empty() && !has_effort_suffix(&i.model) {
            a.extend(["--effort".into(), i.effort.clone()]);
        }
        if let Some(s) = &i.provider_session_id {
            a.extend(["--conversation".into(), s.clone()]);
        }
        for d in &i.extra_dirs {
            a.extend(["--add-dir".into(), d.clone()]);
        }
        let user = serde_json::json!({ "event": "user", "message": { "content": i.prompt } });
        CommandSpec { args: a, stdin: format!("{user}\n"), unset_env: vec![] }
    }

    fn interactive_args(&self, session_id: Option<&str>, model: &str) -> Vec<String> {
        let mut a = Vec::new();
        if !model.trim().is_empty() {
            a.extend(["--model".into(), model.trim().into()]);
        }
        if let Some(s) = session_id {
            a.extend(["--conversation".into(), s.into()]);
        }
        a
    }

    fn parse_line(&self, line: &str, st: &mut StreamState) -> Vec<AgentEvent> {
        let j = match json_or_text(line) {
            Ok(j) => j,
            Err(e) => return e,
        };
        let mut ev = Vec::new();
        match j.s("event").unwrap_or("") {
            "init" => {
                let conv = j.s("conversation_id").unwrap_or("");
                let init = j.get("init").cloned().unwrap_or(Value::Null);
                if !conv.is_empty() {
                    ev.push(AgentEvent::SessionInit {
                        provider_session_id: conv.into(),
                        model: init.s("model").map(String::from),
                        tools: init.a("tools").map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()),
                    });
                }
            }
            "step_update" => {
                let Some(su) = j.get("step_update").filter(|v| v.is_object()) else { return ev };
                let step_type = su.s("step_type").unwrap_or("");
                let state = su.s("state").unwrap_or("");
                let delta = su.s("text_delta").filter(|t| !t.is_empty());
                if step_type == "agent_response" {
                    if let Some(u) = su.get("usage").filter(|u| u.is_object()) {
                        let tot = u.u("total_tokens").filter(|&t| t > 0).unwrap_or_else(|| {
                            ["input_tokens", "cache_read_tokens", "output_tokens"].iter().map(|k| u.u(k).unwrap_or(0)).sum()
                        });
                        if tot > 0 {
                            st.last_context_tokens = Some(tot);
                        }
                    }
                    if let Some(t) = delta {
                        if state == "ACTIVE" {
                            st.seen_text_delta = true;
                            ev.push(AgentEvent::text(t));
                        } else if state == "DONE" && !st.seen_text_delta {
                            // Mark seen so the final result does not repeat short replies.
                            st.seen_text_delta = true;
                            ev.push(AgentEvent::text(t));
                        }
                        return ev;
                    }
                }
                if step_type == "thinking" {
                    if let Some(t) = delta {
                        ev.push(AgentEvent::thinking(t));
                        return ev;
                    }
                }
                if step_type == "tool" {
                    let info = su.get("tool_info").cloned().unwrap_or(Value::Null);
                    let name = js_string(info.get("name").or_else(|| su.get("tool_name")), "tool");
                    let idx = js_string(su.get("step_index"), "0");
                    let call_id = format!("agy-step-{idx}-{name}");
                    let params = info.get("parameters").cloned().filter(|v| v.is_object()).unwrap_or_else(|| serde_json::json!({}));
                    if !st.active_tool_calls.contains_key(&call_id) {
                        let cat = classify_tool(&name);
                        st.active_tool_calls.insert(call_id.clone(), (name.clone(), cat.into()));
                        let maybe_questions = extract_questions_from_tool_input(&name, &params);
                        ev.push(AgentEvent::tool_start(call_id.clone(), name, cat, summarize_input(&params, None), params));
                        if let Some(questions) = maybe_questions {
                            ev.push(AgentEvent::QuestionAsked { questions });
                        }
                    }
                    if matches!(state, "DONE" | "ERROR") {
                        let err = info.get("error").filter(|e| !e.is_null());
                        let output = match err {
                            Some(e) if e.s("message").is_some() => e.s("message").unwrap().to_string(),
                            _ => info.s("output").unwrap_or("").to_string(),
                        };
                        ev.push(AgentEvent::tool_result(call_id, state != "ERROR" && err.is_none(), take(&output, 2000)));
                        if let Some(subs) = su.pointer("/subagent_info/subagents").and_then(Value::as_array) {
                            for sub in subs {
                                let cid = format!("agy-sub-{}", js_string(sub.get("conversation_id"), &idx));
                                let role = js_string(sub.get("role").or_else(|| sub.get("type_name")), "agent");
                                ev.push(AgentEvent::tool_start(cid, format!("subagent · {role}"), "agent", js_string(sub.get("type_name"), ""), sub.clone()));
                            }
                        }
                    }
                }
            }
            "result" => {
                let Some(res) = j.get("result").filter(|v| v.is_object()) else { return ev };
                if let Some(c) = res.s("conversation_id").filter(|c| !c.is_empty()) {
                    ev.push(AgentEvent::init(c));
                }
                let is_error = res.s("status").unwrap_or("SUCCESS") != "SUCCESS";
                let usage = res.get("usage").cloned().unwrap_or(Value::Null);
                let denied_names: Vec<String> = res
                    .a("denied_actions")
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|item| item.s("display_name").or_else(|| item.s("action")).map(|s| s.trim().to_string()))
                            .filter(|s| !s.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                let denials = denied_names.len() as u32;
                let resp = res.s("response").unwrap_or("");
                if !st.seen_text_delta && !resp.is_empty() {
                    ev.push(AgentEvent::text(resp));
                }
                if denials > 0 && !st.seen_text_delta && resp.trim().is_empty() {
                    ev.push(AgentEvent::Error {
                        message: format!("Antigravity CLI tạm dừng vì bị chặn quyền: {}.", denied_names.join(", ")),
                        hint: Some("Chuyển quyền sang \"Tự động toàn quyền\" để cho phép chạy lệnh terminal, hoặc bật allow-rule trong cấu hình agy.".into()),
                    });
                }
                ev.push(AgentEvent::TurnComplete {
                    duration_ms: res.f("duration_seconds").map(|s| (s * 1000.0).round() as u64).unwrap_or(0),
                    input_tokens: usage.u("input_tokens"),
                    output_tokens: usage.u("output_tokens"),
                    cache_read_tokens: usage.u("cache_read_tokens"),
                    cost_usd: None,
                    session_cost_usd: None,
                    is_error,
                    error_hint: res.s("error").map(String::from),
                    permission_denials: (denials > 0).then_some(denials),
                    context_tokens: st.last_context_tokens,
                });
                st.seen_text_delta = false;
                st.last_context_tokens = None;
            }
            _ => {}
        }
        ev
    }

    fn format_process_error(&self, code: i32, stderr: &str) -> ProcessError {
        let clean = last_lines(stderr, 12);
        let low = stderr.to_lowercase();
        let hint = (low.contains("authentication required") || low.contains("not logged in") || low.contains("authenticate"))
            .then(|| "Antigravity CLI chưa đăng nhập — mở Terminal nhúng chạy `agy` một lần để xác thực.".to_string());
        ProcessError {
            message: format!("Antigravity CLI (agy) thoát mã {code}{}", if clean.is_empty() { String::new() } else { format!(":\n{clean}") }),
            hint,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_respects_effort_suffix() {
        let base = BuildInput { mode: "edit".into(), effort: "high".into(), prompt: "x".into(), ..Default::default() };
        let a = Agy.build_headless(&BuildInput { model: "gemini-4-neon-high".into(), ..base.clone() });
        assert!(!a.args.contains(&"--effort".to_string()));
        let b = Agy.build_headless(&BuildInput { model: "gemini-pro".into(), ..base });
        assert!(b.args.windows(2).any(|w| w == ["--effort", "high"]));
        assert_eq!(b.stdin, "{\"event\":\"user\",\"message\":{\"content\":\"x\"}}\n");
    }

    #[test]
    fn stream_dedupes_final_response() {
        let mut st = StreamState::default();
        let a = Agy.parse_line(r#"{"event":"step_update","step_update":{"step_type":"agent_response","state":"ACTIVE","text_delta":"Hello"}}"#, &mut st);
        assert_eq!(a, vec![AgentEvent::text("Hello")]);
        let r = Agy.parse_line(r#"{"event":"result","result":{"status":"SUCCESS","response":"Hello","duration_seconds":1.5}}"#, &mut st);
        assert_eq!(r.len(), 1, "response must not repeat");
        assert!(matches!(&r[0], AgentEvent::TurnComplete { duration_ms: 1500, .. }));
        let t1 = Agy.parse_line(r#"{"event":"step_update","step_update":{"step_type":"tool","state":"ACTIVE","step_index":2,"tool_info":{"name":"run_command","parameters":{"CommandLine":"ls"}}}}"#, &mut st);
        assert_eq!(t1.len(), 1);
        let t2 = Agy.parse_line(r#"{"event":"step_update","step_update":{"step_type":"tool","state":"DONE","step_index":2,"tool_info":{"name":"run_command","output":"ok"}}}"#, &mut st);
        assert_eq!(t2, vec![AgentEvent::tool_result("agy-step-2-run_command", true, "ok")]);
    }

    #[test]
    fn tool_error_and_denied_actions_emit_events() {
        let mut st = StreamState::default();
        let start = Agy.parse_line(
            r#"{"event":"step_update","step_update":{"step_type":"tool","state":"ACTIVE","step_index":3,"tool_info":{"name":"run_command","parameters":{"CommandLine":"npm test"}}}}"#,
            &mut st,
        );
        assert_eq!(start.len(), 1);
        let err = Agy.parse_line(
            r#"{"event":"step_update","step_update":{"step_type":"tool","state":"ERROR","step_index":3,"tool_info":{"name":"run_command","error":{"type":"TOOL_ERROR","message":"permission denied"}}}}"#,
            &mut st,
        );
        assert_eq!(err, vec![AgentEvent::tool_result("agy-step-3-run_command", false, "permission denied")]);
        let res = Agy.parse_line(
            r#"{"event":"result","result":{"status":"SUCCESS","response":"","duration_seconds":2.0,"denied_actions":[{"action":"command","display_name":"Bash"}]}}"#,
            &mut st,
        );
        assert_eq!(res.len(), 2);
        assert!(matches!(&res[0], AgentEvent::Error { message, hint: Some(_) } if message.contains("Bash")));
        assert!(matches!(&res[1], AgentEvent::TurnComplete { permission_denials: Some(1), .. }));
    }
}
