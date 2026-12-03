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
/// (`..`, absolute paths, other drives). Symlinks/junctions are resolved on the
/// target, or on its nearest existing ancestor when it does not exist yet, so a
/// link pointing outside the root is rejected too (also for files about to be created).
pub fn resolve_within(root: &Path, rel: &str) -> Result<PathBuf> {
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() || rel_path.has_root() {
        let abs = normalize(rel_path);
        if same_prefix(&normalize(root), &abs) {
            return check_real(root, abs, rel);
        }
        // Same folder spelled differently (8.3 short name `ADMINI~1`, a junctioned
        // root): decide on the resolved forms of root and nearest existing ancestor.
        let real_root = dunce_canon(root).map_err(|_| outside(rel))?;
        let existing = abs.ancestors().find(|a| a.exists()).ok_or_else(|| outside(rel))?;
        let real = dunce_canon(existing).map_err(|_| outside(rel))?;
        if !same_prefix(&real_root, &real) {
            return Err(outside(rel));
        }
        return Ok(abs);
    }
    let joined = normalize(&root.join(rel_path));
    if !same_prefix(&normalize(root), &joined) {
        return Err(outside(rel));
    }
    check_real(root, joined, rel)
}

fn check_real(root: &Path, p: PathBuf, rel: &str) -> Result<PathBuf> {
    let Ok(real_root) = dunce_canon(root) else { return Ok(p) };
    let existing = p.ancestors().find(|a| a.exists()).unwrap_or(root);
    let real = dunce_canon(existing).map_err(|_| outside(rel))?;
    if !same_prefix(&real_root, &real) {
        return Err(outside(rel));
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

    /// A junction inside the workspace pointing outside must not let a *new* file through.
    #[cfg(windows)]
    #[test]
    fn junction_parent_of_new_file_is_rejected() {
        let ws = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let link = ws.path().join("link");
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(out.path())
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "mklink /J failed");
        assert_eq!(resolve_within(ws.path(), "link/new.txt").unwrap_err().code, "PATH_OUTSIDE_WORKSPACE");
        assert_eq!(resolve_within(ws.path(), "link/sub/deeper/new.txt").unwrap_err().code, "PATH_OUTSIDE_WORKSPACE");
        assert!(resolve_within(ws.path(), "real/sub/new.txt").is_ok(), "new file under a normal folder");

        // Root given through the junction, path given in its real spelling (like ADMINI~1 vs Administrator).
        std::fs::create_dir_all(out.path().join("sub")).unwrap();
        let real_new = out.path().join("sub").join("not-yet.txt").to_string_lossy().to_string();
        assert!(resolve_within(&link, &real_new).is_ok());
        assert!(resolve_within(&link, &ws.path().join("x.txt").to_string_lossy()).is_err());
    }

    #[test]
    fn rel_uses_forward_slashes() {
        assert_eq!(to_rel(Path::new("C:/r"), Path::new("C:/r/a/b.txt")), "a/b.txt");
    }
}
