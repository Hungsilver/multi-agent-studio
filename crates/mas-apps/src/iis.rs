//! IIS sites: parse applicationHost.config, site states via appcmd, worker
//! PIDs via netsh, elevated start/stop, Windows event log per site.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use mas_core::{fail, Result};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Binding {
    pub protocol: String,
    pub port: u16,
    pub host: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Site {
    pub name: String,
    pub id: u32,
    pub pool: String,
    pub physical_path: String,
    pub bindings: Vec<Binding>,
    pub port: u16,
    pub url: String,
}

fn win_dir() -> PathBuf {
    PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into()))
}
pub fn config_file() -> PathBuf {
    win_dir().join(r"System32\inetsrv\config\applicationHost.config")
}
fn appcmd() -> PathBuf {
    win_dir().join(r"System32\inetsrv\appcmd.exe")
}
fn powershell() -> PathBuf {
    win_dir().join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

pub fn installed() -> bool {
    config_file().exists()
}

fn attr(tag: &str, name: &str) -> String {
    Regex::new(&format!(r#"(?i)\b{name}="([^"]*)""#)).ok().and_then(|r| r.captures(tag).map(|c| c[1].to_string())).unwrap_or_default()
}

static SITES: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<sites>(.*?)</sites>").unwrap());
static SITE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<site\b([^>]*)>(.*?)</site>").unwrap());
static DEFAULTS: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)<applicationDefaults\b([^>]*)/?\s*>").unwrap());
static ROOT_APP: Lazy<Regex> = Lazy::new(|| Regex::new(r#"(?is)<application\b([^>]*path="/"[^>]*)>(.*?)</application>"#).unwrap());
static ROOT_VDIR: Lazy<Regex> = Lazy::new(|| Regex::new(r#"(?i)<virtualDirectory\b([^>]*path="/"[^>]*)/?\s*>"#).unwrap());
static BINDING: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)<binding\b([^>]*)/?\s*>").unwrap());

pub fn parse_application_host(xml: &str) -> Vec<Site> {
    let Some(body) = SITES.captures(xml).map(|c| c[1].to_string()) else { return vec![] };
    let mut out = Vec::new();
    for m in SITE.captures_iter(&body) {
        let (attrs, inner) = (&m[1], &m[2]);
        let name = attr(attrs, "name");
        if name.is_empty() {
            continue;
        }
        let id = attr(attrs, "id").parse().unwrap_or(0);
        let default_pool = DEFAULTS.captures(inner).map(|d| attr(&d[1], "applicationPool")).unwrap_or_default();
        let (mut pool, mut physical) = (String::new(), String::new());
        if let Some(a) = ROOT_APP.captures(inner) {
            pool = Some(attr(&a[1], "applicationPool")).filter(|p| !p.is_empty()).or(Some(default_pool.clone()).filter(|p| !p.is_empty())).unwrap_or_else(|| "DefaultAppPool".into());
            if let Some(v) = ROOT_VDIR.captures(&a[2]) {
                physical = mas_proc::env::expand_env(&attr(&v[1], "physicalPath"));
            }
        }
        let mut bindings = Vec::new();
        for b in BINDING.captures_iter(inner) {
            let protocol = attr(&b[1], "protocol").to_lowercase();
            if protocol != "http" && protocol != "https" {
                continue;
            }
            let info = attr(&b[1], "bindingInformation");
            let parts: Vec<&str> = info.split(':').collect();
            if parts.len() >= 2 {
                if let Ok(port) = parts[1].parse::<u16>() {
                    bindings.push(Binding { protocol, port, host: parts.get(2).unwrap_or(&"").to_string() });
                }
            }
        }
        let mut local: Vec<&Binding> = bindings.iter().filter(|b| b.host.is_empty() || b.host.eq_ignore_ascii_case("localhost")).collect();
        local.sort_by_key(|b| if b.protocol == "https" { 0 } else { 1 });
        let main = local.first().copied().or_else(|| bindings.first());
        out.push(Site {
            name,
            id,
            pool,
            physical_path: physical,
            port: main.map(|b| b.port).unwrap_or(0),
            url: main.map(|b| format!("{}://localhost:{}", b.protocol, b.port)).unwrap_or_default(),
            bindings,
        });
    }
    out
}

type SiteCache = Option<(SystemTime, Vec<Site>)>;
static CACHE: Lazy<Mutex<SiteCache>> = Lazy::new(Mutex::default);

pub fn sites() -> Vec<Site> {
    let f = config_file();
    let Ok(m) = std::fs::metadata(&f).and_then(|m| m.modified()) else { return vec![] };
    if let Some((t, s)) = CACHE.lock().as_ref() {
        if *t == m {
            return s.clone();
        }
    }
    let parsed = std::fs::read_to_string(&f).map(|x| parse_application_host(&x)).unwrap_or_default();
    *CACHE.lock() = Some((m, parsed.clone()));
    parsed
}

static APPCMD_SITE: Lazy<Regex> = Lazy::new(|| Regex::new(r#"(?i)SITE\s+"([^"]+)"\s+\(([^)]*)\)"#).unwrap());
static STATE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\bstate:(Started|Stopped)\b").unwrap());

pub fn parse_site_states(out: &str) -> std::collections::HashMap<String, &'static str> {
    let mut m = std::collections::HashMap::new();
    for l in out.lines() {
        if let Some(c) = APPCMD_SITE.captures(l) {
            let st = STATE.captures(&c[2]).map(|s| if s[1].eq_ignore_ascii_case("started") { "Started" } else { "Stopped" }).unwrap_or("Unknown");
            m.insert(c[1].to_string(), st);
        }
    }
    m
}

async fn capture(exe: PathBuf, args: Vec<String>, secs: u64) -> Option<String> {
    let mut c = mas_proc::command(exe);
    c.args(args);
    mas_proc::run_capture(c, None, None, Duration::from_secs(secs), 8 * 1024 * 1024).await.ok().map(|o| o.stdout_str())
}

pub async fn site_states() -> std::collections::HashMap<String, &'static str> {
    if !appcmd().exists() {
        return Default::default();
    }
    capture(appcmd(), vec!["list".into(), "site".into()], 5).await.map(|o| parse_site_states(&o)).unwrap_or_default()
}

static QUEUE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^Request queue name:\s*(.+?)\s*$").unwrap());
static PID_LINE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\s+ID:\s*(\d+)").unwrap());

pub fn parse_request_queues(out: &str) -> std::collections::HashMap<String, Vec<u32>> {
    let mut m: std::collections::HashMap<String, Vec<u32>> = Default::default();
    let (mut queue, mut in_procs) = (None::<String>, false);
    for line in out.lines() {
        if let Some(c) = QUEUE.captures(line) {
            queue = Some(c[1].to_string());
            in_procs = false;
            m.entry(c[1].to_string()).or_default();
            continue;
        }
        let Some(q) = &queue else { continue };
        if line.trim() == "Processes:" && line.starts_with(char::is_whitespace) {
            in_procs = true;
            continue;
        }
        if in_procs {
            if let Some(p) = PID_LINE.captures(line) {
                m.get_mut(q).unwrap().push(p[1].parse().unwrap_or(0));
                continue;
            }
            in_procs = false;
        }
    }
    m
}

pub async fn worker_pids() -> std::collections::HashMap<String, Vec<u32>> {
    capture(PathBuf::from("netsh.exe"), vec!["http".into(), "show".into(), "servicestate".into(), "view=requestq".into()], 5)
        .await
        .map(|o| parse_request_queues(&o))
        .unwrap_or_default()
}

fn q(v: &str) -> String {
    format!("'{}'", v.replace('\'', "''"))
}

/// appcmd steps for the selected sites only (never stops or recycles shared pools).
pub fn site_commands(names: &[String], action: &str) -> Vec<(String, Vec<String>, bool)> {
    let mut v = Vec::new();
    for n in names {
        let arg = format!("/site.name:{n}");
        match action {
            "start" => v.push((n.clone(), vec!["start".into(), "site".into(), arg], false)),
            "stop" => v.push((n.clone(), vec!["stop".into(), "site".into(), arg], false)),
            _ => {
                v.push((n.clone(), vec!["stop".into(), "site".into(), arg.clone()], true));
                v.push((n.clone(), vec!["start".into(), "site".into(), arg], false));
            }
        }
    }
    v
}

/// Run appcmd elevated (UAC prompt). The inner script writes a JSON result file.
pub async fn invoke_admin(names: &[String], action: &str) -> Result<()> {
    if names.is_empty() {
        return Ok(());
    }
    let all = sites();
    for n in names {
        if !all.iter().any(|s| &s.name == n) {
            fail!("NOT_FOUND", "IIS không có site \"{n}\"");
        }
    }
    let result = std::env::temp_dir().join(format!("mas-iis-{}.json", mas_core::new_id()));
    let (rq, aq) = (q(&result.to_string_lossy()), q(&appcmd().to_string_lossy()));
    let mut steps: Vec<String> = site_commands(names, action)
        .into_iter()
        .map(|(site, args, ignore)| {
            let argl = args.iter().map(|a| q(a)).collect::<Vec<_>>().join(", ");
            let check = if ignore { "$code -ne 0 -and $code -ne 1062 -and ($out -notmatch 'already stopped|not started|is not running')" } else { "$code -ne 0" };
            format!(
                "$out = (& {aq} {argl} 2>&1 | Out-String).Trim()\n$code = $LASTEXITCODE\nif ({check}) {{\n  @{{ ok = $false; site = {}; exitCode = $code; output = $out }} | ConvertTo-Json -Compress | Set-Content -Path {rq} -Encoding UTF8\n  exit $code\n}}",
                q(&site)
            )
        })
        .collect();
    steps.push(format!("@{{ ok = $true }} | ConvertTo-Json -Compress | Set-Content -Path {rq} -Encoding UTF8\nexit 0"));
    let inner = steps.join("\n");
    let encoded = {
        let utf16: Vec<u8> = inner.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        base64_encode(&utf16)
    };
    let launcher = format!(
        "$p = Start-Process -FilePath {} -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ArgumentList '-NoProfile','-EncodedCommand','{encoded}' -ErrorAction Stop; exit $p.ExitCode",
        q(&powershell().to_string_lossy())
    );
    let mut c = mas_proc::command(powershell());
    c.args(["-NoProfile", "-Command", &launcher]);
    let run = mas_proc::run_capture(c, None, None, Duration::from_secs(60), 1024 * 1024).await;
    let read_result = std::fs::read_to_string(&result).ok();
    let _ = std::fs::remove_file(&result);
    let run = run?;
    let err_text = format!("{} {}", run.stderr_str(), run.stdout_str());
    if run.code != 0 && (err_text.contains("1223") || err_text.to_lowercase().contains("canceled")) {
        fail!("CANCELLED", "Đã hủy — thao tác IIS cần quyền Administrator (bấm Yes ở hộp UAC).");
    }
    if let Some(r) = read_result.and_then(|t| serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')).ok()) {
        if r.get("ok").and_then(serde_json::Value::as_bool) == Some(false) {
            fail!(
                "IIS",
                "Lỗi IIS ({}, mã {}): {}",
                r.get("site").and_then(|v| v.as_str()).unwrap_or(&names.join(", ")),
                r.get("exitCode").map(|v| v.to_string()).unwrap_or_else(|| run.code.to_string()),
                r.get("output").and_then(|v| v.as_str()).unwrap_or("appcmd thất bại")
            );
        }
    }
    if run.code != 0 {
        fail!("IIS", "Lỗi thực thi lệnh IIS (mã {}): {}", run.code, Some(err_text.trim()).filter(|t| !t.is_empty()).unwrap_or("Không rõ nguyên nhân"));
    }
    Ok(())
}

fn base64_encode(b: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(b)
}

pub async fn event_log(site_name: &str) -> Result<String> {
    let Some(site) = sites().into_iter().find(|s| s.name == site_name) else { fail!("NOT_FOUND", "IIS không có site \"{site_name}\"") };
    let script = format!(
        r#"$siteId = {}
$sitePath = {}
$pool = {}
$events = @(Get-WinEvent -FilterHashtable @{{ LogName = 'Application'; Level = 1,2,3; StartTime = (Get-Date).AddDays(-7) }} -MaxEvents 2000 -ErrorAction SilentlyContinue |
  Where-Object {{
    $_.ProviderName -match 'ASP\.NET|IIS|W3SVC|WAS|\.NET Runtime|Application Error' -and (
      $_.Message -match "W3SVC/$siteId/" -or
      ($sitePath -and $_.Message.IndexOf($sitePath, [StringComparison]::OrdinalIgnoreCase) -ge 0) -or
      ($pool -and $_.Message.IndexOf($pool, [StringComparison]::OrdinalIgnoreCase) -ge 0)
    )
  }} | Select-Object -First 40)
if (-not $events.Count) {{ Write-Output ''; exit 0 }}
($events | ForEach-Object {{
  "==== " + $_.TimeCreated.ToString('dd/MM HH:mm:ss') + "  [" + $_.LevelDisplayName + "] " + $_.ProviderName + " #" + $_.Id + "`n" +
  (($_.Message -split "`r?`n" | Where-Object {{ $_.Trim() }} | Select-Object -First 25) -join "`n")
}}) -join "`n`n""#,
        site.id,
        q(&site.physical_path),
        q(&site.pool)
    );
    let header = format!("Site IIS: {} · pool {} · {}\nThư mục: {}\nLog lỗi Windows Event Log (7 ngày gần nhất):\n", site.name, site.pool, site.url, site.physical_path);
    let out = capture(powershell(), vec!["-NoProfile".into(), "-Command".into(), script], 20).await;
    Ok(match out {
        Some(o) if !o.trim().is_empty() => format!("{header}\n{}", o.trim()),
        Some(_) => format!("{header}\n(Không có lỗi nào được ghi cho site này.)"),
        None => format!("{header}\n(Không đọc được Windows Event Log.)"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_config_states_and_queues() {
        let xml = r#"<configuration><system.applicationHost><sites>
            <site name="Shop" id="2"><application path="/" applicationPool="ShopPool"><virtualDirectory path="/" physicalPath="C:\inetpub\shop" /></application>
              <bindings><binding protocol="http" bindingInformation="*:8080:" /><binding protocol="https" bindingInformation="*:8443:localhost" /><binding protocol="net.tcp" bindingInformation="808:*" /></bindings></site>
            <site name="NoApp" id="3"><bindings><binding protocol="http" bindingInformation="*:81:example.com" /></bindings></site>
        </sites></system.applicationHost></configuration>"#;
        let s = parse_application_host(xml);
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].pool.as_str(), s[0].physical_path.as_str(), s[0].port, s[0].url.as_str()), ("ShopPool", r"C:\inetpub\shop", 8443, "https://localhost:8443"));
        assert_eq!(s[0].bindings.len(), 2);
        assert_eq!(s[1].port, 81);
        let st = parse_site_states("SITE \"Shop\" (id:2,bindings:http/*:8080:,state:Started)\nSITE \"X\" (id:3,state:Stopped)\nSITE \"Y\" (id:4)");
        assert_eq!((st["Shop"], st["X"], st["Y"]), ("Started", "Stopped", "Unknown"));
        let q = parse_request_queues("Request queue name: ShopPool\n    Processes:\n        ID: 4321, image: w3wp\n        ID: 99, image: w3wp\n    Registered URLs:\nRequest queue name: Other\n");
        assert_eq!(q["ShopPool"], vec![4321, 99]);
        assert!(q["Other"].is_empty());
        assert_eq!(site_commands(&["A".into()], "restart").len(), 2);
    }
}
