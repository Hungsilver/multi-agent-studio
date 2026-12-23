//! Provider quota / rate-limit status: Claude via its OAuth usage endpoint
//! (the user's own login), Codex from the newest rollout logs, AGY estimated
//! from local token counts.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, TimeZone, Utc};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde::Serialize;
use serde_json::Value;

use crate::providers::ProviderId;
use crate::store::Store;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LocalStats {
    pub today_turns: i64,
    pub today_tokens: i64,
    pub week_turns: i64,
    pub week_tokens: i64,
    pub week_cost_usd: f64,
    pub five_hour_turns: i64,
    pub five_hour_tokens: i64,
    pub five_hour_resets_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaWindow {
    pub label: String,
    pub used_percent: f64,
    pub resets_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_minutes: Option<i64>,
    pub severity: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaStatus {
    pub provider: ProviderId,
    pub available: bool,
    pub plan_label: Option<String>,
    pub source: &'static str,
    pub fetched_at: String,
    pub windows: Vec<QuotaWindow>,
    pub local_stats: LocalStats,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn severity(p: f64) -> &'static str {
    if p >= 90.0 {
        "critical"
    } else if p >= 75.0 {
        "warning"
    } else {
        "normal"
    }
}

fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

fn unavailable(p: ProviderId, plan: Option<String>, stats: LocalStats, at: &str, note: &str) -> QuotaStatus {
    QuotaStatus { provider: p, available: false, plan_label: plan, source: "local-db", fetched_at: at.into(), windows: vec![], local_stats: stats, note: Some(note.into()), error: None }
}

pub fn parse_claude_usage(payload: &Value, plan: Option<String>, stats: LocalStats, at: &str) -> QuotaStatus {
    let mut windows = Vec::new();
    for (key, label, mins) in [
        ("five_hour", "Cửa sổ 5 giờ", 300),
        ("seven_day", "Giới hạn 7 ngày", 10080),
        ("seven_day_sonnet", "7 ngày (Sonnet)", 10080),
        ("seven_day_opus", "7 ngày (Opus)", 10080),
    ] {
        let Some(u) = payload.get(key).and_then(|o| o.get("utilization")).and_then(Value::as_f64) else { continue };
        let pct = r1(u);
        windows.push(QuotaWindow {
            label: label.into(),
            used_percent: pct,
            resets_at: payload[key].get("resets_at").and_then(Value::as_str).map(String::from),
            window_minutes: Some(mins),
            severity: severity(pct),
        });
    }
    let extra = payload.get("extra_usage");
    let note = extra.filter(|e| e.get("is_enabled").and_then(Value::as_bool) == Some(true)).map(|e| {
        let used = e.get("used_credits").and_then(Value::as_f64).map(|c| format!(" · Đã dùng ${c}")).unwrap_or_default();
        format!("Extra usage đang bật{used}")
    });
    QuotaStatus {
        provider: ProviderId::Claude,
        available: true,
        plan_label: plan,
        source: if windows.is_empty() { "local-db" } else { "live-api" },
        fetched_at: at.into(),
        windows,
        local_stats: stats,
        note,
        error: None,
    }
}

fn window_label(mins: Option<f64>, fallback: &str) -> String {
    match mins {
        Some(m) if m.is_finite() && m > 0.0 => {
            if m <= 360.0 {
                format!("Cửa sổ {} giờ", ((m / 60.0).round() as i64).max(1))
            } else if m == 10080.0 {
                "Giới hạn 7 ngày".into()
            } else if m >= 40000.0 {
                "Hạn mức tháng (30 ngày)".into()
            } else {
                format!("Cửa sổ {} giờ", (m / 60.0).round() as i64)
            }
        }
        _ => fallback.into(),
    }
}

pub fn parse_codex_rate_limits(rl: &Value, stats: LocalStats, at: &str) -> QuotaStatus {
    let mut windows = Vec::new();
    for (k, fallback) in [("primary", "Cửa sổ chính"), ("secondary", "Cửa sổ phụ")] {
        let Some(w) = rl.get(k).filter(|w| w.is_object()) else { continue };
        let Some(u) = w.get("used_percent").and_then(Value::as_f64) else { continue };
        let mins = w.get("window_minutes").and_then(Value::as_f64);
        let pct = r1(u);
        windows.push(QuotaWindow {
            label: window_label(mins, fallback),
            used_percent: pct,
            resets_at: w.get("resets_at").and_then(Value::as_f64).and_then(|s| Utc.timestamp_opt(s as i64, 0).single()).map(|d| d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()),
            window_minutes: mins.map(|m| m as i64),
            severity: severity(pct),
        });
    }
    let plan_raw = rl.get("plan_type").and_then(Value::as_str).unwrap_or("");
    let plan = if plan_raw.is_empty() {
        "OpenAI Codex".to_string()
    } else {
        match plan_raw.to_lowercase().as_str() {
            "free" => "ChatGPT Free".into(),
            "plus" => "ChatGPT Plus".into(),
            "pro" => "ChatGPT Pro".into(),
            "team" => "ChatGPT Team".into(),
            "enterprise" => "ChatGPT Enterprise".into(),
            _ => format!("Codex ({plan_raw})"),
        }
    };
    let credits = rl.get("credits");
    let note = match credits {
        Some(c) if c.get("unlimited").and_then(Value::as_bool) == Some(true) => Some("Gói không giới hạn credits.".to_string()),
        Some(c) if c.get("has_credits").and_then(Value::as_bool) == Some(true) && !c.get("balance").map(Value::is_null).unwrap_or(true) => {
            Some(format!("Credits còn lại: {}", crate::events::js_string(c.get("balance"), "")))
        }
        _ => None,
    };
    QuotaStatus {
        provider: ProviderId::Codex,
        available: true,
        plan_label: Some(plan),
        source: if windows.is_empty() { "local-db" } else { "local-session" },
        fetched_at: at.into(),
        windows,
        local_stats: stats,
        note,
        error: None,
    }
}

pub(crate) fn read_tail(p: &Path, max: u64) -> Option<String> {
    let mut f = std::fs::File::open(p).ok()?;
    let len = f.metadata().ok()?.len();
    if len > max {
        f.seek(SeekFrom::Start(len - max)).ok()?;
    }
    let mut b = Vec::new();
    f.read_to_end(&mut b).ok()?;
    Some(String::from_utf8_lossy(&b).into_owned())
}

pub(crate) fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default()
}

async fn claude_quota(stats: LocalStats, at: &str) -> QuotaStatus {
    let cred = home().join(".claude").join(".credentials.json");
    let Ok(raw) = std::fs::read_to_string(&cred) else {
        return unavailable(ProviderId::Claude, None, stats, at, "Chưa đăng nhập Claude OAuth (/login). Đang hiển thị số liệu sử dụng nội bộ.");
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return unavailable(ProviderId::Claude, None, stats, at, "Không đọc được ~/.claude/.credentials.json.");
    };
    let o = v.get("claudeAiOauth").cloned().unwrap_or(Value::Null);
    let s = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let (token, sub, tier) = (s("accessToken"), s("subscriptionType"), s("rateLimitTier"));
    let plan = if !sub.is_empty() {
        match sub.to_lowercase().as_str() {
            "team" => "Claude Team".into(),
            "pro" => "Claude Pro".into(),
            "max" => "Claude Max".into(),
            "enterprise" => "Claude Enterprise".into(),
            "free" => "Claude Free".into(),
            _ => format!("Claude ({sub})"),
        }
    } else if !tier.is_empty() {
        tier
    } else {
        "Claude OAuth".into()
    };
    if token.is_empty() {
        return unavailable(ProviderId::Claude, Some(plan), stats, at, "Thiếu access token OAuth của Claude. Hãy chạy `claude /login`.");
    }
    let client = match reqwest::Client::builder().timeout(Duration::from_secs(6)).build() {
        Ok(c) => c,
        Err(e) => {
            let mut s = unavailable(ProviderId::Claude, Some(plan), stats, at, "Không kết nối được API hạn mức Anthropic. Đang hiển thị số liệu nội bộ.");
            s.error = Some(e.to_string());
            return s;
        }
    };
    let res = client
        .get("https://api.anthropic.com/api/oauth/usage")
        .bearer_auth(token)
        .header("anthropic-beta", "oauth-2025-04-20")
        .header("User-Agent", "claude-code/2.1")
        .send()
        .await;
    match res {
        Ok(r) if r.status().is_success() => match r.json::<Value>().await {
            Ok(v) => parse_claude_usage(&v, Some(plan), stats, at),
            Err(e) => {
                let mut s = unavailable(ProviderId::Claude, Some(plan), stats, at, "Phản hồi hạn mức không hợp lệ.");
                s.error = Some(e.to_string());
                s
            }
        },
        Ok(r) => {
            let code = r.status().as_u16();
            let mut s = unavailable(
                ProviderId::Claude,
                Some(plan),
                stats,
                at,
                &format!("Không lấy được hạn mức trực tuyến (HTTP {code}). Hãy mở lại Claude CLI để làm mới phiên đăng nhập."),
            );
            s.error = Some(format!("HTTP {code}"));
            s
        }
        Err(e) => {
            let mut s = unavailable(ProviderId::Claude, Some(plan), stats, at, "Không kết nối được API hạn mức Anthropic. Đang hiển thị số liệu nội bộ.");
            s.error = Some(e.to_string());
            s
        }
    }
}

pub(crate) fn newest_rollouts(root: &Path, max: usize) -> Vec<PathBuf> {
    let mut files: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && depth < 4 {
                stack.push((p, depth + 1));
            } else if p.extension().map(|x| x == "jsonl").unwrap_or(false) {
                if let Ok(m) = e.metadata().and_then(|m| m.modified()) {
                    files.push((p, m));
                }
            }
        }
    }
    files.sort_by_key(|a| std::cmp::Reverse(a.1));
    files.into_iter().take(max).map(|f| f.0).collect()
}

fn codex_quota(stats: LocalStats, at: &str) -> QuotaStatus {
    let ch = home().join(".codex");
    for f in newest_rollouts(&ch.join("sessions"), 6) {
        let Some(tail) = read_tail(&f, 160_000) else { continue };
        for line in tail.lines().rev().filter(|l| l.contains("\"rate_limits\"")) {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                if let Some(rl) = v.pointer("/payload/rate_limits").filter(|x| x.is_object()) {
                    return parse_codex_rate_limits(rl, stats, at);
                }
            }
        }
    }
    let plan = std::fs::read_to_string(ch.join("auth.json"))
        .ok()
        .and_then(|r| serde_json::from_str::<Value>(&r).ok())
        .and_then(|v| v.get("auth_mode").and_then(Value::as_str).map(|m| format!("Codex ({m})")));
    unavailable(ProviderId::Codex, plan, stats, at, "Chưa có dữ liệu rate_limits trong phiên Codex gần đây. Hãy chạy ít nhất 1 lượt Codex để cập nhật hạn mức.")
}

fn cap_compact(cap: i64) -> String {
    if cap >= 1_000_000 {
        if cap % 1_000_000 == 0 {
            format!("{}M", cap / 1_000_000)
        } else {
            format!("{:.1}M", cap as f64 / 1_000_000.0)
        }
    } else {
        format!("{}K", (cap as f64 / 1000.0).round() as i64)
    }
}

static AGY_AUTH: Lazy<Regex> = Lazy::new(|| Regex::new(r"applyAuthResult:\s*email=([^,\s]+),\s*authMethod=([^,\r\n]+)").unwrap());

pub fn agy_quota(stats: LocalStats, at: &str, cap: f64, log: &Path) -> QuotaStatus {
    let mut plan = "Antigravity CLI".to_string();
    if let Some(tail) = read_tail(log, 96_000) {
        if let Some(c) = AGY_AUTH.captures_iter(&tail).last() {
            let method = if &c[2] == "consumer" { "Consumer".to_string() } else { c[2].to_string() };
            plan = format!("Antigravity {method} · {}", &c[1]);
        }
    }
    let cap5 = (cap.round() as i64).max(100_000);
    let cap7 = cap5 * 5;
    let tokens5 = stats.five_hour_tokens;
    let pct5 = r1((tokens5 as f64 / cap5 as f64) * 100.0).min(100.0);
    let pct7 = r1((stats.week_tokens as f64 / cap7 as f64) * 100.0).min(100.0);
    let windows = vec![
        QuotaWindow {
            label: format!("Cửa sổ 5 giờ ({} token)", cap_compact(cap5)),
            used_percent: pct5,
            resets_at: if tokens5 > 0 { stats.five_hour_resets_at.clone() } else { None },
            window_minutes: Some(300),
            severity: severity(pct5),
        },
        QuotaWindow { label: format!("Giới hạn 7 ngày ({} token)", cap_compact(cap7)), used_percent: pct7, resets_at: None, window_minutes: Some(10080), severity: severity(pct7) },
    ];
    QuotaStatus {
        provider: ProviderId::Agy,
        available: true,
        plan_label: Some(plan),
        source: "local-db",
        fetched_at: at.into(),
        windows,
        local_stats: stats,
        note: Some(format!(
            "AGY CLI chưa xuất % trực tiếp; thanh % tính theo token thực tế trong app so với ngưỡng tham chiếu ({}/5g · {}/7n).",
            cap_compact(cap5),
            cap_compact(cap7)
        )),
        error: None,
    }
}

fn iso(d: DateTime<Utc>) -> String {
    d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

pub async fn local_stats(store: &Store) -> mas_core::Result<std::collections::HashMap<ProviderId, LocalStats>> {
    let now = Utc::now();
    let today = Local::now().date_naive().and_hms_opt(0, 0, 0).and_then(|d| Local.from_local_datetime(&d).single()).map(|d| d.with_timezone(&Utc)).unwrap_or(now);
    let (week, today_s, five) = (
        store.window_stats(iso(now - chrono::Duration::days(7))).await?,
        store.window_stats(iso(today)).await?,
        store.window_stats(iso(now - chrono::Duration::hours(5))).await?,
    );
    let mut out = std::collections::HashMap::new();
    for p in crate::providers::ALL {
        let mut s = LocalStats::default();
        if let Some(w) = week.get(&p) {
            s.week_turns = w.0;
            s.week_tokens = w.1;
            s.week_cost_usd = w.2;
        }
        if let Some(t) = today_s.get(&p) {
            s.today_turns = t.0;
            s.today_tokens = t.1;
        }
        if let Some(f) = five.get(&p) {
            s.five_hour_turns = f.0;
            s.five_hour_tokens = f.1;
            s.five_hour_resets_at = f.3.as_ref().and_then(|o| DateTime::parse_from_rfc3339(o).ok()).map(|d| iso(d.with_timezone(&Utc) + chrono::Duration::hours(5)));
        }
        out.insert(p, s);
    }
    Ok(out)
}

type QuotaCache = Option<(Instant, i64, Vec<QuotaStatus>)>;
static CACHE: Lazy<Mutex<QuotaCache>> = Lazy::new(Mutex::default);

pub async fn provider_quotas(store: &Store, force: bool, cap: Option<f64>) -> mas_core::Result<Vec<QuotaStatus>> {
    let cap = cap.unwrap_or(1_000_000.0).round().max(100_000.0);
    if !force {
        if let Some((t, c, d)) = CACHE.lock().clone() {
            if c == cap as i64 && t.elapsed() < Duration::from_secs(60) {
                return Ok(d);
            }
        }
    }
    let at = mas_core::now_iso();
    let mut stats = local_stats(store).await?;
    let take = |p: ProviderId, s: &mut std::collections::HashMap<ProviderId, LocalStats>| s.remove(&p).unwrap_or_default();
    let (cs, xs, ags) = (take(ProviderId::Claude, &mut stats), take(ProviderId::Codex, &mut stats), take(ProviderId::Agy, &mut stats));
    let claude = claude_quota(cs, &at).await;
    let codex = tokio::task::spawn_blocking({
        let at = at.clone();
        move || codex_quota(xs, &at)
    })
    .await?;
    let agy = agy_quota(ags, &at, cap, &home().join(".gemini").join("antigravity-cli").join("cli.log"));
    let now = Utc::now();
    let out: Vec<QuotaStatus> = [claude, codex, agy].into_iter().map(|q| expire_past_windows(q, now)).collect();
    *CACHE.lock() = Some((Instant::now(), cap as i64, out.clone()));
    Ok(out)
}

/// A snapshot read from a CLI's session log can be days old. A window whose reset
/// time has passed has been refilled since, so its old percentage is not shown.
fn expire_past_windows(mut q: QuotaStatus, now: DateTime<Utc>) -> QuotaStatus {
    let mut stale = false;
    for w in &mut q.windows {
        let passed = w.resets_at.as_deref().and_then(|r| DateTime::parse_from_rfc3339(r).ok()).is_some_and(|r| r.with_timezone(&Utc) <= now);
        if passed {
            w.used_percent = 0.0;
            w.resets_at = None;
            w.severity = severity(0.0);
            stale = true;
        }
    }
    if stale {
        let msg = "Số liệu hạn mức đọc từ lần chạy CLI trước; cửa sổ đã qua mốc reset nên hiện 0%. Chạy CLI để cập nhật.";
        q.note = Some(match q.note.take() {
            Some(n) => format!("{n} {msg}"),
            None => msg.into(),
        });
    }
    q
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_past_their_reset_are_not_shown_as_used() {
        let v = serde_json::json!({"primary": {"used_percent": 20.0, "window_minutes": 300, "resets_at": 1_000}, "secondary": {"used_percent": 83.0, "window_minutes": 10080, "resets_at": 4_102_444_800i64}});
        let q = expire_past_windows(parse_codex_rate_limits(&v, LocalStats::default(), "now"), Utc::now());
        assert_eq!((q.windows[0].used_percent, q.windows[0].resets_at.is_none()), (0.0, true));
        assert_eq!(q.windows[1].used_percent, 83.0, "future reset untouched");
        assert!(q.note.unwrap().contains("mốc reset"));
    }

    #[test]
    fn parses_claude_payload() {
        let v = serde_json::json!({"five_hour": {"utilization": 91.26, "resets_at": "2026-01-01T00:00:00Z"}, "seven_day": {"utilization": 10}, "extra_usage": {"is_enabled": true, "used_credits": 3}});
        let s = parse_claude_usage(&v, Some("Claude Max".into()), LocalStats::default(), "now");
        assert_eq!(s.windows.len(), 2);
        assert_eq!(s.windows[0].used_percent, 91.3);
        assert_eq!(s.windows[0].severity, "critical");
        assert_eq!(s.source, "live-api");
        assert!(s.note.unwrap().contains("$3"));
    }

    #[test]
    fn parses_codex_limits() {
        let v = serde_json::json!({"primary": {"used_percent": 50.0, "window_minutes": 300, "resets_at": 0}, "secondary": {"used_percent": 80.0, "window_minutes": 10080}, "plan_type": "plus", "credits": {"unlimited": true}});
        let s = parse_codex_rate_limits(&v, LocalStats::default(), "now");
        assert_eq!(s.windows[0].label, "Cửa sổ 5 giờ");
        assert_eq!(s.windows[0].resets_at.as_deref(), Some("1970-01-01T00:00:00.000Z"));
        assert_eq!(s.windows[1].severity, "warning");
        assert_eq!(s.plan_label.as_deref(), Some("ChatGPT Plus"));
    }

    #[test]
    fn agy_estimate() {
        let d = tempfile::tempdir().unwrap();
        let log = d.path().join("cli.log");
        std::fs::write(&log, "applyAuthResult: email=a@b.c, authMethod=consumer\n").unwrap();
        let s = agy_quota(LocalStats { five_hour_tokens: 500_000, week_tokens: 1_000_000, ..Default::default() }, "now", 1_000_000.0, &log);
        assert_eq!(s.windows[0].used_percent, 50.0);
        assert_eq!(s.windows[1].used_percent, 20.0);
        assert!(s.windows[0].label.contains("1M"));
        assert_eq!(s.plan_label.as_deref(), Some("Antigravity Consumer · a@b.c"));
    }
}
