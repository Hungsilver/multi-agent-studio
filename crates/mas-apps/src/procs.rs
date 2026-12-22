//! Process and port inspection using in-process `sysinfo` enumeration.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mas_core::{fail, Result};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

pub const SYSTEM_PROCS: &[&str] = &["System", "Idle", "svchost", "lsass", "services", "wininit", "spoolsv", "smss", "csrss", "winlogon"];

#[derive(Debug, Clone, Default)]
pub struct Proc {
    pub pid: u32,
    pub ppid: Option<u32>,
    /// File name with extension, e.g. `node.exe`.
    pub name: String,
    pub exe: String,
    pub cmd: String,
    pub start_ms: i64,
    pub mem: u64,
    /// Percent of the whole machine since the previous snapshot.
    pub cpu: f32,
}

impl Proc {
    pub fn short_name(&self) -> String {
        self.name.strip_suffix(".exe").or_else(|| self.name.strip_suffix(".EXE")).unwrap_or(&self.name).to_string()
    }
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub by_pid: HashMap<u32, Proc>,
    pub children: HashMap<u32, Vec<u32>>,
}

impl Snapshot {
    pub fn get(&self, pid: u32) -> Option<&Proc> {
        self.by_pid.get(&pid)
    }
    pub fn is_descendant(&self, pid: u32, ancestor: u32) -> bool {
        let mut cur = Some(pid);
        let mut seen = std::collections::HashSet::new();
        for _ in 0..16 {
            let Some(c) = cur else { return false };
            if c == ancestor {
                return true;
            }
            if !seen.insert(c) {
                return false;
            }
            cur = self.by_pid.get(&c).and_then(|p| p.ppid);
        }
        false
    }
    pub fn tree(&self, roots: &[u32]) -> Vec<u32> {
        let mut out = std::collections::HashSet::new();
        let mut stack: Vec<u32> = roots.to_vec();
        while let Some(p) = stack.pop() {
            if !self.by_pid.contains_key(&p) || !out.insert(p) {
                continue;
            }
            stack.extend(self.children.get(&p).cloned().unwrap_or_default());
        }
        out.into_iter().collect()
    }
}

static SYS: Lazy<Mutex<(System, Option<Instant>)>> = Lazy::new(|| Mutex::new((System::new(), None)));

/// Fresh process table (blocking; call from `spawn_blocking`).
pub fn snapshot() -> Snapshot {
    let mut g = SYS.lock();
    let kind = ProcessRefreshKind::new().with_cpu().with_memory().with_exe(UpdateKind::OnlyIfNotSet).with_cmd(UpdateKind::OnlyIfNotSet);
    g.0.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    g.1 = Some(Instant::now());
    let cores = g.0.cpus().len().max(1).max(std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)) as f32;
    let mut snap = Snapshot::default();
    for (pid, p) in g.0.processes() {
        let pid = pid.as_u32();
        let ppid = p.parent().map(|x| x.as_u32());
        let cmd = p.cmd().iter().map(|s| s.to_string_lossy()).collect::<Vec<_>>().join(" ");
        snap.by_pid.insert(
            pid,
            Proc {
                pid,
                ppid,
                name: p.name().to_string_lossy().into(),
                exe: p.exe().map(|e| e.to_string_lossy().to_string()).unwrap_or_default(),
                cmd,
                start_ms: p.start_time() as i64 * 1000,
                mem: p.memory(),
                cpu: p.cpu_usage() / cores,
            },
        );
        if let Some(pp) = ppid {
            snap.children.entry(pp).or_default().push(pid);
        }
    }
    snap
}

pub async fn snapshot_async() -> Snapshot {
    tokio::task::spawn_blocking(snapshot).await.unwrap_or_default()
}

pub fn is_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let mut s = System::new();
    s.refresh_processes(ProcessesToUpdate::Some(&[sysinfo::Pid::from_u32(pid)]), true);
    s.process(sysinfo::Pid::from_u32(pid)).is_some()
}

static LISTEN: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^\s*TCP\s+\S+:(\d+)\s+\S+\s+LISTENING\s+(\d+)").unwrap());

pub fn parse_netstat(out: &str) -> Vec<(u16, u32)> {
    out.lines().filter_map(|l| LISTEN.captures(l)).filter_map(|c| Some((c[1].parse().ok()?, c[2].parse().ok()?))).collect()
}

/// Listening TCP ports (IPv4 and IPv6) with their owning PID.
pub async fn listening_ports() -> Vec<(u16, u32)> {
    let run = |proto: &'static str| async move {
        let mut c = mas_proc::command("netstat.exe");
        c.args(["-ano", "-p", proto]);
        mas_proc::run_capture(c, None, None, Duration::from_secs(6), 8 * 1024 * 1024).await.map(|o| o.stdout_str()).unwrap_or_default()
    };
    let (a, b) = futures::join!(run("TCP"), run("TCPv6"));
    parse_netstat(&format!("{a}\n{b}"))
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Health {
    pub ok: bool,
    pub code: u16,
    pub ms: u64,
}

static HTTP: Lazy<reqwest::Client> = Lazy::new(|| {
    reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .expect("http client")
});

async fn probe(host: &str, https: bool, port: u16, timeout: Duration) -> Health {
    let url = format!("{}://{host}:{port}/", if https { "https" } else { "http" });
    let t = Instant::now();
    match HTTP.get(url).timeout(timeout).send().await {
        Ok(r) => {
            let code = r.status().as_u16();
            Health { ok: code > 0 && code < 500, code, ms: t.elapsed().as_millis() as u64 }
        }
        Err(_) => Health { ok: false, code: 0, ms: t.elapsed().as_millis() as u64 },
    }
}

/// Probe 127.0.0.1 and ::1 at the same time and take the first answer (Vite
/// often binds IPv6 loopback only, and a refused IPv4 connect on Windows
/// takes ~1 s of SYN retries).
pub async fn health(url: &str, port: u16) -> Health {
    if port == 0 {
        return Health::default();
    }
    let https = url.to_lowercase().starts_with("https:");
    let t = Duration::from_millis(2500);
    let v4 = Box::pin(probe("127.0.0.1", https, port, t));
    let v6 = Box::pin(probe("[::1]", https, port, t));
    match futures::future::select(v4, v6).await {
        futures::future::Either::Left((h, other)) | futures::future::Either::Right((h, other)) => {
            if h.code > 0 {
                h
            } else {
                let o = other.await;
                if o.code > 0 {
                    o
                } else {
                    h
                }
            }
        }
    }
}

/// Kill a process tree and wait until it is really gone.
pub async fn kill_tree(pid: u32) -> Result<()> {
    if pid <= 4 || !is_alive(pid) {
        return Ok(());
    }
    let tree = snapshot_async().await.tree(&[pid]);
    tokio::task::spawn_blocking(move || mas_proc::kill_tree(pid)).await?;
    tokio::task::spawn_blocking(move || {
        for p in tree {
            if p > 4 && is_alive(p) {
                let _ = mas_proc::terminate_pid(p);
            }
        }
    })
    .await?;
    for attempt in 0..20 {
        if !is_alive(pid) {
            return Ok(());
        }
        if attempt == 6 {
            let _ = tokio::task::spawn_blocking(move || mas_proc::terminate_pid(pid)).await;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    fail!("KILL_FAILED", "Tiến trình PID {pid} vẫn đang chạy sau khi yêu cầu dừng.")
}

fn win_dir() -> String {
    std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase()
}

pub fn is_system(p: &Proc) -> bool {
    p.pid <= 4 || SYSTEM_PROCS.contains(&p.short_name().as_str()) || p.exe.to_lowercase().starts_with(&format!("{}\\", win_dir()))
}

pub async fn stop_port_owner(port: u16) -> Result<String> {
    if port == 0 {
        fail!("INVALID_INPUT", "Port không hợp lệ: {port}");
    }
    let Some((_, owner)) = listening_ports().await.into_iter().find(|(p, _)| *p == port) else {
        return Ok(format!("Port {port} đã trống."));
    };
    let snap = snapshot_async().await;
    let proc = snap.get(owner).cloned().unwrap_or(Proc { pid: owner, name: "?".into(), ..Default::default() });
    let name = proc.short_name();
    if is_system(&proc) {
        fail!("SYSTEM_PROCESS", "Port {port} do Windows giữ ({name}, PID {owner}) — không tắt từ panel được.");
    }
    kill_tree(owner).await?;
    tokio::time::sleep(Duration::from_millis(500)).await;
    if listening_ports().await.iter().any(|(p, _)| *p == port) {
        fail!("PORT_BUSY", "Đã tắt {name} (PID {owner}) nhưng port {port} vẫn bị giữ.");
    }
    Ok(format!("Đã tắt {name} (PID {owner}) — port {port} đã trống."))
}

/// Shared handle so tests can swap the process source if needed.
pub type SnapshotFn = Arc<dyn Fn() -> Snapshot + Send + Sync>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netstat_parsing() {
        let out = "  Proto  Local Address  Foreign Address  State  PID\n  TCP    0.0.0.0:5173   0.0.0.0:0   LISTENING   1234\n  TCP    [::1]:7001   [::]:0   LISTENING   88\n  TCP 127.0.0.1:5000 127.0.0.1:1 ESTABLISHED 9\n";
        assert_eq!(parse_netstat(out), vec![(5173, 1234), (7001, 88)]);
    }

    #[test]
    fn snapshot_sees_self_and_tree() {
        let s = snapshot();
        let me = std::process::id();
        assert!(s.get(me).is_some());
        assert!(s.tree(&[me]).contains(&me));
        assert!(s.is_descendant(me, me));
    }

    #[tokio::test]
    async fn health_of_closed_port_is_not_ok() {
        let h = health("http://localhost", 1).await;
        assert!(!h.ok);
        assert_eq!(h.code, 0);
    }

    #[tokio::test]
    async fn kill_tree_stops_spawned_child() {
        let mut cmd = if cfg!(windows) {
            let mut c = std::process::Command::new("cmd.exe");
            c.args(["/C", "ping -n 30 127.0.0.1 >nul"]);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                c.creation_flags(mas_proc::CREATE_NO_WINDOW);
            }
            c
        } else {
            let mut c = std::process::Command::new("sleep");
            c.arg("30");
            c
        };
        let mut child = cmd
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn child");

        let pid = child.id();
        let start = Instant::now();
        let res = kill_tree(pid).await;
        let elapsed = start.elapsed();
        let _ = child.try_wait();
        if res.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        res.expect("kill_tree should succeed");
        assert!(!is_alive(pid), "process {pid} should no longer be alive");
        assert!(elapsed < Duration::from_secs(6), "kill_tree took too long: {elapsed:?}");
    }
}
