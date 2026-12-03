//! Data locations and the path allowlist used by every module that touches
//! files on behalf of the UI.

use std::path::{Component, Path, PathBuf};

use crate::error::{AppError, Result};

#[derive(Debug, Clone)]
pub struct Paths {
    pub data_dir: PathBuf,
}

impl Paths {
    /// `%APPDATA%\MultiAgentStudio2`, or `MAS_DATA_DIR` when set.
    pub fn resolve() -> Self {
        let data_dir = std::env::var_os("MAS_DATA_DIR")
            .map(PathBuf::from)
            .or_else(|| dirs::config_dir().map(|d| d.join("MultiAgentStudio2")))
            .unwrap_or_else(|| PathBuf::from(".mas-data"));
        Self { data_dir }
    }

    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { data_dir: dir.into() }
    }

    pub fn db_file(&self) -> PathBuf {
        self.data_dir.join("mas.db")
    }
    pub fn logs_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }
    pub fn sub(&self, name: &str) -> PathBuf {
        self.data_dir.join(name)
    }
}

/// Lexically normalise a path (resolve `.` and `..`) without touching the disk.
pub fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Case-insensitive on Windows, exact elsewhere.
fn same_prefix(root: &Path, candidate: &Path) -> bool {
    if cfg!(windows) {
        let r = root.to_string_lossy().to_lowercase().replace('/', "\\");
        let c = candidate.to_string_lossy().to_lowercase().replace('/', "\\");
        let r = r.trim_end_matches('\\');
        c == r || c.starts_with(&format!("{r}\\"))
    } else {
        candidate.starts_with(root)
    }
}

/// Join `rel` onto `root`, rejecting anything that escapes `root`
/// (`..`, absolute paths, other drives). Symlinks are resolved when the target
/// exists, so a link pointing outside the root is rejected too.
pub fn resolve_within(root: &Path, rel: &str) -> Result<PathBuf> {
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() || rel_path.has_root() {
        let abs = normalize(rel_path);
        if !same_prefix(&normalize(root), &abs) {
            return Err(outside(rel));
        }
        return check_real(root, abs, rel);
    }
    let joined = normalize(&root.join(rel_path));
    if !same_prefix(&normalize(root), &joined) {
        return Err(outside(rel));
    }
    check_real(root, joined, rel)
}

fn check_real(root: &Path, p: PathBuf, rel: &str) -> Result<PathBuf> {
    if let (Ok(real_root), Ok(real)) = (dunce_canon(root), dunce_canon(&p)) {
        if !same_prefix(&real_root, &real) {
            return Err(outside(rel));
        }
    }
    Ok(p)
}

/// `canonicalize` without the `\\?\` prefix Windows adds.
pub fn dunce_canon(p: &Path) -> std::io::Result<PathBuf> {
    let c = std::fs::canonicalize(p)?;
    let s = c.to_string_lossy();
    Ok(match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => c,
    })
}

fn outside(rel: &str) -> AppError {
    AppError::new("PATH_OUTSIDE_WORKSPACE", format!("Đường dẫn nằm ngoài thư mục cho phép: {rel}"))
}

/// Relative path with forward slashes, as the UI expects.
pub fn to_rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_escapes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("a")).unwrap();
        assert!(resolve_within(root, "a/b.txt").is_ok());
        assert!(resolve_within(root, "a/../b.txt").is_ok());
        assert_eq!(resolve_within(root, "../x").unwrap_err().code, "PATH_OUTSIDE_WORKSPACE");
        assert_eq!(resolve_within(root, "a/../../x").unwrap_err().code, "PATH_OUTSIDE_WORKSPACE");
        let other = if cfg!(windows) { "C:\\Windows\\win.ini" } else { "/etc/passwd" };
        assert!(resolve_within(root, other).is_err());
        let inside_abs = root.join("a").to_string_lossy().to_string();
        assert!(resolve_within(root, &inside_abs).is_ok());
    }

    #[test]
    fn rel_uses_forward_slashes() {
        assert_eq!(to_rel(Path::new("C:/r"), Path::new("C:/r/a/b.txt")), "a/b.txt");
    }
}
