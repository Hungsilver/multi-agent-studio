//! Runtime side of Apps Studio: which catalog app owns which process/port,
//! start/stop, ordered start, crash detection + auto-restart, logs, tunnels.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use mas_core::{fail, AppError, Events, Result};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::catalog::{valid_id, AppConfig, CatalogStore};
use crate::iis;
use crate::procs::{self, Proc, Snapshot};

const MAX_LOG_READ: u64 = 256 * 1024;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Runtime {
    #[serde(flatten)]
    pub app: AppConfig,
    pub known: bool,
    pub running: bool,
    pub busy: bool,
    pub busy_pid: u32,
    pub pid: u32,
    pub process_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub executable_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_pct: Option<Option<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ram_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health_code: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health_ok: Option<bool>,
    pub tunnel_url: Option<String>,
    pub tunnel_pending: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PidRecord {
    pub pid: u32,
    #[serde(default)]
    pub created_at_ms: i64,
    #[serde(default)]
    pub process_creation_ms: Option<i64>,
    #[serde(default)]
    pub app_id: String,
    #[serde(default)]
    pub dir: String,
    #[serde(default)]
    pub start: String,
}

pub fn read_pid(path: &Path) -> Option<PidRecord> {
    let raw = std::fs::read_to_string(path).ok()?;
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.chars().all(|c| c.is_ascii_digit()) {
        let pid: u32 = raw.parse().ok()?;
        return (pid > 0).then(|| PidRecord { pid, ..Default::default() });
    }
    serde_json::from_str::<PidRecord>(raw).ok().filter(|r| r.pid > 0)
}

pub fn dir_boundary_match(text_low: &str, dir_low: &str) -> bool {
    if dir_low.is_empty() || text_low.is_empty() {
        return false;
    }
    let mut from = 0;
    while let Some(i) = text_low[from..].find(dir_low) {
        let idx = from + i;
        match text_low[idx + dir_low.len()..].chars().next() {
            None | Some('\\') | Some('/') | Some('"') | Some('\'') | Some(' ') => return true,
            _ => {}
        }
        from = idx + 1;
        while !text_low.is_char_boundary(from) {
            from += 1;
        }
    }
    false
}

fn clean(d: &str) -> String {
    d.trim_end_matches(['\\', '/']).to_lowercase()
}

/// The process a pid record points to, if it is still the same process.
pub fn verify_pid(rec: Option<&PidRecord>, snap: &Snapshot, expected_dir: &str) -> Option<Proc> {
    let rec = rec?;
    let p = snap.get(rec.pid)?;
    if let Some(pc) = rec.process_creation_ms.filter(|x| *x > 0) {
        if p.start_ms > 0 {
            // sysinfo reports whole seconds; allow for rounding.
            return ((p.start_ms - pc).abs() <= 2000).then(|| p.clone());
        }
    }
    if rec.created_at_ms > 0 && p.start_ms > 0 {
        return (p.start_ms >= rec.created_at_ms - 15_000 && p.start_ms <= rec.created_at_ms + 5_000).then(|| p.clone());
    }
    let dir = clean(if rec.dir.is_empty() { expected_dir } else { &rec.dir });
    if dir.is_empty() {
        return None;
    }
    let where_ = format!("{} {}", p.exe, p.cmd).to_lowercase();
    dir_boundary_match(&where_, &dir).then(|| p.clone())
}

const GENERIC_TOKENS: &[&str] = &[
    "cmd", "cmd.exe", "node", "node.exe", "npm", "npx", "pnpm", "yarn", "bun", "dotnet", "dotnet.exe", "run", "dev", "start", "watch", "--launch-profile",
    "--project", "--port", "-p",
];
static TOKEN: Lazy<Regex> = Lazy::new(|| Regex::new(r#""[^"]+"|'[^']+'|\S+"#).unwrap());

pub fn start_tokens(cmd: &str) -> Vec<String> {
    TOKEN
        .find_iter(cmd)
        .map(|m| m.as_str().trim_matches(['"', '\'']).trim().to_lowercase())
        .filter(|t| t.chars().count() >= 2 && !GENERIC_TOKENS.contains(&t.as_str()))
        .collect()
}

/// Processes left behind by our own run after its root was killed: in the app
/// folder, started no earlier than that run, and orphaned (their launcher is
/// gone). A watcher the user started from a live terminal still has a parent,
/// and one started before the run is older than it, so neither is touched.
fn orphan_leftovers(snap: &Snapshot, dir: &str, subs: &[String], others: &[u32], me: u32, run_started_ms: i64) -> Vec<u32> {
    snap.by_pid
        .values()
        .filter(|p| p.pid > 4 && p.pid != me)
        .filter(|p| p.start_ms == 0 || p.start_ms >= run_started_ms - 2000)
        .filter(|p| match p.ppid.and_then(|pp| snap.get(pp)) {
            None => true,
            // PID reuse: a "parent" younger than the child is not its launcher.
            Some(parent) => parent.start_ms > p.start_ms,
        })
        .filter(|p| !others.iter().any(|o| snap.is_descendant(p.pid, *o)))
        .filter(|p| {
            let (cmd, exe, name) = (p.cmd.to_lowercase(), p.exe.to_lowercase(), p.name.to_lowercase());
            if subs.iter().any(|s| dir_boundary_match(&exe, s) || dir_boundary_match(&cmd, s)) {
                return false;
            }
            (["node.exe", "cmd.exe", "dotnet.exe"].contains(&name.as_str()) && dir_boundary_match(&cmd, dir)) || dir_boundary_match(&exe, dir)
        })
        .map(|p| p.pid)
        .collect()
}

fn other_sub_dirs(id: &str, dir: &str, all: &[AppConfig]) -> Vec<String> {
    all.iter()
        .filter(|x| x.id != id && !x.dir.is_empty())
        .map(|x| clean(&x.dir))
        .filter(|d| d.starts_with(&format!("{dir}\\")) || d.starts_with(&format!("{dir}/")))
        .collect()
}

/// Does `proc` belong to `app`? Verified pid tree first, then folder match,
/// disambiguating apps that share a folder by their start command.
pub fn owned_by(app: &AppConfig, proc: &Proc, rec: Option<&PidRecord>, snap: &Snapshot, all: &[AppConfig]) -> bool {
    if let Some(root) = verify_pid(rec, snap, &app.dir) {
        if snap.is_descendant(proc.pid, root.pid) {
            return true;
        }
    }
    let dir = clean(&app.dir);
    if dir.is_empty() {
        return false;
    }
    let where_ = format!("{} {}", proc.exe, proc.cmd).to_lowercase();
    if !dir_boundary_match(&where_, &dir) {
        return false;
    }
    if other_sub_dirs(&app.id, &dir, all).iter().any(|s| dir_boundary_match(&where_, s)) {
        return false;
    }
    let siblings: Vec<&AppConfig> = all.iter().filter(|x| x.id != app.id && !x.dir.is_empty() && clean(&x.dir) == dir).collect();
    if siblings.is_empty() {
        return true;
    }
    let sibling_tokens: HashSet<String> = siblings.iter().flat_map(|s| start_tokens(&s.start)).collect();
    let mine: Vec<String> = start_tokens(&app.start).into_iter().filter(|t| !sibling_tokens.contains(t)).collect();
    let cmd = proc.cmd.to_lowercase();
    !mine.is_empty() && mine.iter().any(|t| cmd.contains(t))
}

fn in_ranges(port: u16, ranges: &[(u16, u16)]) -> bool {
    ranges.iter().any(|(lo, hi)| port >= *lo && port <= *hi)
}

struct Tunnel {
    name: String,
    pid: u32,
    url: Option<String>,
}

#[derive(Clone)]
struct ExitInfo {
    pid: u32,
    code: Option<i32>,
}

pub struct Manager {
    pub catalog: CatalogStore,
    log_dir: PathBuf,
    events: Events,
    expect_stop: Mutex<HashMap<String, Instant>>,
    restart_log: Mutex<HashMap<String, Vec<Instant>>>,
    tunnels: Arc<Mutex<HashMap<u16, Tunnel>>>,
    /// Kill-on-close job holding every devtunnel: if the studio exits or crashes
    /// before cleanup finishes, Windows still takes the anonymous tunnels down.
    tunnel_job: mas_proc::JobGroup,
    tunnels_closing: std::sync::atomic::AtomicBool,
    exits: Arc<Mutex<HashMap<String, ExitInfo>>>,
    last: Mutex<(u64, Vec<Runtime>)>,
    seq: std::sync::atomic::AtomicU64,
    pub tool_grace: Duration,
    pub poll: Duration,
}

impl Manager {
    pub fn new(catalog: CatalogStore, log_dir: PathBuf, events: Events) -> Arc<Self> {
        Arc::new(Self {
            catalog,
            log_dir,
            events,
            expect_stop: Mutex::default(),
            restart_log: Mutex::default(),
            tunnels: Arc::default(),
            tunnel_job: mas_proc::JobGroup::new(),
            tunnels_closing: Default::default(),
            exits: Arc::default(),
            last: Mutex::new((0, vec![])),
            seq: Default::default(),
            tool_grace: Duration::from_millis(2500),
            poll: Duration::from_millis(1500),
        })
    }

    pub fn log_dir(&self) -> &Path {
        &self.log_dir
    }

    fn alert(&self, kind: &str, title: String, message: String, app_id: Option<&str>, url: Option<&str>) {
        self.events.emit("apps:alert", json!({ "kind": kind, "title": title, "message": message, "appId": app_id, "url": url }));
    }

    fn pid_path(&self, id: &str) -> PathBuf {
        self.log_dir.join(format!("{id}.pid"))
    }

    pub async fn list(self: &Arc<Self>, include_stats: Option<bool>, skip_watcher: bool) -> Result<Vec<Runtime>> {
        let seq = self.seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let cfg = self.catalog.read().await?;
        let want_stats = include_stats.unwrap_or(cfg.show_stats);
        let cat_ports: HashSet<u16> = cfg.apps.iter().filter(|a| a.port > 0).map(|a| a.port).collect();
        let has_iis = cfg.apps.iter().any(|a| a.iis.is_some());
        let (ports, snap, workers, states) = futures::join!(
            procs::listening_ports(),
            procs::snapshot_async(),
            async { if has_iis { iis::worker_pids().await } else { Default::default() } },
            async { if has_iis { iis::site_states().await } else { Default::default() } }
        );
        let iis_sites = if has_iis { iis::sites() } else { vec![] };
        let mut by_port: HashMap<u16, Option<Proc>> = HashMap::new();
        for (port, pid) in ports.iter().filter(|(p, _)| in_ranges(*p, &cfg.scan_ranges) || cat_ports.contains(p)) {
            by_port.entry(*port).or_insert_with(|| snap.get(*pid).cloned());
        }
        let recs: HashMap<String, Option<PidRecord>> = cfg.apps.iter().filter(|a| a.iis.is_none()).map(|a| (a.id.clone(), read_pid(&self.pid_path(&a.id)))).collect();
        let tunnels: HashMap<u16, Option<String>> = self.tunnels.lock().iter().map(|(p, t)| (*p, t.url.clone())).collect();
        let tun = |port: u16| -> (Option<String>, bool) {
            match tunnels.get(&port) {
                Some(u) => (u.clone(), u.is_none()),
                None => (None, false),
            }
        };
        let mut claimed: HashSet<u16> = HashSet::new();
        let mut rows: Vec<Runtime> = Vec::new();
        for a in &cfg.apps {
            let (tunnel_url, tunnel_pending) = if a.port > 0 { tun(a.port) } else { (None, false) };
            if let Some(site) = &a.iis {
                let proc = if a.port > 0 { by_port.get(&a.port).cloned().flatten() } else { None };
                let is_sys = proc.as_ref().map(|p| p.pid <= 4).unwrap_or(false);
                let running = match states.get(site).copied() {
                    Some("Started") => true,
                    Some("Stopped") => false,
                    _ => is_sys,
                };
                let busy = proc.is_some() && !is_sys;
                if proc.is_some() && a.port > 0 && (running || is_sys) {
                    claimed.insert(a.port);
                }
                let pool = iis_sites.iter().find(|s| &s.name == site).map(|s| s.pool.clone()).unwrap_or_default();
                let w = if running && !pool.is_empty() { workers.get(&pool).cloned().unwrap_or_default() } else { vec![] };
                rows.push(Runtime {
                    app: a.clone(),
                    known: true,
                    running,
                    busy,
                    busy_pid: if busy { proc.as_ref().map(|p| p.pid).unwrap_or(0) } else { 0 },
                    pid: if running { w.first().copied().unwrap_or(0) } else { 0 },
                    process_name: if !running { String::new() } else if !w.is_empty() { "w3wp".into() } else { "IIS (pool rảnh)".into() },
                    pool: Some(pool),
                    tunnel_url,
                    tunnel_pending,
                    ..Default::default()
                });
                continue;
            }
            let rec = recs.get(&a.id).cloned().flatten();
            if a.port == 0 {
                let found = verify_pid(rec.as_ref(), &snap, &a.dir).or_else(|| {
                    if clean(&a.dir).is_empty() {
                        return None;
                    }
                    snap.by_pid.values().find(|p| !p.name.eq_ignore_ascii_case("cmd.exe") && owned_by(a, p, rec.as_ref(), &snap, &cfg.apps)).cloned()
                });
                rows.push(Runtime {
                    app: a.clone(),
                    known: true,
                    running: found.is_some(),
                    pid: found.as_ref().map(|p| p.pid).unwrap_or(0),
                    process_name: found.map(|p| p.short_name()).unwrap_or_default(),
                    ..Default::default()
                });
                continue;
            }
            let proc = by_port.get(&a.port).cloned().flatten();
            let mine = proc.as_ref().map(|p| owned_by(a, p, rec.as_ref(), &snap, &cfg.apps)).unwrap_or(false);
            if mine {
                claimed.insert(a.port);
            }
            rows.push(Runtime {
                app: a.clone(),
                known: true,
                running: mine,
                busy: proc.is_some() && !mine,
                busy_pid: proc.as_ref().filter(|_| !mine).map_or(0, |p| p.pid),
                pid: if mine { proc.as_ref().unwrap().pid } else { 0 },
                process_name: proc.as_ref().map(|p| p.short_name()).unwrap_or_default(),
                tunnel_url,
                tunnel_pending,
                ..Default::default()
            });
        }
        let mut extra: Vec<u16> = by_port.keys().copied().collect();
        extra.sort_unstable();
        for port in extra {
            if claimed.contains(&port) {
                continue;
            }
            let Some(proc) = by_port.get(&port).cloned().flatten() else { continue };
            if procs::is_system(&proc) || (cat_ports.contains(&port) && !in_ranges(port, &cfg.scan_ranges)) {
                continue;
            }
            let name = proc.short_name();
            let (tunnel_url, tunnel_pending) = tun(port);
            let kind = if ["node", "bun", "deno"].contains(&name.to_lowercase().as_str()) { "frontend" } else { "backend" };
            rows.push(Runtime {
                app: AppConfig {
                    id: format!("port-{port}"),
                    group: "Khác (đang chạy)".into(),
                    name: name.clone(),
                    kind: kind.into(),
                    port,
                    url: format!("http://localhost:{port}"),
                    ..Default::default()
                },
                known: false,
                running: true,
                pid: proc.pid,
                process_name: name,
                executable_path: Some(proc.exe.clone()),
                tunnel_url,
                tunnel_pending,
                ..Default::default()
            });
        }
        if want_stats {
            self.attach_stats(&mut rows, &snap).await;
        }
        if !skip_watcher {
            let prev = {
                let mut last = self.last.lock();
                if seq <= last.0 {
                    return Ok(rows);
                }
                let prev = std::mem::replace(&mut last.1, rows.clone());
                last.0 = seq;
                prev
            };
            self.expect_stop.lock().retain(|_, t| t.elapsed() < Duration::from_secs(120));
            self.check_crashes(&prev, &rows);
        }
        Ok(rows)
    }

    async fn attach_stats(&self, rows: &mut [Runtime], snap: &Snapshot) {
        for r in rows.iter_mut().filter(|r| r.running && r.pid > 0) {
            let mut roots = vec![r.pid];
            if let Some(v) = verify_pid(read_pid(&self.pid_path(&r.app.id)).as_ref(), snap, &r.app.dir) {
                roots.push(v.pid);
            }
            let tree = snap.tree(&roots);
            let (mut mem, mut cpu) = (0u64, 0f32);
            for p in tree.iter().filter_map(|p| snap.get(*p)) {
                mem += p.mem;
                cpu += p.cpu;
            }
            r.ram_mb = Some((mem as f64 / (1024.0 * 1024.0)).round() as u64);
            r.cpu_pct = Some(Some(((cpu as f64) * 10.0).round() / 10.0));
        }
        let targets: Vec<(usize, String, u16)> = rows.iter().enumerate().filter(|(_, r)| r.running && r.app.port > 0).map(|(i, r)| (i, r.app.url.clone(), r.app.port)).collect();
        let results = futures::future::join_all(targets.iter().map(|(_, u, p)| procs::health(u, *p))).await;
        for ((i, _, _), h) in targets.iter().zip(results) {
            rows[*i].health_ms = Some(h.ms);
            rows[*i].health_code = Some(h.code);
            rows[*i].health_ok = Some(h.ok);
        }
    }

    fn check_crashes(self: &Arc<Self>, prev: &[Runtime], next: &[Runtime]) {
        if prev.is_empty() {
            return;
        }
        for old in prev.iter().filter(|o| o.running && o.known && o.app.kind != "tool") {
            let Some(cur) = next.iter().find(|n| n.app.id == old.app.id) else { continue };
            if cur.running {
                continue;
            }
            if self.expect_stop.lock().get(&old.app.id).map(|t| t.elapsed() < Duration::from_secs(120)).unwrap_or(false) {
                continue;
            }
            let (id, name) = (old.app.id.clone(), old.app.name.clone());
            if cur.app.auto_restart && cur.app.iis.is_none() {
                let mut log = self.restart_log.lock();
                let hist = log.entry(id.clone()).or_default();
                hist.retain(|t| t.elapsed() < Duration::from_secs(600));
                if hist.len() < 3 {
                    hist.push(Instant::now());
                    let n = hist.len();
                    drop(log);
                    self.alert("auto-restart", format!("{name} bị sập"), format!("Đang tự khởi động lại (lần {n}/3 trong 10 phút)."), Some(&id), None);
                    let me = self.clone();
                    tokio::spawn(async move {
                        if let Err(e) = me.start(&id).await {
                            me.alert("crash", format!("Không thể tự khởi động lại {name}"), e.message, Some(&id), None);
                        }
                    });
                    continue;
                }
                drop(log);
                self.alert("crash", format!("{name} sập liên tục"), "Đã tự khởi động lại 3 lần trong 10 phút — hãy kiểm tra Log.".into(), Some(&id), None);
                continue;
            }
            self.alert("crash", format!("{name} đã tắt"), "App đang chạy bị dừng bất ngờ (sập hoặc tắt từ bên ngoài).".into(), Some(&id), None);
        }
    }

    pub async fn start(self: &Arc<Self>, id: &str) -> Result<String> {
        let id = valid_id(id)?;
        let cfg = self.catalog.read().await?;
        let Some(app) = cfg.apps.iter().find(|a| a.id == id).cloned() else { fail!("NOT_FOUND", "Không tìm thấy \"{id}\" trong danh mục app.") };
        if app.iis.is_none() && (app.dir.is_empty() || !Path::new(&app.dir).is_dir()) {
            fail!("NOT_FOUND", "Không thấy thư mục: {}", app.dir);
        }
        if app.iis.is_none() && app.start.trim().is_empty() {
            fail!("INVALID_INPUT", "App chưa có lệnh Start — bấm Sửa cấu hình để điền lệnh khởi chạy.");
        }
        let snap = self.list(Some(false), true).await?;
        if let Some(cur) = snap.iter().find(|x| x.app.id == id) {
            if cur.running {
                return Ok(format!("{} đang chạy rồi.", app.name));
            }
            if cur.busy {
                fail!("PORT_BUSY", "Port {} đang bị {} (PID {}) chiếm.", app.port, cur.process_name, cur.busy_pid);
            }
        }
        if let Some(site) = &app.iis {
            iis::invoke_admin(std::slice::from_ref(site), "start").await?;
            return Ok(format!("Đã khởi động site IIS {site} (port {}).", app.port));
        }
        std::fs::create_dir_all(&self.log_dir)?;
        let log_path = self.log_dir.join(format!("{id}.log"));
        let header = format!("==== {}  {}  ({})\n", chrono::Local::now().format("%d/%m/%Y %H:%M:%S"), app.start, app.dir);
        std::fs::write(&log_path, header).map_err(|_| AppError::new("LOG_LOCKED", format!("File log {id}.log đang bị tiến trình khác giữ — bấm Stop để dọn tiến trình cũ rồi Start lại.")))?;
        self.exits.lock().remove(&id);
        let created = chrono::Utc::now().timestamp_millis();
        let out = std::fs::OpenOptions::new().append(true).open(&log_path)?;
        let err = out.try_clone()?;
        // Same as Node's `shell: true`; dev apps intentionally outlive the studio.
        let mut cmd = std::process::Command::new(std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into()));
        cmd.arg("/d").arg("/s").arg("/c");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.raw_arg(format!("\"{}\"", app.start));
            cmd.creation_flags(mas_proc::CREATE_NO_WINDOW);
        }
        #[cfg(not(windows))]
        cmd.arg(&app.start);
        cmd.current_dir(&app.dir).env_clear().envs(mas_proc::enriched_env(&[])).stdin(std::process::Stdio::null()).stdout(out).stderr(err);
        let mut child = cmd.spawn().map_err(|e| AppError::new("SPAWN", format!("Không khởi chạy được {}: {e}", app.name)))?;
        let pid = child.id();
        let exits = self.exits.clone();
        let wid = id.clone();
        std::thread::spawn(move || {
            let code = child.wait().ok().and_then(|s| s.code());
            exits.lock().insert(wid, ExitInfo { pid, code });
        });
        let creation = procs::snapshot_async().await.get(pid).map(|p| p.start_ms).filter(|m| *m > 0);
        let rec = PidRecord { pid, created_at_ms: created, process_creation_ms: creation, app_id: id.clone(), dir: app.dir.clone(), start: app.start.clone() };
        std::fs::write(self.pid_path(&id), serde_json::to_string(&rec)?)?;
        Ok(if app.port > 0 { format!("Đang khởi động {} (port {})…", app.name, app.port) } else { format!("Đang chạy {}…", app.name) })
    }

    pub async fn stop(self: &Arc<Self>, id: &str) -> Result<String> {
        let id = valid_id(id)?;
        self.expect_stop.lock().insert(id.clone(), Instant::now());
        let snap = self.list(Some(false), true).await?;
        let Some(app) = snap.iter().find(|x| x.app.id == id).cloned() else { fail!("NOT_FOUND", "Không có ứng dụng \"{id}\".") };
        if !app.known && app.app.port > 0 {
            return procs::stop_port_owner(app.app.port).await;
        }
        if let Some(site) = &app.app.iis {
            iis::invoke_admin(std::slice::from_ref(site), "stop").await?;
            return Ok(format!("Đã dừng site IIS {site}."));
        }
        let cfg = self.catalog.read().await?;
        let rec = read_pid(&self.pid_path(&id));
        let ps = procs::snapshot_async().await;
        let root = verify_pid(rec.as_ref(), &ps, &app.app.dir);
        let mut first_err: Option<AppError> = None;
        if let Some(r) = &root {
            if let Err(e) = procs::kill_tree(r.pid).await {
                first_err = Some(e);
            }
        }
        let _ = std::fs::remove_file(self.pid_path(&id));
        let mut killed_port = false;
        if app.running && app.pid > 0 {
            let is_same_as_root = root.as_ref().map(|r| r.pid) == Some(app.pid);
            if !is_same_as_root || procs::is_alive(app.pid) {
                let should_kill = ps
                    .get(app.pid)
                    .map(|pp| owned_by(&app.app, pp, rec.as_ref(), &ps, &cfg.apps))
                    .unwrap_or(true);
                if should_kill {
                    if let Err(e) = procs::kill_tree(app.pid).await {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    }
                    killed_port = true;
                }
            } else if is_same_as_root {
                killed_port = true;
            }
        }
        if root.is_none() && !killed_port && app.busy {
            fail!(
                "PORT_BUSY",
                "Port {} đang bị tiến trình khác ({}, PID {}) chiếm — dùng \"Giải phóng port\" nếu muốn tắt.",
                app.app.port,
                if app.process_name.is_empty() { "?" } else { &app.process_name },
                app.busy_pid
            );
        }
        let dir = clean(&app.app.dir);
        // The sweep needs a recorded run to tie leftovers to; without one, anything
        // in this folder may be the user's own watcher/build.
        let run_started = rec.as_ref().map(|r| r.process_creation_ms.filter(|m| *m > 0).unwrap_or(r.created_at_ms)).filter(|m| *m > 0);
        if let Some(run_started) = run_started.filter(|_| !dir.is_empty() && !cfg.apps.iter().any(|x| x.id != id && !x.dir.is_empty() && clean(&x.dir) == dir)) {
            let subs = other_sub_dirs(&id, &dir, &cfg.apps);
            let fresh = procs::snapshot_async().await;
            let others: Vec<u32> = cfg
                .apps
                .iter()
                .filter(|o| o.id != id && o.iis.is_none())
                .filter_map(|o| verify_pid(read_pid(&self.pid_path(&o.id)).as_ref(), &fresh, &o.dir).map(|p| p.pid))
                .collect();
            for pid in orphan_leftovers(&fresh, &dir, &subs, &others, std::process::id(), run_started) {
                let _ = procs::kill_tree(pid).await;
            }
        }
        if app.app.port > 0 && (killed_port || root.is_some()) {
            let mut retried_kill = false;
            let mut lingering: Option<u32> = None;
            for _ in 0..5 {
                let Some((_, lpid)) = procs::listening_ports().await.into_iter().find(|(p, _)| *p == app.app.port) else {
                    lingering = None;
                    break;
                };
                let fresh = procs::snapshot_async().await;
                let still_ours = lpid == app.pid
                    || fresh
                        .get(lpid)
                        .map(|pp| owned_by(&app.app, pp, rec.as_ref(), &fresh, &cfg.apps))
                        .unwrap_or(false);
                if !still_ours {
                    lingering = None;
                    break;
                }
                lingering = Some(lpid);
                if !retried_kill {
                    retried_kill = true;
                    let _ = procs::kill_tree(lpid).await;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            if let Some(lpid) = lingering {
                fail!(
                    "STOP_FAILED",
                    "Không thể dừng {} (PID {}, port {}) — tiến trình vẫn đang chạy.",
                    app.app.name,
                    lpid,
                    app.app.port
                );
            }
        }
        if app.app.port == 0 {
            if let Some(err) = first_err {
                if root.as_ref().map(|r| procs::is_alive(r.pid)).unwrap_or(false) {
                    return Err(err);
                }
            }
        }
        Ok(if app.app.port > 0 { format!("Đã dừng {} (port {}).", app.app.name, app.app.port) } else { format!("Đã dừng {}.", app.app.name) })
    }

    pub async fn batch(self: &Arc<Self>, action: &str, ids: &[String]) -> Result<Value> {
        if action == "startseq" {
            return self.start_ordered(ids, 180).await;
        }
        if !["start", "stop", "restart"].contains(&action) {
            fail!("INVALID_INPUT", "Hành động không hợp lệ: {action}");
        }
        let cfg = self.catalog.read().await?;
        let iis_sites: Vec<String> = cfg.apps.iter().filter(|a| ids.contains(&a.id)).filter_map(|a| a.iis.clone()).collect();
        let iis_ids: HashSet<String> = cfg.apps.iter().filter(|a| ids.contains(&a.id) && a.iis.is_some()).map(|a| a.id.clone()).collect();
        let local: Vec<String> = ids.iter().filter(|i| !iis_ids.contains(*i)).cloned().collect();
        let (mut messages, mut errors) = (Vec::<String>::new(), Vec::<String>::new());
        if !iis_sites.is_empty() {
            match iis::invoke_admin(&iis_sites, action).await {
                Ok(()) => messages.push(format!("Đã {action} {} site IIS.", iis_sites.len())),
                Err(e) => errors.push(e.message),
            }
        }
        if action != "start" {
            for id in &local {
                match self.stop(id).await {
                    Ok(m) => messages.push(m),
                    Err(e) => errors.push(format!("{id}: {}", e.message)),
                }
            }
        }
        if action == "restart" && !local.is_empty() {
            tokio::time::sleep(Duration::from_millis(1200)).await;
        }
        if action != "stop" {
            for id in &local {
                match self.start(id).await {
                    Ok(m) => messages.push(m),
                    Err(e) => errors.push(format!("{id}: {}", e.message)),
                }
            }
        }
        Ok(json!({ "ok": errors.is_empty(), "messages": messages, "errors": errors }))
    }

    /// Start tools, then backends, then BFFs, then frontends; each phase waits for its ports.
    pub async fn start_ordered(self: &Arc<Self>, ids: &[String], timeout_secs: u64) -> Result<Value> {
        let cfg = self.catalog.read().await?;
        let picked: Vec<AppConfig> = cfg.apps.iter().filter(|a| ids.contains(&a.id)).cloned().collect();
        let (mut messages, mut errors) = (Vec::<String>::new(), Vec::<String>::new());
        for phase in ["tool", "backend", "bff", "frontend"] {
            let group: Vec<&AppConfig> = picked
                .iter()
                .filter(|a| a.kind == phase || (phase == "backend" && !["tool", "backend", "bff", "frontend"].contains(&a.kind.as_str())))
                .collect();
            if group.is_empty() {
                continue;
            }
            let mut waiting: HashMap<String, Instant> = HashMap::new();
            for a in &group {
                match self.start(&a.id).await {
                    Ok(m) => {
                        if !m.contains("đang chạy rồi") {
                            waiting.insert(a.id.clone(), Instant::now());
                        }
                        messages.push(m);
                    }
                    Err(e) => errors.push(format!("{}: {}", a.id, e.message)),
                }
            }
            let poll = if phase == "tool" { self.poll.min(Duration::from_millis(300)) } else { self.poll };
            let deadline = Instant::now() + Duration::from_secs(timeout_secs);
            while !waiting.is_empty() && Instant::now() < deadline {
                tokio::time::sleep(poll).await;
                let snap = if phase == "tool" { vec![] } else { self.list(Some(false), true).await? };
                for id in waiting.keys().cloned().collect::<Vec<_>>() {
                    let app = group.iter().find(|a| a.id == id).unwrap();
                    let pid = read_pid(&self.pid_path(&id)).map(|r| r.pid);
                    let ex = self.exits.lock().get(&id).cloned();
                    let exited = matches!((&ex, pid), (Some(e), Some(p)) if e.pid == p);
                    let alive = app.iis.is_some() || (!exited && pid.map(procs::is_alive).unwrap_or(false));
                    if phase == "tool" && app.port == 0 && app.iis.is_none() {
                        if !alive || exited {
                            match ex.as_ref().and_then(|e| e.code).filter(|_| exited) {
                                Some(c) if c != 0 => errors.push(format!("{id}: tool thoát với mã lỗi {c} — xem log.")),
                                _ => messages.push(format!("{} đã chạy xong.", app.name)),
                            }
                            waiting.remove(&id);
                        } else if waiting[&id].elapsed() >= self.tool_grace {
                            messages.push(format!("{} đang chạy nền.", app.name));
                            waiting.remove(&id);
                        }
                        continue;
                    }
                    if snap.iter().any(|x| x.app.id == id && x.running) {
                        waiting.remove(&id);
                    } else if !alive {
                        let hint = ex.and_then(|e| e.code).filter(|_| exited).map(|c| format!(" (mã {c})")).unwrap_or_default();
                        errors.push(format!("{id}: tiến trình đã thoát{hint} trước khi mở port {} — xem log.", app.port));
                        waiting.remove(&id);
                    }
                }
            }
            for id in waiting.keys() {
                let a = group.iter().find(|a| &a.id == id).unwrap();
                if a.port == 0 && a.iis.is_none() {
                    errors.push(format!("{id}: quá {timeout_secs}s tool vẫn chưa hoàn tất hoặc chưa ổn định."));
                } else {
                    errors.push(format!("{id}: quá {timeout_secs}s chưa thấy lắng nghe port."));
                }
            }
        }
        Ok(json!({ "ok": errors.is_empty(), "messages": messages, "errors": errors }))
    }

    pub async fn maintenance(self: &Arc<Self>, id: &str, task: &str, stop_first: bool) -> Result<String> {
        let id = valid_id(id)?;
        let cfg = self.catalog.read().await?;
        let Some(app) = cfg.apps.iter().find(|a| a.id == id).cloned().filter(|a| Path::new(&a.dir).is_dir()) else {
            fail!("NOT_FOUND", "Không tìm thấy thư mục project của \"{id}\".");
        };
        let dir = PathBuf::from(&app.dir);
        let (exe, args, label): (String, Vec<String>, &str) = match task {
            "npm-install" => {
                if !dir.join("package.json").exists() {
                    fail!("NOT_FOUND", "Không tìm thấy package.json trong thư mục project.");
                }
                (std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into()), vec!["/d".into(), "/c".into(), "npm".into(), "install".into()], "npm install")
            }
            "dotnet-build" => {
                let (target, label) = if app.iis.is_some() {
                    (find_solution_upwards(&dir)?, "dotnet build solution")
                } else if app.kind == "backend" || app.kind == "bff" {
                    (find_net8_project(&dir)?, "dotnet build API .NET 8")
                } else {
                    fail!("UNSUPPORTED", "Build chỉ hỗ trợ site IIS hoặc API backend .NET 8.");
                };
                ("dotnet.exe".into(), vec!["build".into(), target.to_string_lossy().into()], label)
            }
            _ => fail!("INVALID_INPUT", "Tác vụ không hợp lệ: {task}"),
        };
        if stop_first {
            self.stop(&id).await?;
        }
        std::fs::create_dir_all(&self.log_dir)?;
        let log = self.log_dir.join(format!("{id}-{task}.log"));
        let mut c = mas_proc::command(&exe);
        c.args(&args);
        let res = mas_proc::run_capture(c, Some(&dir), None, Duration::from_secs(300), 8 * 1024 * 1024).await;
        let build_err = match &res {
            Ok(o) if o.ok() => {
                std::fs::write(&log, format!("{label}\nProject: {}\n{}\n{}", app.dir, o.stdout_str(), o.stderr_str()))?;
                None
            }
            Ok(o) => {
                std::fs::write(&log, format!("{label} FAILED\nProject: {}\n{}\n{}", app.dir, o.stdout_str(), o.stderr_str()))?;
                Some(format!("{label} thất bại — xem log: {}", log.display()))
            }
            Err(e) => {
                std::fs::write(&log, format!("{label} FAILED\nProject: {}\n{}", app.dir, e.message))?;
                Some(format!("{label} thất bại — xem log: {}", log.display()))
            }
        };
        if stop_first {
            if let Err(e) = self.start(&id).await {
                fail!(
                    "RESTART_FAILED",
                    "{}",
                    match &build_err {
                        Some(b) => format!("{b}\nKhởi động lại cũng lỗi: {}", e.message),
                        None => format!("{label} xong nhưng khởi động lại lỗi: {}", e.message),
                    }
                );
            }
        }
        if let Some(b) = build_err {
            fail!("BUILD_FAILED", "{b}");
        }
        Ok(if stop_first {
            format!("{label} hoàn tất & đã khởi động lại.")
        } else {
            format!("{label} hoàn tất (log: {}).", log.file_name().unwrap().to_string_lossy())
        })
    }

    pub async fn log(&self, id: &str, tail: Option<usize>) -> Result<String> {
        let id = valid_id(id)?;
        let cfg = self.catalog.read().await?;
        if let Some(site) = cfg.apps.iter().find(|a| a.id == id).and_then(|a| a.iis.clone()) {
            return iis::event_log(&site).await;
        }
        let path = self.log_dir.join(format!("{id}.log"));
        let tail = tail.unwrap_or(300).clamp(10, 2000);
        tokio::task::spawn_blocking(move || read_log_tail(&path, tail)).await?
    }

    pub fn clear_log(&self, id: &str) -> Result<()> {
        let id = valid_id(id)?;
        let p = self.log_dir.join(format!("{id}.log"));
        if p.exists() {
            std::fs::OpenOptions::new().write(true).truncate(true).open(&p)?;
        }
        Ok(())
    }

    pub async fn start_tunnel(self: &Arc<Self>, port: u16, name: String) -> Result<String> {
        if port == 0 {
            fail!("INVALID_INPUT", "App không có port để public.");
        }
        if self.tunnels_closing.load(std::sync::atomic::Ordering::SeqCst) {
            fail!("CLOSING", "Ứng dụng đang thoát, không mở tunnel mới.");
        }
        if let Some(t) = self.tunnels.lock().get(&port) {
            return Ok(match &t.url {
                Some(u) => format!("Port {port} đang public: {u}"),
                None => format!("Đang tạo tunnel cho port {port}…"),
            });
        }
        let exe = mas_proc::find_in_path("devtunnel")
            .or_else(|| {
                let p = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join(r"Microsoft\WinGet\Links\devtunnel.exe");
                p.exists().then_some(p)
            })
            .ok_or_else(|| AppError::new("NOT_INSTALLED", "Máy chưa cài devtunnel CLI (chạy `winget install -e --id Microsoft.devtunnel` hoặc cài từ aka.ms/devtunnels/download)."))?;
        std::fs::create_dir_all(&self.log_dir)?;
        let log = self.log_dir.join(format!("tunnel-{port}.log"));
        let out = std::fs::File::create(&log)?;
        let err = out.try_clone()?;
        let mut cmd = std::process::Command::new(exe);
        cmd.args(["host", "-p", &port.to_string(), "--allow-anonymous"]).stdout(out).stderr(err).stdin(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(mas_proc::CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().map_err(|e| AppError::new("SPAWN", format!("Không chạy được devtunnel: {e}")))?;
        let pid = child.id();
        if !self.tunnel_job.assign(pid) {
            tracing::warn!(port, "devtunnel not in kill-on-close job; relies on explicit stop at exit");
        }
        self.tunnels.lock().insert(port, Tunnel { name: name.clone(), pid, url: None });
        // Watch the log for the public URL (up to 60 s).
        let me = self.clone();
        let (lp, nm) = (log.clone(), name.clone());
        tokio::spawn(async move {
            static URL: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)https://[^\s,]+\.devtunnels\.ms[^\s,]*").unwrap());
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(60) {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let found = std::fs::read_to_string(&lp).ok().and_then(|t| URL.find(&t).map(|m| m.as_str().trim_end_matches('/').to_string()));
                let mut tunnels = me.tunnels.lock();
                let Some(t) = tunnels.get_mut(&port).filter(|t| t.pid == pid) else { return };
                if let Some(u) = found {
                    t.url = Some(u.clone());
                    drop(tunnels);
                    me.alert("tunnel", format!("{nm} đã public ra Internet"), u.clone(), None, Some(&u));
                    return;
                }
            }
        });
        let me = self.clone();
        std::thread::spawn(move || {
            let code = child.wait().ok().and_then(|s| s.code());
            let removed = {
                let mut t = me.tunnels.lock();
                if t.get(&port).map(|x| x.pid == pid).unwrap_or(false) {
                    t.remove(&port)
                } else {
                    None
                }
            };
            if removed.is_some() {
                let tail = std::fs::read_to_string(&log)
                    .map(|t| {
                        let l: Vec<String> = t.lines().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
                        l[l.len().saturating_sub(3)..].join(" · ")
                    })
                    .unwrap_or_default();
                let msg = if tail.is_empty() { format!("devtunnel thoát với mã {}", code.map(|c| c.to_string()).unwrap_or_else(|| "?".into())) } else { tail };
                me.alert("crash", format!("Tunnel {name} đã dừng"), msg, None, None);
            }
        });
        Ok(format!("Đang tạo tunnel công khai cho {nm} (port {port})…", nm = self.tunnels.lock().get(&port).map(|t| t.name.clone()).unwrap_or_default()))
    }

    pub async fn stop_tunnel(&self, port: u16) -> Result<String> {
        let Some(t) = self.tunnels.lock().remove(&port) else { return Ok(format!("Port {port} không có tunnel đang chạy.")) };
        if t.pid > 0 {
            if let Err(e) = procs::kill_tree(t.pid).await {
                self.tunnels.lock().insert(port, t);
                let name = self.tunnels.lock().get(&port).map(|t| t.name.clone()).unwrap_or_default();
                fail!("KILL_FAILED", "Không thể dừng tunnel port {port} ({name}): {}", e.message);
            }
        }
        Ok(format!("Đã dừng public port {port} ({}).", t.name))
    }

    /// Exit path: refuse new tunnels, stop each one, then terminate the job as a
    /// backstop for any that failed to stop.
    pub async fn stop_all_tunnels(&self) {
        self.tunnels_closing.store(true, std::sync::atomic::Ordering::SeqCst);
        let ports: Vec<u16> = self.tunnels.lock().keys().copied().collect();
        for p in ports {
            if let Err(e) = self.stop_tunnel(p).await {
                tracing::warn!(port = p, "tunnel stop failed at exit: {}", e.message);
            }
        }
        self.tunnel_job.terminate();
    }
}

pub fn read_log_tail(path: &Path, tail: usize) -> Result<String> {
    let Ok(mut f) = std::fs::File::open(path) else {
        return Ok("(Chưa có log — app này chưa được khởi động từ Multi-Agent Studio.)".into());
    };
    let size = f.metadata()?.len();
    let start = size.saturating_sub(MAX_LOG_READ);
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)?;
    let mut raw = String::from_utf8_lossy(&buf).into_owned();
    if start > 0 {
        if let Some(i) = raw.find('\n') {
            raw = raw[i + 1..].to_string();
        }
    }
    let lines: Vec<&str> = raw.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    Ok(lines[lines.len().saturating_sub(tail)..].join("\n"))
}

static TFM: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)<TargetFrameworks?>([^<]+)</TargetFrameworks?>").unwrap());

pub fn find_net8_project(dir: &Path) -> Result<PathBuf> {
    let projects: Vec<PathBuf> = std::fs::read_dir(dir)?.flatten().map(|e| e.path()).filter(|p| p.extension().map(|e| e.eq_ignore_ascii_case("csproj")).unwrap_or(false)).collect();
    if projects.len() > 1 {
        fail!("AMBIGUOUS", "Có nhiều file .csproj trong \"{}\"; hãy đặt thư mục app trỏ đúng project cần build.", dir.display());
    }
    let Some(p) = projects.into_iter().next() else { fail!("NOT_FOUND", "Không tìm thấy file .csproj trong \"{}\".", dir.display()) };
    let content = std::fs::read_to_string(&p)?;
    let ok = TFM.captures_iter(&content).flat_map(|c| c[1].split(';').map(|s| s.trim().to_string()).collect::<Vec<_>>()).any(|f| f == "net8.0");
    if !ok {
        fail!("UNSUPPORTED", "Project \"{}\" không target net8.0.", p.file_name().unwrap().to_string_lossy());
    }
    Ok(p)
}

pub fn find_solution_upwards(dir: &Path) -> Result<PathBuf> {
    let mut cur = mas_core::paths::dunce_canon(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut local: HashSet<String> = std::fs::read_dir(&cur)?
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            p.extension().filter(|x| x.eq_ignore_ascii_case("csproj")).and(p.file_stem().map(|s| s.to_string_lossy().to_string()))
        })
        .collect();
    if let Some(n) = cur.file_name() {
        local.insert(n.to_string_lossy().into());
    }
    loop {
        let sols: Vec<PathBuf> = std::fs::read_dir(&cur)
            .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().map(|e| e.eq_ignore_ascii_case("sln") || e.eq_ignore_ascii_case("slnx")).unwrap_or(false)).collect())
            .unwrap_or_default();
        match sols.len() {
            1 => return Ok(sols[0].clone()),
            n if n > 1 => {
                let m: Vec<&PathBuf> = sols.iter().filter(|s| s.file_stem().map(|x| local.contains(&x.to_string_lossy().to_string())).unwrap_or(false)).collect();
                if m.len() == 1 {
                    return Ok(m[0].clone());
                }
                fail!("AMBIGUOUS", "Có nhiều file solution trong \"{}\", không xác định được solution chính.", cur.display());
            }
            _ => {}
        }
        match cur.parent() {
            Some(p) if p != cur => cur = p.to_path_buf(),
            _ => break,
        }
    }
    fail!("NOT_FOUND", "Không tìm thấy file .sln hoặc .slnx từ thư mục \"{}\" trở lên.", dir.display())
}

pub fn share_info(app_name: &str, group: &str, port: u16, url: Option<&str>) -> Value {
    let mut ips: Vec<String> = Vec::new();
    if let Ok(ifs) = if_addrs::get_if_addrs() {
        for i in ifs {
            let lname = i.name.to_lowercase();
            if lname.contains("vethernet") || lname.contains("loopback") || i.is_loopback() {
                continue;
            }
            if let std::net::IpAddr::V4(v4) = i.ip() {
                if !v4.is_link_local() {
                    ips.push(v4.to_string());
                }
            }
        }
    }
    let private = |ip: &str| {
        ip.starts_with("192.168.") || ip.starts_with("10.") || {
            let mut p = ip.split('.');
            p.next() == Some("172") && p.next().and_then(|x| x.parse::<u8>().ok()).map(|n| (16..=31).contains(&n)).unwrap_or(false)
        }
    };
    let lan = ips.iter().find(|ip| private(ip)).or(ips.first()).cloned().unwrap_or_else(|| "localhost".into());
    let ts = ips.iter().find(|ip| ip.starts_with("100.")).cloned();
    let scheme = if url.map(|u| u.to_lowercase().starts_with("https:")).unwrap_or(false) { "https" } else { "http" };
    let p = if port == 0 { 5173 } else { port };
    let lan_url = format!("{scheme}://{lan}:{p}");
    let ts_url = ts.as_ref().map(|t| format!("{scheme}://{t}:{p}"));
    let g = if !group.is_empty() && group != "Khác (đang chạy)" { group } else { app_name };
    let mut lines = vec![format!("Chào bạn, link test {g} ({app_name}):"), format!("👉 {lan_url}")];
    if let Some(t) = &ts_url {
        lines.push(format!("🌐 Link Tailscale VPN: {t}"));
    }
    if scheme == "https" {
        lines.push(String::new());
        lines.push(format!("Lưu ý (chỉ lần đầu khi mở link HTTPS tự ký): chọn \"Nâng cao\" (Advanced) -> \"Tiếp tục truy cập {lan} (không an toàn)\"."));
    }
    json!({ "group": g, "appName": app_name, "lanIp": lan, "tailscaleIp": ts, "lanUrl": lan_url, "tailscaleUrl": ts_url, "messageTemplate": lines.join("\n") })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, dir: &str, start: &str) -> AppConfig {
        AppConfig { id: id.into(), name: id.into(), kind: "backend".into(), dir: dir.into(), start: start.into(), ..Default::default() }
    }

    fn proc(pid: u32, ppid: Option<u32>, cmd: &str) -> Proc {
        Proc { pid, ppid, name: "node.exe".into(), exe: r"C:\nodejs\node.exe".into(), cmd: cmd.into(), start_ms: 1_000_000, ..Default::default() }
    }

    fn snap(ps: Vec<Proc>) -> Snapshot {
        let mut s = Snapshot::default();
        for p in ps {
            if let Some(pp) = p.ppid {
                s.children.entry(pp).or_default().push(p.pid);
            }
            s.by_pid.insert(p.pid, p);
        }
        s
    }

    #[test]
    fn stop_sweep_spares_user_watchers() {
        let dir = r"d:\proj\web";
        let cmd = r"node d:\proj\web\node_modules\vite\bin\vite.js";
        let mut shell = proc(10, None, "pwsh.exe");
        shell.start_ms = 500_000;
        let mut old_orphan = proc(11, Some(999), cmd);
        old_orphan.start_ms = 900_000; // started before our run
        let user_watcher = proc(12, Some(10), cmd); // live parent terminal
        let leftover = proc(13, Some(998), cmd); // our run's child, launcher killed
        let s = snap(vec![shell, old_orphan, user_watcher, leftover]);
        assert_eq!(orphan_leftovers(&s, dir, &[], &[], 1, 1_000_000), vec![13]);
    }

    #[test]
    fn boundary_and_tokens() {
        assert!(dir_boundary_match(r"node c:\src\web\vite.js", r"c:\src\web"));
        assert!(!dir_boundary_match(r"node c:\src\web2\vite.js", r"c:\src\web"));
        assert_eq!(start_tokens("npm run dev -- --host admin"), vec!["--", "--host", "admin"]);
    }

    #[test]
    fn ownership_rules() {
        let a = app("web", r"C:\src\web", "npm run dev");
        let admin = app("admin", r"C:\src\web\admin", "npm run dev");
        let all = vec![a.clone(), admin.clone()];
        let s = snap(vec![proc(10, None, r"node C:\src\web\node_modules\vite.js"), proc(11, None, r"node C:\src\web\admin\vite.js")]);
        assert!(owned_by(&a, s.get(10).unwrap(), None, &s, &all));
        assert!(!owned_by(&a, s.get(11).unwrap(), None, &s, &all), "sub-app folder belongs to the sub-app");
        assert!(owned_by(&admin, s.get(11).unwrap(), None, &s, &all));
        // Verified pid record: children count even outside the folder.
        let s2 = snap(vec![proc(20, None, "cmd /c npm run dev"), proc(21, Some(20), "node somewhere-else.js")]);
        let rec = PidRecord { pid: 20, process_creation_ms: Some(1_000_500), ..Default::default() };
        assert!(owned_by(&a, s2.get(21).unwrap(), Some(&rec), &s2, &all));
        let stale = PidRecord { pid: 20, process_creation_ms: Some(9_999_999), ..Default::default() };
        assert!(verify_pid(Some(&stale), &s2, "").is_none(), "reused pid must not match");
    }

    #[test]
    fn same_folder_siblings_need_unique_tokens() {
        let api = app("api", r"C:\src\svc", "dotnet run --launch-profile api");
        let worker = app("worker", r"C:\src\svc", "dotnet run --launch-profile worker");
        let all = vec![api.clone(), worker.clone()];
        let s = snap(vec![proc(1, None, r"dotnet C:\src\svc\bin\x.dll --launch-profile worker")]);
        assert!(owned_by(&worker, s.get(1).unwrap(), None, &s, &all));
        assert!(!owned_by(&api, s.get(1).unwrap(), None, &s, &all));
    }

    #[test]
    fn log_tail_and_share() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.log");
        std::fs::write(&p, (1..=50).map(|i| format!("line{i}\r\n")).collect::<String>()).unwrap();
        let t = read_log_tail(&p, 10).unwrap();
        assert!(t.starts_with("line42") && !t.contains('\r'));
        assert!(read_log_tail(&d.path().join("none.log"), 10).unwrap().contains("Chưa có log"));
        let s = share_info("Web", "SHOP", 5173, Some("https://localhost:5173"));
        assert!(s["lanUrl"].as_str().unwrap().starts_with("https://"));
        assert!(s["messageTemplate"].as_str().unwrap().contains("Nâng cao"));
    }

    #[test]
    fn net8_and_solution_lookup() {
        let d = tempfile::tempdir().unwrap();
        let api = d.path().join("src").join("Api");
        std::fs::create_dir_all(&api).unwrap();
        std::fs::write(api.join("Api.csproj"), "<TargetFramework>net8.0</TargetFramework>").unwrap();
        std::fs::write(d.path().join("All.sln"), "").unwrap();
        assert!(find_net8_project(&api).is_ok());
        assert!(find_solution_upwards(&api).unwrap().ends_with("All.sln"));
        std::fs::write(api.join("Api.csproj"), "<TargetFramework>net6.0</TargetFramework>").unwrap();
        assert_eq!(find_net8_project(&api).unwrap_err().code, "UNSUPPORTED");
    }
}
