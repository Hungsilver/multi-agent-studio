//! "What takes the space?": sizes of everything directly inside a folder, readable while the scan runs.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;

use mas_core::{fail, Result};
use parking_lot::Mutex;
use serde::Serialize;

const SHOWN: usize = 40;
const WORKERS: usize = 6;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub bytes: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderSizes {
    pub path: String,
    pub total: u64,
    /// The largest ones, biggest first.
    pub entries: Vec<Entry>,
    /// Folders Windows did not let us read.
    pub denied: u64,
    pub done: bool,
}

struct Child {
    path: PathBuf,
    is_dir: bool,
    bytes: AtomicU64,
}

struct Scan {
    root: PathBuf,
    children: Vec<Child>,
    /// Folders still to read, with the child each one counts towards.
    queue: Mutex<Vec<(PathBuf, usize)>>,
    /// Queued folders plus the ones being read: zero means finished.
    pending: AtomicUsize,
    denied: AtomicU64,
    cancelled: AtomicBool,
}

static CURRENT: Mutex<Option<Arc<Scan>>> = Mutex::new(None);

/// Bytes on this disk: cloud files that were never downloaded take none.
fn local_size(m: &std::fs::Metadata) -> u64 {
    use std::os::windows::fs::MetadataExt;
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    if m.file_attributes() & (OFFLINE | RECALL_ON_DATA_ACCESS) != 0 { 0 } else { m.len() }
}

impl Scan {
    // shortcut: hard links are counted once per name, so C:\Windows reads a few GB too big; needs file ids to fix.
    fn new(root: &Path) -> Result<Self> {
        let mut s = Self { root: root.into(), children: vec![], queue: Mutex::default(), pending: AtomicUsize::new(0), denied: AtomicU64::new(0), cancelled: AtomicBool::new(false) };
        for e in std::fs::read_dir(root)?.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_symlink() {
                continue; // junctions lead to space counted elsewhere
            }
            if m.is_dir() {
                s.queue.get_mut().push((e.path(), s.children.len()));
            }
            s.children.push(Child { path: e.path(), is_dir: m.is_dir(), bytes: AtomicU64::new(if m.is_dir() { 0 } else { local_size(&m) }) });
        }
        s.pending = AtomicUsize::new(s.queue.get_mut().len());
        Ok(s)
    }

    fn work(&self) {
        while !self.cancelled.load(Relaxed) && self.pending.load(Relaxed) > 0 {
            let Some((dir, child)) = self.queue.lock().pop() else {
                std::thread::sleep(std::time::Duration::from_millis(1));
                continue;
            };
            let (mut bytes, mut dirs) = (0, vec![]);
            match std::fs::read_dir(&dir) {
                Ok(entries) => {
                    for e in entries.flatten() {
                        match e.metadata() {
                            Ok(m) if m.is_symlink() => {}
                            Ok(m) if m.is_dir() => dirs.push((e.path(), child)),
                            Ok(m) => bytes += local_size(&m),
                            Err(_) => {}
                        }
                    }
                }
                Err(_) => {
                    self.denied.fetch_add(1, Relaxed);
                }
            }
            self.children[child].bytes.fetch_add(bytes, Relaxed);
            // Counted before this folder is taken off, so nobody sees zero too early.
            self.pending.fetch_add(dirs.len(), Relaxed);
            self.queue.lock().append(&mut dirs);
            self.pending.fetch_sub(1, Relaxed);
        }
    }

    fn report(&self) -> FolderSizes {
        let done = self.pending.load(Relaxed) == 0;
        let mut entries: Vec<Entry> = self
            .children
            .iter()
            .map(|c| Entry {
                name: c.path.file_name().unwrap_or_default().to_string_lossy().into(),
                path: c.path.to_string_lossy().into(),
                is_dir: c.is_dir,
                bytes: c.bytes.load(Relaxed),
            })
            .collect();
        let total = entries.iter().map(|e| e.bytes).sum();
        entries.sort_by(|a, b| b.bytes.cmp(&a.bytes));
        entries.truncate(SHOWN);
        FolderSizes { path: self.root.to_string_lossy().into(), total, entries, denied: self.denied.load(Relaxed), done }
    }
}

/// Starts measuring `path`, or reports how far the running scan of it is. One scan at a time: a new path stops the old one.
pub fn folder_sizes(path: &str, restart: bool) -> Result<FolderSizes> {
    let root = Path::new(path);
    if !root.is_absolute() || !root.is_dir() {
        fail!("INVALID_INPUT", "Không mở được thư mục: {path}");
    }
    let mut current = CURRENT.lock();
    if let Some(s) = current.as_ref().filter(|s| !restart && s.root == root) {
        return Ok(s.report());
    }
    stop(&mut current);
    let scan = Arc::new(Scan::new(root)?);
    for _ in 0..WORKERS {
        let s = scan.clone();
        std::thread::spawn(move || s.work());
    }
    *current = Some(scan.clone());
    Ok(scan.report())
}

fn stop(current: &mut Option<Arc<Scan>>) {
    if let Some(s) = current.take() {
        s.cancelled.store(true, Relaxed);
    }
}

pub fn stop_scan() {
    stop(&mut CURRENT.lock());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_up_nested_folders_and_ignores_junctions() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..40 {
            let deep = d.path().join(format!("big/{i}/x/y"));
            std::fs::create_dir_all(&deep).unwrap();
            std::fs::write(deep.join("f"), [0; 100]).unwrap();
        }
        std::fs::create_dir(d.path().join("empty")).unwrap();
        std::fs::write(d.path().join("file.bin"), [0; 1500]).unwrap();
        let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(d.path().join("link")).arg(d.path().join("big")).output().unwrap();
        assert!(made.status.success());

        let path = d.path().to_str().unwrap();
        let mut r = folder_sizes(path, true).unwrap();
        for _ in 0..500 {
            if r.done {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            r = folder_sizes(path, false).unwrap();
        }
        assert!(r.done);
        assert_eq!((r.total, r.denied), (5500, 0));
        let got: Vec<_> = r.entries.iter().map(|e| (e.name.as_str(), e.bytes, e.is_dir)).collect();
        assert_eq!(got, [("big", 4000, true), ("file.bin", 1500, false), ("empty", 0, true)]);

        for bad in ["relative", "", r"C:\khong-co-thu-muc-nay"] {
            assert_eq!(folder_sizes(bad, false).unwrap_err().code, "INVALID_INPUT");
        }
    }
}
