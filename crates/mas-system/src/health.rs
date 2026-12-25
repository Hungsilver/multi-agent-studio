//! Computer health: live load, Windows checks, junk clean-up, startup apps.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use mas_core::{fail, AppError, Args, Result, Router};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sysinfo::{Disks, Networks, Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use winreg::enums::{RegType, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
use winreg::{RegKey, RegValue, HKEY};

// ---------------------------------------------------------------- live load

/// Ending one of these crashes or signs out of Windows, or closes this app's own window (WebView2).
const PROTECTED: &[&str] = &[
    "system", "idle", "system idle process", "registry", "memory compression", "secure system", "smss", "csrss", "wininit", "winlogon", "services",
    "lsass", "lsaiso", "svchost", "dwm", "fontdrvhost", "sihost", "msmpeng", "explorer", "msedgewebview2",
];
const TOP: usize = 10;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    pub mount: String,
    pub name: String,
    pub total: u64,
    pub free: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcGroup {
    pub name: String,
    pub pids: Vec<u32>,
    /// Percent of the whole machine.
    pub cpu: f32,
    pub memory: u64,
    pub protected: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub cpu: f32,
    pub cpu_name: String,
    pub cores: usize,
    pub mem_used: u64,
    pub mem_total: u64,
    pub uptime_secs: u64,
    /// Bytes per second since the previous snapshot; `None` on the first one.
    pub net_down: Option<u64>,
    pub net_up: Option<u64>,
    pub drives: Vec<Drive>,
    pub processes: Vec<ProcGroup>,
}

struct Sampler {
    sys: System,
    nets: Networks,
    last: Option<Instant>,
}

static SAMPLER: Lazy<Mutex<Sampler>> = Lazy::new(|| Mutex::new(Sampler { sys: System::new(), nets: Networks::new_with_refreshed_list(), last: None }));

fn short_name(name: &str) -> String {
    if name.to_ascii_lowercase().ends_with(".exe") { name[..name.len() - 4].to_string() } else { name.to_string() }
}

fn is_protected(name: &str) -> bool {
    PROTECTED.contains(&name.to_lowercase().as_str())
}

/// This app and everything that started it.
fn own_chain(sys: &System) -> Vec<u32> {
    let mut out = vec![];
    let mut cur = Some(Pid::from_u32(std::process::id()));
    while let Some(p) = cur.filter(|p| !out.contains(&p.as_u32())) {
        out.push(p.as_u32());
        cur = sys.process(p).and_then(|x| x.parent());
    }
    out
}

/// The heaviest groups by CPU and by memory.
fn heaviest(mut groups: Vec<ProcGroup>) -> Vec<ProcGroup> {
    groups.sort_by(|a, b| b.memory.cmp(&a.memory));
    let mut rest = groups.split_off(groups.len().min(TOP));
    rest.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
    groups.extend(rest.into_iter().filter(|g| g.cpu > 0.0).take(TOP));
    groups
}

fn refresh_processes(sys: &mut System) {
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::new().with_cpu().with_memory());
}

/// Cloud drives such as Google Drive are not disks: they repeat the numbers of the disk that holds their cache.
fn is_disk(mount: &str) -> bool {
    use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;
    let name: Vec<u16> = mount.encode_utf16().chain([0]).collect();
    let mut buf = [0u16; 512];
    // SAFETY: `name` is null-terminated and `buf` is passed with its real length.
    let n = unsafe { QueryDosDeviceW(name.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    n == 0 || String::from_utf16_lossy(&buf[..n.min(buf.len())]).starts_with(r"\Device\HarddiskVolume")
}

pub fn snapshot() -> Snapshot {
    let mut g = SAMPLER.lock();
    let Sampler { sys, nets, last } = &mut *g;
    sys.refresh_cpu_usage();
    sys.refresh_memory();
    refresh_processes(sys);
    nets.refresh();
    let secs = last.replace(Instant::now()).map(|t| t.elapsed().as_secs_f64()).filter(|s| *s > 0.2);
    let rate = |bytes: u64| secs.map(|s| (bytes as f64 / s) as u64);
    // The busiest adapter: virtual adapters repeat the traffic of the real one.
    let (down, up) = nets.iter().map(|(_, n)| (n.received(), n.transmitted())).max_by_key(|(d, u)| d + u).unwrap_or((0, 0));

    let cores = sys.cpus().len().max(1);
    let own = own_chain(sys);
    let mut by_name: HashMap<String, ProcGroup> = HashMap::new();
    for (pid, p) in sys.processes() {
        let name = short_name(&p.name().to_string_lossy());
        if pid.as_u32() == 0 || name.is_empty() {
            continue;
        }
        let e = by_name.entry(name.to_lowercase()).or_insert_with(|| ProcGroup { protected: is_protected(&name), name, pids: vec![], cpu: 0.0, memory: 0 });
        e.cpu += p.cpu_usage() / cores as f32;
        e.memory += p.memory();
        e.protected |= own.contains(&pid.as_u32());
        e.pids.push(pid.as_u32());
    }
    let mut drives = Disks::new_with_refreshed_list()
        .iter()
        .filter(|d| d.total_space() > 0 && !d.is_removable())
        .map(|d| Drive {
            mount: d.mount_point().to_string_lossy().trim_end_matches('\\').to_string(),
            name: d.name().to_string_lossy().into(),
            total: d.total_space(),
            free: d.available_space(),
        })
        .filter(|d| is_disk(&d.mount))
        .collect::<Vec<_>>();
    drives.sort_by(|a, b| a.mount.cmp(&b.mount));
    drives.dedup_by(|a, b| a.mount == b.mount);
    Snapshot {
        cpu: sys.global_cpu_usage(),
        cpu_name: sys.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default(),
        cores,
        mem_used: sys.used_memory(),
        mem_total: sys.total_memory(),
        uptime_secs: System::uptime(),
        net_down: rate(down),
        net_up: rate(up),
        drives,
        processes: heaviest(by_name.into_values().collect()),
    }
}

/// Ends the given processes, but only those that still carry `name`: Windows reuses process ids.
pub fn end_processes(name: &str, pids: &[u32]) -> Result<u32> {
    if is_protected(name) {
        fail!("PROTECTED", "{name} là tiến trình Windows hoặc Studio đang cần, không thể kết thúc.");
    }
    let mut sys = System::new();
    refresh_processes(&mut sys);
    let own = own_chain(&sys);
    let targets: Vec<_> = pids
        .iter()
        .filter_map(|p| sys.process(Pid::from_u32(*p)))
        .filter(|p| short_name(&p.name().to_string_lossy()).eq_ignore_ascii_case(name))
        .collect();
    if targets.iter().any(|p| own.contains(&p.pid().as_u32())) {
        fail!("PROTECTED", "{name} đang chạy chính Studio, không thể kết thúc.");
    }
    if targets.is_empty() {
        fail!("NOT_FOUND", "{name} đã đóng từ trước.");
    }
    let ended = targets.iter().filter(|p| p.kill()).count() as u32;
    if ended == 0 {
        fail!("DENIED", "Windows không cho kết thúc {name}. Có thể cần chạy Studio bằng quyền quản trị.");
    }
    Ok(ended)
}

// ---------------------------------------------------------------- Windows checks

/// Everything here is read-only and works without admin rights; a missing value means Windows did not answer.
const CHECKS_PS: &str = r#"
$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue'
[Console]::OutputEncoding=[Text.Encoding]::UTF8
$r=@{}
try{$d=Get-CimInstance -Namespace root/Microsoft/Windows/Defender MSFT_MpComputerStatus
 $r.defender=@{realtime=[bool]$d.RealTimeProtectionEnabled;signatureAgeDays=[int]$d.AntivirusSignatureAge}}catch{}
try{$r.antivirus=@(Get-CimInstance -Namespace root/SecurityCenter2 AntiVirusProduct|%{@{name=$_.displayName;on=((($_.productState -shr 12) -band 0xF) -eq 1)}})}catch{}
try{$r.firewallOff=@(Get-CimInstance -Namespace root/StandardCimv2 MSFT_NetFirewallProfile -Filter 'Enabled=0'|%{[string]$_.Name})}catch{}
try{$r.disks=@(Get-CimInstance -Namespace root/Microsoft/Windows/Storage MSFT_PhysicalDisk|%{@{name=[string]$_.FriendlyName;health=[int]$_.HealthStatus}})}catch{}
try{$b=Get-CimInstance Win32_Battery|select -First 1
 if($b){$full=(Get-CimInstance -Namespace root/wmi BatteryFullChargedCapacity|select -First 1).FullChargedCapacity
 $design=$null;try{$design=(Get-CimInstance -Namespace root/wmi BatteryStaticData|select -First 1).DesignedCapacity}catch{}
 $r.battery=@{percent=[int]$b.EstimatedChargeRemaining;charging=($b.BatteryStatus -ne 1);healthPercent=$(if($design -and $full){[int][Math]::Min(100,100*$full/$design)}else{$null})}}}catch{}
try{$t=(Get-CimInstance Win32_PerfFormattedData_Counters_ThermalZoneInformation|measure HighPrecisionTemperature -Maximum).Maximum
 if($t -gt 2832){$r.temperatureC=[int]($t/10-273.15)}}catch{}
$r|ConvertTo-Json -Depth 4 -Compress
"#;

fn reboot_pending() -> bool {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    [
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending",
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired",
    ]
    .iter()
    .any(|k| hklm.open_subkey(k).is_ok())
}

pub async fn checks() -> Result<Value> {
    let mut cmd = mas_proc::command("powershell.exe");
    cmd.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", CHECKS_PS]);
    let out = mas_proc::run_capture(cmd, None, None, Duration::from_secs(40), 1 << 20).await?;
    let mut v: Value = serde_json::from_str(out.stdout_str().trim_start_matches('\u{feff}').trim())
        .map_err(|_| AppError::new("CHECK_FAILED", "Windows không trả lời phần kiểm tra bảo vệ."))?;
    v["rebootPending"] = reboot_pending().into();
    Ok(v)
}

/// Windows' own screens for what the app must not change itself.
fn settings_uri(page: &str) -> Option<&'static str> {
    Some(match page {
        "update" => "ms-settings:windowsupdate",
        "security" => "windowsdefender:",
        "storage" => "ms-settings:storagesense",
        "battery" => "ms-settings:batterysaver",
        _ => return None,
    })
}

// ---------------------------------------------------------------- clean-up

/// Recent files may belong to a running installer or program.
const MIN_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
const RECYCLE_BIN: &str = "recycle";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Junk {
    pub id: &'static str,
    pub bytes: u64,
    pub files: u64,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cleaned {
    pub bytes: u64,
    pub files: u64,
    /// In use or not permitted: left in place.
    pub skipped: u64,
}

/// `TMP` can point anywhere. Only a folder called Temp (or a numbered session folder inside one) is safe to empty.
fn is_temp_folder(p: &Path) -> bool {
    let named = |p: &Path| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("temp") || n.eq_ignore_ascii_case("tmp"));
    let numbered = p.file_name().is_some_and(|n| n.to_string_lossy().chars().all(|c| c.is_ascii_digit()));
    named(p) || (numbered && p.parent().is_some_and(named))
}

/// Folder and minimum age of each group. Caches are safe at any age: their tools download again.
fn junk_dirs(id: &str) -> Vec<(PathBuf, Duration)> {
    let local = |p: &str| dirs::data_local_dir().map(|d| d.join(p));
    let list = match id {
        "temp" => vec![Some((std::env::temp_dir(), MIN_AGE)).filter(|(d, _)| is_temp_folder(d)), std::env::var_os("windir").map(|r| (Path::new(&r).join("Temp"), MIN_AGE))],
        "dumps" => vec![local("CrashDumps").map(|p| (p, Duration::ZERO)), local(r"Microsoft\Windows\WER\ReportArchive").map(|p| (p, Duration::ZERO))],
        "packages" => vec![local(r"npm-cache\_cacache").map(|p| (p, Duration::ZERO)), local(r"pip\cache").map(|p| (p, Duration::ZERO))],
        _ => vec![],
    };
    list.into_iter().flatten().collect()
}

/// Calls `f` for each file old enough. Never enters links or junctions: they lead outside the folder.
fn walk_old(dir: &Path, min_age: Duration, now: SystemTime, f: &mut dyn FnMut(&Path, u64)) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        // On Windows this is the entry itself, not the target of a link.
        let Ok(m) = e.metadata() else { continue };
        if is_link(&m) {
            continue;
        }
        if m.is_dir() {
            walk_old(&e.path(), min_age, now, f);
            continue;
        }
        // Copied files keep an old "modified" date, so the creation date counts too.
        let newest = [m.modified().ok(), m.created().ok()].into_iter().flatten().max();
        if newest.and_then(|t| now.duration_since(t).ok()).is_some_and(|age| age >= min_age) {
            f(&e.path(), m.len());
        }
    }
}

fn is_link(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const REPARSE_POINT: u32 = 0x400;
    m.file_attributes() & REPARSE_POINT != 0
}

fn is_real_dir(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !is_link(&m))
}

/// `remove_dir` refuses folders that still hold something, so only empty ones go.
fn remove_empty_dirs(dir: &Path, min_age: Duration, now: SystemTime) {
    for p in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| is_real_dir(p)) {
        let old = std::fs::metadata(&p).and_then(|m| m.created()).is_ok_and(|t| now.duration_since(t).is_ok_and(|a| a >= min_age));
        remove_empty_dirs(&p, min_age, now);
        if old {
            let _ = std::fs::remove_dir(&p);
        }
    }
}

fn clean_dir(dir: &Path, min_age: Duration, now: SystemTime, out: &mut Cleaned) {
    if !is_real_dir(dir) {
        return;
    }
    walk_old(dir, min_age, now, &mut |p, len| match std::fs::remove_file(p) {
        Ok(()) => {
            out.bytes += len;
            out.files += 1;
        }
        Err(_) => out.skipped += 1,
    });
    remove_empty_dirs(dir, min_age, now);
}

fn recycle_bin() -> (u64, u64) {
    use windows_sys::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
    let mut i = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, i64Size: 0, i64NumItems: 0 };
    // SAFETY: `i` is a valid, correctly sized out-parameter; a null path means all drives.
    let hr = unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut i) };
    if hr == 0 { ({ i.i64Size } as u64, { i.i64NumItems } as u64) } else { (0, 0) }
}

fn empty_recycle_bin(out: &mut Cleaned) {
    use windows_sys::Win32::UI::Shell::{SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND};
    let before = recycle_bin();
    if before.1 == 0 {
        return;
    }
    // SAFETY: null window and null path (all drives) are allowed.
    unsafe { SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) };
    let after = recycle_bin();
    out.bytes += before.0.saturating_sub(after.0);
    out.files += before.1.saturating_sub(after.1);
    out.skipped += after.1;
}

pub fn scan_junk() -> Vec<Junk> {
    let now = SystemTime::now();
    let mut out: Vec<Junk> = ["temp", "dumps", "packages"]
        .into_iter()
        .map(|id| {
            let mut j = Junk { id, bytes: 0, files: 0 };
            for (dir, age) in junk_dirs(id).into_iter().filter(|(d, _)| is_real_dir(d)) {
                walk_old(&dir, age, now, &mut |_, len| {
                    j.bytes += len;
                    j.files += 1;
                });
            }
            j
        })
        .collect();
    let (bytes, files) = recycle_bin();
    out.push(Junk { id: RECYCLE_BIN, bytes, files });
    out
}

pub fn clean_junk(ids: &[String]) -> Cleaned {
    let now = SystemTime::now();
    let mut out = Cleaned::default();
    for id in ids {
        if id == RECYCLE_BIN {
            empty_recycle_bin(&mut out);
        }
        for (dir, age) in junk_dirs(id) {
            clean_dir(&dir, age, now, &mut out);
        }
    }
    out
}

// ---------------------------------------------------------------- startup apps

const RUN: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
const RUN32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
/// Where Task Manager keeps its on/off switch; the Run entry itself is never touched.
const APPROVED: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StartupSource {
    UserRun,
    MachineRun,
    MachineRun32,
    UserFolder,
    MachineFolder,
}

impl StartupSource {
    const ALL: [Self; 5] = [Self::UserRun, Self::MachineRun, Self::MachineRun32, Self::UserFolder, Self::MachineFolder];
    fn hive(self) -> HKEY {
        if matches!(self, Self::UserRun | Self::UserFolder) { HKEY_CURRENT_USER } else { HKEY_LOCAL_MACHINE }
    }
    fn approved(self) -> String {
        let leaf = match self {
            Self::UserRun | Self::MachineRun => "Run",
            Self::MachineRun32 => "Run32",
            Self::UserFolder | Self::MachineFolder => "StartupFolder",
        };
        format!(r"{APPROVED}\{leaf}")
    }
    /// `(name, command)` of every entry.
    fn entries(self) -> Vec<(String, String)> {
        let run = match self {
            Self::UserRun | Self::MachineRun => RUN,
            Self::MachineRun32 => RUN32,
            Self::UserFolder | Self::MachineFolder => {
                let base = if self == Self::UserFolder { dirs::config_dir() } else { std::env::var_os("ProgramData").map(PathBuf::from) };
                let Some(dir) = base.map(|b| b.join(r"Microsoft\Windows\Start Menu\Programs\Startup")) else { return vec![] };
                return std::fs::read_dir(dir)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path().to_string_lossy().into_owned()))
                    .filter(|(n, _)| !n.eq_ignore_ascii_case("desktop.ini"))
                    .collect();
            }
        };
        let Ok(k) = RegKey::predef(self.hive()).open_subkey_with_flags(run, KEY_READ) else { return vec![] };
        k.enum_values().flatten().map(|(n, v)| (n, v.to_string())).filter(|(n, _)| !n.is_empty()).collect()
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupApp {
    pub name: String,
    pub command: String,
    pub source: StartupSource,
    pub enabled: bool,
}

/// An odd first byte means "off"; no value at all means "on".
fn approved_on(v: Option<&[u8]>) -> bool {
    v.and_then(|b| b.first()).is_none_or(|b| b & 1 == 0)
}

fn approved_value(on: bool) -> Vec<u8> {
    let mut v = vec![0u8; 12];
    v[0] = if on { 2 } else { 3 };
    if !on {
        // When it was turned off, as a Windows file time: Task Manager writes the same.
        let since_1970 = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
        let ticks = (since_1970.as_nanos() / 100) as u64 + 116_444_736_000_000_000;
        v[4..].copy_from_slice(&ticks.to_le_bytes());
    }
    v
}

pub fn startup_apps() -> Vec<StartupApp> {
    let mut out = vec![];
    for source in StartupSource::ALL {
        let approved = RegKey::predef(source.hive()).open_subkey_with_flags(source.approved(), KEY_READ).ok();
        for (name, command) in source.entries() {
            let state = approved.as_ref().and_then(|k| k.get_raw_value(&name).ok());
            out.push(StartupApp { enabled: approved_on(state.as_ref().map(|v| v.bytes.as_slice())), name, command, source });
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

pub fn set_startup(source: StartupSource, name: &str, enabled: bool) -> Result<()> {
    if !source.entries().iter().any(|(n, _)| n == name) {
        fail!("NOT_FOUND", "{name} không còn trong danh sách khởi động.");
    }
    RegKey::predef(source.hive())
        .create_subkey(source.approved())
        .and_then(|(k, _)| k.set_raw_value(name, &RegValue { bytes: approved_value(enabled), vtype: RegType::REG_BINARY }))
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied => AppError::new("DENIED", format!("{name} được cài cho mọi người dùng. Hãy chạy Studio bằng quyền quản trị để đổi.")),
            _ => e.into(),
        })
}

pub fn routes(r: &mut Router) {
    r.add("getHealthSnapshot", |_a: Args| async { Ok(tokio::task::spawn_blocking(snapshot).await?) });
    r.add("getHealthChecks", |_a: Args| async { checks().await });
    r.add("endProcesses", |a: Args| async move {
        let (name, pids): (String, Vec<u32>) = (a.get(0)?, a.get(1)?);
        tokio::task::spawn_blocking(move || end_processes(&name, &pids)).await?
    });
    r.add("getFolderSizes", |a: Args| async move {
        let (path, restart): (String, Option<bool>) = (a.get(0)?, a.opt(1)?);
        tokio::task::spawn_blocking(move || crate::folders::folder_sizes(&path, restart.unwrap_or(false))).await?
    });
    r.add("stopFolderScan", |_a: Args| async {
        crate::folders::stop_scan();
        Ok(())
    });
    r.add("scanJunk", |_a: Args| async { Ok(tokio::task::spawn_blocking(scan_junk).await?) });
    r.add("cleanJunk", |a: Args| async move {
        let ids: Vec<String> = a.get(0)?;
        Ok(tokio::task::spawn_blocking(move || clean_junk(&ids)).await?)
    });
    r.add("listStartupApps", |_a: Args| async { Ok(tokio::task::spawn_blocking(startup_apps).await?) });
    r.add("setStartupApp", |a: Args| async move {
        let (source, name, on): (StartupSource, String, bool) = (a.get(0)?, a.get(1)?, a.get(2)?);
        tokio::task::spawn_blocking(move || set_startup(source, &name, on)).await?
    });
    r.add("openWindowsSettings", |a: Args| async move {
        let page: String = a.get(0)?;
        let uri = settings_uri(&page).ok_or_else(|| AppError::invalid("Trang cài đặt không hợp lệ"))?;
        std::process::Command::new("explorer.exe").arg(uri).spawn()?;
        Ok(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleaning_keeps_recent_files_and_never_follows_junctions() {
        let d = tempfile::tempdir().unwrap();
        let (junk, outside) = (d.path().join("junk"), d.path().join("outside"));
        std::fs::create_dir_all(junk.join("a/b")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(junk.join("a/b/old.tmp"), "12345").unwrap();
        std::fs::write(outside.join("keep.txt"), "x").unwrap();
        let ok = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(junk.join("link")).arg(&outside).output().unwrap();
        assert!(ok.status.success());

        let mut out = Cleaned::default();
        clean_dir(&junk, MIN_AGE, SystemTime::now(), &mut out);
        assert_eq!((out.files, out.skipped), (0, 0), "new files stay");
        assert!(junk.join("a/b/old.tmp").exists());

        // Eight days later the file is old. The folder reached through a junction is never touched.
        let later = SystemTime::now() + MIN_AGE + Duration::from_secs(86_400);
        clean_dir(&junk, MIN_AGE, later, &mut out);
        assert_eq!((out.files, out.bytes), (1, 5));
        assert!(!junk.join("a").exists(), "empty folders go too");
        assert!(outside.join("keep.txt").exists());

        clean_dir(&junk.join("link"), Duration::ZERO, later, &mut out);
        assert!(outside.join("keep.txt").exists(), "a root that is a junction is refused");
    }

    #[test]
    fn only_empties_folders_called_temp() {
        for p in [r"C:\Users\a\AppData\Local\Temp", r"D:\tmp\", r"C:\Users\a\AppData\Local\Temp\2"] {
            assert!(is_temp_folder(Path::new(p)), "{p}");
        }
        for p in [r"C:\", r"D:\Data", r"C:\Users\a", r"D:\2", r"D:\Temp\du-an"] {
            assert!(!is_temp_folder(Path::new(p)), "{p}");
        }
    }

    #[test]
    fn startup_switch_uses_task_manager_format() {
        assert!(approved_on(None));
        for (byte, on) in [(2, true), (6, true), (3, false), (7, false)] {
            assert_eq!(approved_on(Some(&[byte, 0, 0])), on);
        }
        for on in [true, false] {
            let v = approved_value(on);
            assert_eq!(v.len(), 12);
            assert_eq!(approved_on(Some(&v)), on);
        }
    }

    #[test]
    fn protects_windows_and_checks_the_name_before_ending() {
        for name in ["LSASS", "msedgewebview2"] {
            assert_eq!(end_processes(name, &[4]).unwrap_err().code, "PROTECTED");
        }
        let mut child = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        assert_eq!(end_processes("notepad", &[child.id()]).unwrap_err().code, "NOT_FOUND");
        assert!(child.try_wait().unwrap().is_none(), "still running");
        assert_eq!(end_processes("ping", &[child.id()]).unwrap(), 1);
        child.wait().unwrap();
        let own = short_name(&std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy());
        assert_eq!(end_processes(&own, &[std::process::id()]).unwrap_err().code, "PROTECTED");
    }

    #[test]
    fn heaviest_keeps_top_memory_and_busy_small_ones() {
        let g = |n: usize, cpu: f32, memory: u64| ProcGroup { name: n.to_string(), pids: vec![], cpu, memory, protected: false };
        let mut all: Vec<_> = (0..30).map(|i| g(i, 0.0, 1000 - i as u64)).collect();
        all.push(g(99, 50.0, 1));
        let top = heaviest(all);
        assert_eq!(top.len(), TOP + 1);
        assert_eq!(top.last().unwrap().name, "99");
    }

    #[test]
    fn snapshot_reads_this_machine() {
        let s = snapshot();
        assert!(s.mem_total > 0 && s.mem_used > 0 && s.cores > 0 && !s.processes.is_empty());
        assert!(s.drives.iter().any(|d| d.total >= d.free && d.total > 0));
    }
}
