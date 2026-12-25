//! File module: browse, read, write and search inside workspaces.
//! All relative paths are confined to their root with `mas_core::paths::resolve_within`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use mas_core::paths::{resolve_within, to_rel};
use mas_core::{fail, route, AppError, Ctx, Module, Result, Router};
use serde::Serialize;

pub const MAX_READ_BYTES: u64 = 2 * 1024 * 1024;

/// Hidden from the file explorer.
const IGNORED_ENTRIES: &[&str] =
    &["node_modules", ".git", ".mas-worktrees", "dist", "out", "release", ".vite", ".next", "bin", "obj"];
const SEARCH_SKIP_DIRS: &[&str] =
    &["node_modules", ".git", "dist", "build", "out", ".next", "bin", "obj", ".mas-worktrees", "target"];
const EXTERNAL_PREVIEW_EXTS: &[&str] = &[
    "md", "markdown", "mdx", "txt", "log", "html", "htm", "svg", "json", "yml", "yaml", "toml", "xml", "csv", "ts",
    "tsx", "js", "jsx", "css", "scss", "py", "go", "rs", "java", "cs", "sh", "ps1", "sql",
];

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileTreeEntry {
    pub name: String,
    pub rel_path: String,
    pub is_dir: bool,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileContent {
    pub rel_path: String,
    pub content: String,
    pub size: u64,
    pub is_binary: bool,
    pub too_large: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteResult {
    pub rel_path: String,
    pub size: u64,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Attachment {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub label: String,
    pub path: String,
}

fn root_of(root: &str) -> Result<PathBuf> {
    if root.trim().is_empty() {
        fail!("INVALID_INPUT", "Workspace path trống");
    }
    Ok(PathBuf::from(root))
}

fn clean_rel(rel: &str) -> String {
    rel.replace('\\', "/").trim_start_matches('/').to_string()
}

pub fn list_dir(root: &str, rel_dir: &str) -> Result<Vec<FileTreeEntry>> {
    let root = root_of(root)?;
    let rel_dir = clean_rel(rel_dir);
    let target = resolve_within(&root, &rel_dir)?;
    let Ok(rd) = std::fs::read_dir(&target) else { return Ok(vec![]) };
    let prefix = rel_dir.trim_end_matches('/').to_string();
    let mut items: Vec<FileTreeEntry> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if IGNORED_ENTRIES.contains(&name.as_str()) {
                return None;
            }
            let ft = e.file_type().ok()?;
            let is_dir = ft.is_dir();
            let size = if is_dir { 0 } else { e.metadata().map(|m| m.len()).unwrap_or(0) };
            let rel_path = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            Some(FileTreeEntry { name, rel_path, is_dir, size })
        })
        .collect();
    items.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(items)
}

fn read_content(target: &Path, rel: String) -> Result<FileContent> {
    let meta = std::fs::metadata(target).map_err(|_| AppError::not_found(format!("Không tìm thấy file: {rel}")))?;
    if meta.is_dir() {
        fail!("INVALID_INPUT", "Đường dẫn là thư mục, không phải file");
    }
    let size = meta.len();
    if size > MAX_READ_BYTES {
        return Ok(FileContent { rel_path: rel, content: String::new(), size, is_binary: false, too_large: true });
    }
    let bytes = std::fs::read(target)?;
    if mas_core::text::looks_binary(&bytes) {
        return Ok(FileContent { rel_path: rel, content: String::new(), size, is_binary: true, too_large: false });
    }
    Ok(FileContent { rel_path: rel, content: mas_core::text::decode_utf8(&bytes), size, is_binary: false, too_large: false })
}

pub fn read_file(root: &str, rel: &str) -> Result<FileContent> {
    let root = root_of(root)?;
    let rel = clean_rel(rel);
    if rel.is_empty() {
        fail!("NOT_FOUND", "Không tìm thấy file: {rel}");
    }
    let target = resolve_within(&root, &rel)?;
    read_content(&target, to_rel(&root, &target))
}

/// Preview a file linked from AI output. Text types only, and never anything
/// that looks like a credential store.
pub fn read_external(abs: &str) -> Result<FileContent> {
    let cleaned = abs.trim_start_matches("file://").trim_start_matches("FILE://");
    let cleaned = match cleaned.strip_prefix('/') {
        Some(rest) if rest.len() > 2 && rest.as_bytes()[1] == b':' => rest,
        _ => cleaned,
    };
    let p = mas_core::paths::normalize(Path::new(cleaned));
    if !p.is_absolute() {
        fail!("INVALID_INPUT", "Cần đường dẫn tuyệt đối");
    }
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !EXTERNAL_PREVIEW_EXTS.contains(&ext.as_str()) {
        fail!("UNSUPPORTED", "Không hỗ trợ mở file ngoài workspace với định dạng \"{}\"", if ext.is_empty() { "không rõ".into() } else { format!(".{ext}") });
    }
    if looks_sensitive(&p) {
        fail!("PERMISSION_DENIED", "Không mở file có thể chứa thông tin đăng nhập: {}", p.display());
    }
    let display = p.to_string_lossy().replace('\\', "/");
    read_content(&p, display)
}

fn looks_sensitive(p: &Path) -> bool {
    let s = p.to_string_lossy().to_lowercase().replace('\\', "/");
    let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    s.contains("/.ssh/")
        || s.contains("/.aws/")
        || s.contains("/.gnupg/")
        || name.starts_with(".env")
        || ["credential", "secret", "token", "password", "auth.json"].iter().any(|w| name.contains(w))
}

pub fn write_file(root: &str, rel: &str, content: &str) -> Result<WriteResult> {
    let root = root_of(root)?;
    let rel = clean_rel(rel);
    if rel.is_empty() {
        fail!("INVALID_INPUT", "Đường dẫn file không hợp lệ");
    }
    let target = resolve_within(&root, &rel)?;
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Write to a sibling temp file then rename, so a crash never leaves a half-written file.
    let tmp = target.with_extension(format!("mas-tmp-{}", &mas_core::new_id()[..8]));
    std::fs::write(&tmp, content.as_bytes())?;
    if let Err(e) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    let size = std::fs::metadata(&target)?.len();
    Ok(WriteResult { rel_path: to_rel(&root, &target), size, updated_at: mas_core::now_iso() })
}

fn walk(root: &Path) -> ignore::Walk {
    ignore::WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(true)
        .git_exclude(true)
        .require_git(false)
        .filter_entry(|e| {
            let n = e.file_name().to_string_lossy();
            !(e.file_type().map(|t| t.is_dir()).unwrap_or(false) && SEARCH_SKIP_DIRS.contains(&n.as_ref()))
        })
        .build()
}

/// Fuzzy file search: basename hits first, then by match position and path length.
pub fn search(dir: &str, query: &str, limit: usize) -> Vec<String> {
    let root = Path::new(dir);
    if dir.is_empty() || !root.is_dir() {
        return vec![];
    }
    let mut files: Vec<String> = Vec::new();
    for entry in walk(root).flatten() {
        if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            files.push(to_rel(root, entry.path()));
            if files.len() >= 50_000 {
                break;
            }
        }
    }
    rank(files, query, limit)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TextHit {
    pub rel_path: String,
    pub line: usize,
    pub text: String,
}

/// Search inside text files, ignoring case and Vietnamese diacritics.
/// shortcut: scans the tree on every call and gives up after 3 s; add an index if big repos need complete results.
pub fn search_text(dir: &str, query: &str, limit: usize) -> Vec<TextHit> {
    const PER_FILE: usize = 5;
    let root = Path::new(dir);
    let needle = mas_core::text::fold(query.trim());
    let mut hits = Vec::new();
    if dir.is_empty() || needle.is_empty() || !root.is_dir() {
        return hits;
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    for entry in walk(root).flatten() {
        if hits.len() >= limit || std::time::Instant::now() > deadline {
            break;
        }
        let is_text_size = entry.metadata().map(|m| m.is_file() && m.len() <= MAX_READ_BYTES).unwrap_or(false);
        if !is_text_size {
            continue;
        }
        let Ok(bytes) = std::fs::read(entry.path()) else { continue };
        if mas_core::text::looks_binary(&bytes) {
            continue;
        }
        let content = mas_core::text::decode_utf8(&bytes);
        let found = content
            .lines()
            .enumerate()
            .filter_map(|(i, l)| mas_core::text::snippet(l, &needle, 160).map(|text| (i + 1, text)))
            .take(PER_FILE);
        hits.extend(found.map(|(line, text)| TextHit { rel_path: to_rel(root, entry.path()), line, text }));
    }
    hits.truncate(limit);
    hits
}

pub fn rank(files: Vec<String>, query: &str, limit: usize) -> Vec<String> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        let mut f = files;
        f.truncate(limit);
        return f;
    }
    let mut scored: Vec<(usize, String)> = files
        .into_iter()
        .filter_map(|f| {
            let low = f.to_lowercase();
            let idx = low.find(&q)?;
            let base = low.rsplit('/').next().unwrap_or(&low);
            let basename_penalty = if base.contains(&q) { 0 } else { 1 };
            Some((basename_penalty * 1000 + idx, f))
        })
        .collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.len().cmp(&b.1.len())));
    scored.into_iter().take(limit).map(|(_, f)| f).collect()
}

pub fn save_clipboard_image(data_dir: &Path, session_id: &str, data_url: &str) -> Result<Attachment> {
    let Some(rest) = data_url.strip_prefix("data:image/") else {
        fail!("INVALID_INPUT", "Định dạng ảnh clipboard không hợp lệ");
    };
    let Some((mime, b64)) = rest.split_once(";base64,") else {
        fail!("INVALID_INPUT", "Định dạng ảnh clipboard không hợp lệ");
    };
    if !mime.chars().all(|c| c.is_ascii_alphanumeric() || c == '+') || mime.is_empty() {
        fail!("INVALID_INPUT", "Định dạng ảnh clipboard không hợp lệ");
    }
    if session_id.is_empty() || !session_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        fail!("INVALID_INPUT", "Mã phiên không hợp lệ");
    }
    let ext = match mime {
        "jpeg" => "jpg".to_string(),
        m => m.trim_end_matches("+xml").to_string(),
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|_| AppError::invalid("Dữ liệu ảnh base64 không hợp lệ"))?;
    let dir = data_dir.join("attachments").join(session_id);
    std::fs::create_dir_all(&dir)?;
    let filename = format!("img-{}-{}.{ext}", chrono::Utc::now().timestamp_millis(), &mas_core::new_id()[..6]);
    let full = dir.join(&filename);
    std::fs::write(&full, bytes)?;
    Ok(Attachment { id: mas_core::new_id(), kind: "image".into(), label: filename, path: full.to_string_lossy().to_string() })
}

pub struct FsModule {
    ctx: Arc<Ctx>,
}

impl FsModule {
    pub fn new(ctx: Arc<Ctx>) -> Arc<Self> {
        Arc::new(Self { ctx })
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await?
}

impl Module for FsModule {
    fn id(&self) -> &'static str {
        "fs"
    }
    fn routes(self: Arc<Self>, r: &mut Router) {
        route!(r, self, "listWorkspaceDir", |_s, a| {
            let (root, rel): (String, Option<String>) = (a.get(0)?, a.opt(1)?);
            blocking(move || list_dir(&root, &rel.unwrap_or_default())).await
        });
        route!(r, self, "readWorkspaceFile", |_s, a| {
            let (root, rel): (String, String) = (a.get(0)?, a.get(1)?);
            blocking(move || read_file(&root, &rel)).await
        });
        route!(r, self, "readExternalFile", |_s, a| {
            let p: String = a.get(0)?;
            blocking(move || read_external(&p)).await
        });
        route!(r, self, "writeWorkspaceFile", |_s, a| {
            let (root, rel, content): (String, String, String) = (a.get(0)?, a.get(1)?, a.get(2)?);
            blocking(move || write_file(&root, &rel, &content)).await
        });
        route!(r, self, "searchWorkspaceFiles", |_s, a| {
            let (dir, q): (String, String) = (a.get(0)?, a.or(1, String::new())?);
            blocking(move || Ok(search(&dir, &q, 30))).await
        });
        route!(r, self, "searchFileContents", |_s, a| {
            let (dir, q): (String, String) = (a.get(0)?, a.get(1)?);
            blocking(move || Ok(search_text(&dir, &q, 40))).await
        });
        route!(r, self, "saveTextFile", |s, a| {
            let (title, name, content): (String, String, String) = (a.get(0)?, a.get(1)?, a.get(2)?);
            let ext = Path::new(&name).extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_else(|| "txt".into());
            let Some(d) = s.ctx.get::<dyn mas_core::contracts::Dialogs>() else { return Ok(None) };
            let Some(path) = d.save_file(&title, &name, &ext).await else { return Ok(None) };
            tokio::fs::write(&path, content).await?;
            Ok(Some(path.to_string_lossy().to_string()))
        });
        route!(r, self, "saveClipboardImage", |s, a| {
            let (sid, url): (String, String) = (a.get(0)?, a.get(1)?);
            let dir = s.ctx.paths.data_dir.clone();
            blocking(move || save_clipboard_image(&dir, &sid, &url)).await
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::fs::create_dir_all(r.join("src/components")).unwrap();
        std::fs::create_dir_all(r.join("node_modules/x")).unwrap();
        std::fs::write(r.join("src/components/Button.tsx"), "export const B = 1").unwrap();
        std::fs::write(r.join("src/app.ts"), "a").unwrap();
        std::fs::write(r.join("README.md"), "# hi").unwrap();
        std::fs::write(r.join("bin.dat"), [0u8, 1, 2]).unwrap();
        d
    }

    #[test]
    fn lists_dirs_first_and_hides_ignored() {
        let d = tree();
        let root = d.path().to_string_lossy().to_string();
        let items = list_dir(&root, "").unwrap();
        let names: Vec<_> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, vec!["src", "bin.dat", "README.md"]);
        let sub = list_dir(&root, "src").unwrap();
        assert_eq!(sub[0].rel_path, "src/components");
        assert!(list_dir(&root, "../").is_err());
        assert!(list_dir(&root, "missing").unwrap().is_empty());
    }

    #[test]
    fn reads_text_binary_and_rejects_escape() {
        let d = tree();
        let root = d.path().to_string_lossy().to_string();
        assert_eq!(read_file(&root, "README.md").unwrap().content, "# hi");
        assert!(read_file(&root, "bin.dat").unwrap().is_binary);
        assert_eq!(read_file(&root, "../x").unwrap_err().code, "PATH_OUTSIDE_WORKSPACE");
        assert_eq!(read_file(&root, "nope.txt").unwrap_err().code, "NOT_FOUND");
    }

    #[test]
    fn writes_atomically_inside_root_only() {
        let d = tree();
        let root = d.path().to_string_lossy().to_string();
        let w = write_file(&root, "new/dir/a.txt", "xin chào").unwrap();
        assert_eq!(w.rel_path, "new/dir/a.txt");
        assert_eq!(std::fs::read_to_string(d.path().join("new/dir/a.txt")).unwrap(), "xin chào");
        assert!(write_file(&root, "../evil.txt", "x").is_err());
    }

    #[test]
    fn search_ranks_basename_first() {
        let d = tree();
        let root = d.path().to_string_lossy().to_string();
        let hits = search(&root, "button", 30);
        assert_eq!(hits, vec!["src/components/Button.tsx".to_string()]);
        let all = search(&root, "", 30);
        assert!(!all.iter().any(|f| f.contains("node_modules")));
        let r = rank(vec!["src/app/x.ts".into(), "lib/app.ts".into()], "app", 10);
        assert_eq!(r[0], "lib/app.ts");
    }

    #[test]
    fn text_search_finds_lines_and_skips_ignored() {
        let d = tree();
        let r = d.path();
        std::fs::write(r.join("src/vi.ts"), "const a = 1\r\n// Sửa lỗi đăng nhập\r\n").unwrap();
        std::fs::write(r.join("node_modules/x/i.js"), "dang nhap").unwrap();
        std::fs::write(r.join("bin.dat"), b"dang nhap\0").unwrap();
        let root = r.to_string_lossy().to_string();
        let hits = search_text(&root, "Dang Nhap", 10);
        assert_eq!(hits, vec![TextHit { rel_path: "src/vi.ts".into(), line: 2, text: "// Sửa lỗi đăng nhập".into() }]);
        assert!(search_text(&root, "  ", 10).is_empty());
    }

    #[test]
    fn external_preview_blocks_secrets_and_binaries() {
        let d = tree();
        let md = d.path().join("README.md").to_string_lossy().to_string();
        assert_eq!(read_external(&md).unwrap().content, "# hi");
        let cred = d.path().join(".credentials.json");
        std::fs::write(&cred, "{}").unwrap();
        assert_eq!(read_external(&cred.to_string_lossy()).unwrap_err().code, "PERMISSION_DENIED");
        assert_eq!(read_external(&d.path().join("bin.dat").to_string_lossy()).unwrap_err().code, "UNSUPPORTED");
    }

    #[test]
    fn clipboard_image_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let a = save_clipboard_image(d.path(), "s-1", "data:image/png;base64,aGVsbG8=").unwrap();
        assert!(a.label.ends_with(".png"));
        assert_eq!(std::fs::read(&a.path).unwrap(), b"hello");
        assert!(save_clipboard_image(d.path(), "../x", "data:image/png;base64,aGVsbG8=").is_err());
        assert!(save_clipboard_image(d.path(), "s", "data:text/plain;base64,aGVsbG8=").is_err());
    }
}
