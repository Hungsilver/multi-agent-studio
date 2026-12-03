//! Running short-lived commands and capturing their output.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use mas_core::{AppError, Result};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

/// A `tokio::process::Command` with the enriched environment and no console window.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut c = Command::new(program);
    c.env_clear().envs(crate::env::enriched_env(&[]));
    #[cfg(windows)]
    c.creation_flags(crate::CREATE_NO_WINDOW);
    c.kill_on_drop(true);
    c
}

#[derive(Debug, Clone)]
pub struct Captured {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Captured {
    pub fn ok(&self) -> bool {
        self.code == 0
    }
    pub fn stdout_str(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
    pub fn stderr_str(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

/// Run to completion with optional stdin, a timeout and an output cap (bytes per stream).
pub async fn run_capture(
    mut cmd: Command,
    cwd: Option<&Path>,
    stdin: Option<Vec<u8>>,
    timeout: Duration,
    max_output: usize,
) -> Result<Captured> {
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    cmd.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| AppError::new("SPAWN", format!("Không chạy được tiến trình: {e}")))?;
    if let Some(input) = stdin {
        if let Some(mut si) = child.stdin.take() {
            use tokio::io::AsyncWriteExt;
            tokio::spawn(async move {
                let _ = si.write_all(&input).await;
                let _ = si.shutdown().await;
            });
        }
    }
    let mut out = child.stdout.take().expect("stdout piped");
    let mut err = child.stderr.take().expect("stderr piped");
    let read_out = async move { read_capped(&mut out, max_output).await };
    let read_err = async move { read_capped(&mut err, max_output).await };
    let fut = async {
        let (o, e, status) = tokio::join!(read_out, read_err, child.wait());
        Ok::<_, AppError>(Captured { code: status?.code().unwrap_or(-1), stdout: o?, stderr: e? })
    };
    match tokio::time::timeout(timeout, fut).await {
        Ok(r) => r,
        Err(_) => Err(AppError::new("TIMEOUT", format!("Tiến trình quá thời gian {}s", timeout.as_secs()))),
    }
}

async fn read_capped<R: tokio::io::AsyncRead + Unpin>(r: &mut R, max: usize) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024]; // heap: keeps the future small
    loop {
        let n = r.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        if buf.len() < max {
            let take = n.min(max - buf.len());
            buf.extend_from_slice(&chunk[..take]);
        }
        // Keep draining past the cap so the child never blocks on a full pipe.
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn captures_output_and_exit_code() {
        let mut c = if cfg!(windows) { command("cmd.exe") } else { command("sh") };
        if cfg!(windows) {
            c.args(["/C", "echo hello & exit 3"]);
        } else {
            c.args(["-c", "echo hello; exit 3"]);
        }
        let r = run_capture(c, None, None, Duration::from_secs(20), 1024).await.unwrap();
        assert_eq!(r.code, 3);
        assert!(r.stdout_str().contains("hello"));
    }
}
