//! Terminal module: ConPTY-backed shells streamed to the UI.
//!
//! Output is read on a dedicated thread per terminal, cut on UTF-8 boundaries,
//! and pushed through the core event bus (which batches per frame). Every
//! shell is placed in a job object so it dies with the app.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use mas_core::contracts::{PtyInfo, TerminalSpec, Terminals};
use mas_core::{fail, route, AppError, Ctx, Events, Module, Result, Router};
use mas_proc::JobGroup;
use parking_lot::Mutex;
use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PtyData<'a> {
    pty_id: &'a str,
    data: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PtyExit<'a> {
    pty_id: &'a str,
    exit_code: i64,
}

struct Session {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    killer: Box<dyn portable_pty::ChildKiller + Send + Sync>,
    pid: Option<u32>,
}

pub struct PtyManager {
    events: Events,
    sessions: Mutex<HashMap<String, Arc<Mutex<Session>>>>,
    job: JobGroup,
}

impl PtyManager {
    pub fn new(events: Events) -> Arc<Self> {
        Arc::new(Self { events, sessions: Mutex::default(), job: JobGroup::new() })
    }

    pub fn create(self: &Arc<Self>, spec: TerminalSpec) -> Result<PtyInfo> {
        let id = spec.id.clone().filter(|s| !s.is_empty()).unwrap_or_else(mas_core::new_id);
        if self.sessions.lock().contains_key(&id) {
            fail!("CONFLICT", "Terminal {id} đã tồn tại");
        }
        let cwd = if spec.cwd.is_dir() {
            spec.cwd.clone()
        } else {
            std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
        };
        let title = if spec.title.is_empty() { "PowerShell".to_string() } else { spec.title.clone() };

        let pty = native_pty_system()
            .openpty(PtySize { rows: 30, cols: 110, pixel_width: 0, pixel_height: 0 })
            .map_err(|e| AppError::new("PTY", format!("Không tạo được terminal: {e}")))?;

        let (program, args) = match &spec.program {
            Some(p) => (p.clone(), spec.args.clone()),
            None => ("powershell.exe".to_string(), vec!["-NoLogo".into(), "-NoExit".into()]),
        };
        let mut cmd = CommandBuilder::new(&program);
        cmd.args(&args);
        cmd.cwd(&cwd);
        cmd.env_clear();
        let unset: Vec<&str> = spec.env_unset.iter().map(String::as_str).collect();
        for (k, v) in mas_proc::enriched_env(&unset) {
            cmd.env(k, v);
        }
        cmd.env("TERM", "xterm-256color");

        let mut child = pty
            .slave
            .spawn_command(cmd)
            .map_err(|e| AppError::new("SPAWN", format!("Không khởi chạy được {program}: {e}")))?;
        drop(pty.slave);
        if let Some(pid) = child.process_id() {
            self.job.assign(pid);
        }
        let reader = pty.master.try_clone_reader().map_err(|e| AppError::new("PTY", e.to_string()))?;
        let writer = pty.master.take_writer().map_err(|e| AppError::new("PTY", e.to_string()))?;
        let pid = child.process_id();
        let session = Arc::new(Mutex::new(Session { master: pty.master, writer, killer: child.clone_killer(), pid }));
        self.sessions.lock().insert(id.clone(), session);

        let me = self.clone();
        let rid = id.clone();
        std::thread::Builder::new()
            .name(format!("pty-{id}"))
            .spawn(move || me.pump(rid, reader))
            .map_err(|e| AppError::internal(e.to_string()))?;
        // ConPTY does not signal EOF when the shell exits while the pseudo
        // console is open, so a waiter closes it once the child is gone.
        let me = self.clone();
        let wid = id.clone();
        std::thread::Builder::new()
            .name(format!("pty-wait-{id}"))
            .spawn(move || {
                let code = child.wait().map(|s| s.exit_code() as i64).unwrap_or(-1);
                // Let the reader drain what the shell printed last.
                std::thread::sleep(Duration::from_millis(150));
                me.sessions.lock().remove(&wid);
                me.events.emit("pty:exit", PtyExit { pty_id: &wid, exit_code: code });
            })
            .map_err(|e| AppError::internal(e.to_string()))?;

        Ok(PtyInfo { id, title, cwd: cwd.to_string_lossy().to_string(), backend: "conpty".into() })
    }

    fn pump(self: Arc<Self>, id: String, mut reader: Box<dyn Read + Send>) {
        let mut buf = vec![0u8; 32 * 1024];
        let mut carry: Vec<u8> = Vec::new();
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    carry.extend_from_slice(&buf[..n]);
                    let cut = utf8_boundary(&carry);
                    if cut > 0 {
                        let text = String::from_utf8_lossy(&carry[..cut]).into_owned();
                        carry.drain(..cut);
                        self.events.emit("pty:data", PtyData { pty_id: &id, data: text });
                    }
                }
            }
        }
        if !carry.is_empty() {
            self.events.emit("pty:data", PtyData { pty_id: &id, data: String::from_utf8_lossy(&carry).into_owned() });
        }
    }

    pub fn write(&self, id: &str, data: &str) {
        let s = self.sessions.lock().get(id).cloned();
        if let Some(s) = s {
            let mut g = s.lock();
            let _ = g.writer.write_all(data.as_bytes());
            let _ = g.writer.flush();
        }
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) {
        let s = self.sessions.lock().get(id).cloned();
        if let Some(s) = s {
            let _ = s.lock().master.resize(PtySize { rows: rows.max(5), cols: cols.max(20), pixel_width: 0, pixel_height: 0 });
        }
    }

    /// Ctrl+C first (interrupt without running what is typed), then kill.
    pub fn kill(&self, id: &str) {
        let s = self.sessions.lock().remove(id);
        if let Some(s) = s {
            {
                let mut g = s.lock();
                let _ = g.writer.write_all(b"\x03");
                let _ = g.writer.flush();
            }
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(120));
                let mut g = s.lock();
                if let Some(pid) = g.pid {
                    mas_proc::kill_tree(pid);
                }
                let _ = g.killer.kill();
            });
        }
    }

    pub fn kill_all(&self) {
        let ids: Vec<String> = self.sessions.lock().keys().cloned().collect();
        for id in ids {
            self.kill(&id);
        }
        self.job.terminate();
    }

    pub fn count(&self) -> usize {
        self.sessions.lock().len()
    }
}

/// Largest prefix length that ends on a complete UTF-8 sequence.
pub fn utf8_boundary(b: &[u8]) -> usize {
    let len = b.len();
    // Look back at most 3 bytes for an incomplete leading sequence.
    for back in 1..=3.min(len) {
        let byte = b[len - back];
        if byte & 0b1100_0000 == 0b1000_0000 {
            continue; // continuation byte, keep looking for the lead
        }
        let need = if byte & 0b1000_0000 == 0 {
            1
        } else if byte & 0b1110_0000 == 0b1100_0000 {
            2
        } else if byte & 0b1111_0000 == 0b1110_0000 {
            3
        } else if byte & 0b1111_1000 == 0b1111_0000 {
            4
        } else {
            1
        };
        return if need > back { len - back } else { len };
    }
    len
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct CreateOpts {
    id: Option<String>,
    #[serde(default)]
    cwd: String,
    title: Option<String>,
}

pub struct PtyModule {
    mgr: Arc<PtyManager>,
}

/// `Terminals` service handed to other modules.
struct TerminalService(Arc<PtyManager>);
impl Terminals for TerminalService {
    fn spawn(&self, spec: TerminalSpec) -> Result<PtyInfo> {
        self.0.create(spec)
    }
}

impl PtyModule {
    pub fn new(ctx: Arc<Ctx>) -> Arc<Self> {
        let mgr = PtyManager::new(ctx.events.clone());
        ctx.provide::<dyn Terminals>(Arc::new(TerminalService(mgr.clone())));
        Arc::new(Self { mgr })
    }
    pub fn manager(&self) -> &Arc<PtyManager> {
        &self.mgr
    }
}

#[mas_core::async_trait]
impl Module for PtyModule {
    fn id(&self) -> &'static str {
        "pty"
    }
    fn routes(self: Arc<Self>, r: &mut Router) {
        // The UI may only open plain shells; commands are never taken from the UI.
        route!(r, self, "createPty", |s, a| {
            let o: CreateOpts = a.get(0)?;
            s.mgr.create(TerminalSpec {
                id: o.id,
                cwd: PathBuf::from(o.cwd),
                title: o.title.unwrap_or_default(),
                ..Default::default()
            })
        });
        route!(r, self, "writePty", |s, a| {
            let (id, data): (String, String) = (a.get(0)?, a.get(1)?);
            s.mgr.write(&id, &data);
            Ok(())
        });
        route!(r, self, "resizePty", |s, a| {
            let (id, cols, rows): (String, u16, u16) = (a.get(0)?, a.get(1)?, a.get(2)?);
            s.mgr.resize(&id, cols, rows);
            Ok(())
        });
        route!(r, self, "killPty", |s, a| {
            let id: String = a.get(0)?;
            s.mgr.kill(&id);
            Ok(())
        });
        r.add("copyPtyText", |a: mas_core::Args| async move {
            let text: String = a.get(0)?;
            tokio::task::spawn_blocking(move || {
                arboard::Clipboard::new()
                    .and_then(|mut c| c.set_text(text))
                    .map_err(|e| AppError::new("CLIPBOARD", format!("Không ghi được clipboard: {e}")))
            })
            .await?
        });
    }
    async fn shutdown(&self) {
        self.mgr.kill_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_boundary_keeps_partial_sequences() {
        let s = "aé".as_bytes(); // 61 C3 A9
        assert_eq!(utf8_boundary(s), 3);
        assert_eq!(utf8_boundary(&s[..2]), 1);
        let emoji = "😀".as_bytes(); // 4 bytes
        assert_eq!(utf8_boundary(&emoji[..3]), 0);
        assert_eq!(utf8_boundary(emoji), 4);
        assert_eq!(utf8_boundary(b""), 0);
    }

    #[tokio::test]
    async fn shell_round_trip() {
        use parking_lot::Mutex as M;
        struct Sink(Arc<M<String>>, Arc<M<bool>>);
        impl mas_core::PushSink for Sink {
            fn push(&self, ch: &str, items: &[serde_json::Value]) {
                for it in items {
                    if ch == "pty:data" {
                        self.0.lock().push_str(it["data"].as_str().unwrap_or(""));
                    } else if ch == "pty:exit" {
                        *self.1.lock() = true;
                    }
                }
            }
        }
        let events = Events::new();
        let out = Arc::new(M::new(String::new()));
        let exited = Arc::new(M::new(false));
        events.add_sink(Arc::new(Sink(out.clone(), exited.clone())));
        let mgr = PtyManager::new(events);
        let info = mgr
            .create(TerminalSpec {
                cwd: std::env::temp_dir(),
                program: Some("cmd.exe".into()),
                args: vec!["/Q".into(), "/K".into(), "echo ready".into()],
                ..Default::default()
            })
            .unwrap();
        tokio::time::sleep(Duration::from_millis(1500)).await;
        mgr.write(&info.id, "echo mas-pty-ok\r\n");
        for _ in 0..50 {
            if out.lock().contains("mas-pty-ok") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(out.lock().contains("mas-pty-ok"), "output: {}", out.lock());
        mgr.write(&info.id, "exit\r\n");
        for _ in 0..50 {
            if *exited.lock() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(*exited.lock());
        assert_eq!(mgr.count(), 0);
    }
}
