//! Running the `git` CLI. All git work goes through the real CLI so hooks,
//! credentials, LFS and user config behave exactly as in a terminal.

use std::path::{Path, PathBuf};
use std::time::Duration;

use mas_core::{AppError, Result};
use once_cell::sync::OnceCell;

static GIT_EXE: OnceCell<PathBuf> = OnceCell::new();

pub fn git_exe() -> &'static Path {
    GIT_EXE.get_or_init(|| {
        for c in [
            r"C:\Program Files\Git\cmd\git.exe",
            r"C:\Program Files\Git\bin\git.exe",
            r"C:\Program Files (x86)\Git\cmd\git.exe",
        ] {
            if Path::new(c).exists() {
                return PathBuf::from(c);
            }
        }
        mas_proc::find_in_path("git").unwrap_or_else(|| PathBuf::from("git"))
    })
}

#[derive(Debug, Clone)]
pub struct GitOut {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
    /// Raw stdout bytes, for binary detection.
    pub raw: Vec<u8>,
}

impl GitOut {
    pub fn ok(&self) -> bool {
        self.code == 0
    }
    /// stderr, else stdout, else a generic message — trimmed.
    pub fn error_text(&self, fallback: &str) -> String {
        let s = if !self.stderr.trim().is_empty() {
            &self.stderr
        } else if !self.stdout.trim().is_empty() {
            &self.stdout
        } else {
            fallback
        };
        s.trim().to_string()
    }
}

#[derive(Default, Clone)]
pub struct Opts {
    pub timeout: Option<Duration>,
    pub env: Vec<(String, String)>,
    pub stdin: Option<String>,
}

impl Opts {
    pub fn timeout(secs: u64) -> Self {
        Self { timeout: Some(Duration::from_secs(secs)), ..Default::default() }
    }
    pub fn env(mut self, k: &str, v: impl Into<String>) -> Self {
        self.env.push((k.to_string(), v.into()));
        self
    }
    pub fn stdin(mut self, s: impl Into<String>) -> Self {
        self.stdin = Some(s.into());
        self
    }
}

const MAX_OUTPUT: usize = 64 * 1024 * 1024;

/// Owns its arguments, so callers can pass temporaries (e.g. inside `join!`).
pub fn run(cwd: &Path, args: &[&str], opts: Opts) -> impl std::future::Future<Output = GitOut> + Send + 'static {
    let cwd = cwd.to_path_buf();
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    async move {
        let mut cmd = mas_proc::command(git_exe());
        cmd.args(&args).env("GIT_TERMINAL_PROMPT", "0").env("GIT_OPTIONAL_LOCKS", "0");
        // Messages are parsed in a few places; keep them in English.
        cmd.env("LANG", "C").env("LC_ALL", "C");
        for (k, v) in &opts.env {
            cmd.env(k, v);
        }
        let timeout = opts.timeout.unwrap_or(Duration::from_secs(60));
        match mas_proc::run_capture(cmd, Some(&cwd), opts.stdin.map(String::into_bytes), timeout, MAX_OUTPUT).await {
            Ok(c) => GitOut {
                code: c.code,
                stdout: String::from_utf8_lossy(&c.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&c.stderr).into_owned(),
                raw: c.stdout,
            },
            Err(e) => GitOut { code: -1, stdout: String::new(), stderr: e.message, raw: vec![] },
        }
    }
}

pub fn git(cwd: &Path, args: &[&str]) -> impl std::future::Future<Output = GitOut> + Send + 'static {
    run(cwd, args, Opts::default())
}

/// Run and fail with git's own message on a non-zero exit.
pub fn checked(cwd: &Path, args: &[&str], opts: Opts) -> impl std::future::Future<Output = Result<String>> + Send + 'static {
    let first = args.first().unwrap_or(&"").to_string();
    let fut = run(cwd, args, opts);
    async move {
        let r = fut.await;
        if r.ok() {
            Ok(r.stdout)
        } else {
            Err(AppError::new("GIT", r.error_text(&format!("git {first} failed ({})", r.code))))
        }
    }
}

pub fn ck(cwd: &Path, args: &[&str]) -> impl std::future::Future<Output = Result<String>> + Send + 'static {
    checked(cwd, args, Opts::default())
}

/// Top-level directory of the repository containing `dir`, or `None`.
pub async fn repo_root(dir: &str) -> Option<PathBuf> {
    if dir.is_empty() || !Path::new(dir).exists() {
        return None;
    }
    let r = run(Path::new(dir), &["rev-parse", "--show-toplevel"], Opts::timeout(10)).await;
    if !r.ok() {
        return None;
    }
    let p = PathBuf::from(r.stdout.trim());
    Some(PathBuf::from(p.to_string_lossy().replace('/', "\\")))
}

pub async fn require_root(dir: &str) -> Result<PathBuf> {
    repo_root(dir).await.ok_or_else(|| AppError::new("NOT_A_REPO", "Không phải Git repository"))
}

/// Join a repo-relative path, refusing anything outside the repository.
pub fn safe_path(root: &Path, rel: &str) -> Result<PathBuf> {
    mas_core::paths::resolve_within(root, &rel.replace('\\', "/"))
        .map_err(|_| AppError::new("PATH_OUTSIDE_WORKSPACE", format!("Đường dẫn ngoài repository: {rel}")))
}

pub fn lines(s: &str) -> impl Iterator<Item = &str> {
    s.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l))
}

/// Temp index file path for `GIT_INDEX_FILE` tricks; removed on drop.
pub struct TempIndex(pub PathBuf);
impl TempIndex {
    pub fn new(tag: &str) -> Self {
        Self(std::env::temp_dir().join(format!("mas-{tag}-{}", uuid::Uuid::new_v4())))
    }
    pub fn env(&self) -> Opts {
        Opts::default().env("GIT_INDEX_FILE", self.0.to_string_lossy().to_string())
    }
}
impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(self.0.with_extension("lock"));
    }
}

#[cfg(test)]
pub mod testutil {
    use super::*;

    /// A fresh repo with one commit (`README.md`).
    pub async fn temp_repo() -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let root = mas_core::paths::dunce_canon(d.path()).unwrap();
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec!["config", "user.email", "test@example.com"],
            vec!["config", "user.name", "Test"],
            vec!["config", "commit.gpgsign", "false"],
            vec!["config", "core.autocrlf", "false"],
        ] {
            ck(&root, &args).await.unwrap();
        }
        std::fs::write(root.join("README.md"), "hello\n").unwrap();
        ck(&root, &["add", "-A"]).await.unwrap();
        ck(&root, &["commit", "-q", "-m", "init"]).await.unwrap();
        (d, root)
    }

    pub fn write(root: &Path, rel: &str, content: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, content).unwrap();
    }

    pub fn s(p: &Path) -> String {
        p.to_string_lossy().to_string()
    }
}
