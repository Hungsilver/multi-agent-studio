# Multi-Agent Studio

Ứng dụng desktop Windows (lõi **Rust**, giao diện **Tauri 2 + React**) toàn diện cho **Multi-Agent AI Coding**, **Git Studio**, **Quản lý Ứng dụng Dev (.NET / Vite / IIS)** và **Skills & Rules**, tích hợp sẵn **Claude Code** (`claude`), **OpenAI Codex** (`codex`) và **Antigravity CLI** (`agy`).

## Tính năng chính

- **Đổi AI Tool giữ 100% ngữ cảnh**: Chuyển linh hoạt giữa Claude Code, Codex, AGY ngay trong một phiên làm việc; tự động đồng bộ `Session Memory` (mục tiêu, quyết định kỹ thuật, lưu ý ghim, file trọng tâm) và các lượt chưa đồng bộ (`<session_context_handoff>`).
- **Chế độ Orchestrator (Planner → Executor)**: Tự động điều phối tác nhân Lập kế hoạch → Thực thi → Kiểm duyệt lại giữa các AI model/tool khác nhau.
- **Chạy song song & Git Worktree Isolation**: Chạy nhiều phiên AI đồng thời; hỗ trợ cô lập bằng Git Worktree (`.ai-coding-worktrees/`) để tránh xung đột file, kèm modal xử lý merge conflict trực quan.
- **Turn Checkpoints & Monaco Diff**: Tự động chụp snapshot bằng `git write-tree` (không làm bẩn `git stash` hay `git log`) trước mỗi lượt AI; xem diff side-by-side bằng Monaco và hoàn tác 1 file hoặc cả lượt chỉ với 1 click.
- **Git Studio (tương đương SourceTree)**: Cây commit đồ họa nhiều nhánh, Staging/Hunk/Line Diff, Commit/Amend, Branch CRUD, Merge/Rebase/Cherry-pick/Revert, Stash & Tag, Pull/Push/Fetch.
- **Ứng dụng Dev (Apps Studio)**: Tự động quét & khởi chạy project `.NET 8`, `Vite`, Console Tool và quản lý site IIS; Start theo thứ tự (`tool → backend → bff → frontend`), xem CPU/RAM/HTTP health, Live Log theo thời gian thực, Auto-Restart khi sập, chia sẻ mạng LAN / Tailscale và DevTunnel.
- **Quản lý Skills (`SKILL.md`), `AGENTS.md` & MCP**: Trình chỉnh sửa tích hợp cho `SKILL.md`, `AGENTS.md` / `CLAUDE.md` / `GEMINI.md`, đồng bộ 1-click và kiểm tra MCP Servers.
- **Smart Composer & Embedded ConPTY Terminal**: Hỗ trợ `@file`, `@git-diff`, `/slash` templates/skills, dán ảnh `Ctrl+V`, theo dõi context/compact, vòng đo hạn mức CLI và terminal `xterm.js` tương tác trực tiếp.
- **Database (PostgreSQL)**: duyệt schema, xem dữ liệu bảng, chạy SQL; mật khẩu lưu trong Windows Credential Manager.

> Đây là **v2**: lõi viết lại bằng Rust (`crates/`), giao diện ở `ui/`. Code Electron v1 đã được gỡ khỏi repo (vẫn còn trong lịch sử git, trước commit xóa v1).
> Kiến trúc: [docs/v2/ARCHITECTURE.md](docs/v2/ARCHITECTURE.md) · Hiệu năng: [docs/v2/perf.md](docs/v2/perf.md) · Kiểm thử thủ công: [docs/v2/qa-log.md](docs/v2/qa-log.md)

---

## Yêu cầu

1. **Windows 10 / 11 (x64)**, **WebView2** (có sẵn trên Windows 11) và **Git for Windows**.
2. **Ít nhất 1 AI CLI** đã cài và đăng nhập:
   - **Claude Code**: `npm install -g @anthropic-ai/claude-code`, rồi chạy `claude` để đăng nhập
   - **OpenAI Codex**: `npm install -g @openai/codex`, rồi `codex login`
   - **Antigravity CLI (`agy`)**: `irm https://antigravity.google/cli/install.ps1 | iex`, rồi chạy `agy` để đăng nhập
   > Trong app, mở **Cài đặt → Chẩn đoán AI CLI** để kiểm tra đường dẫn hoặc cài/cập nhật từng CLI.
3. Để build từ mã nguồn: **Rust** (toolchain MSVC, cố định trong `rust-toolchain.toml`), **Visual Studio** với workload *Desktop development with C++*, **Node.js >= 20**.

---

## Chạy từ mã nguồn

```powershell
cd ui; npm install; cd ..

# Chế độ dev: Vite + cửa sổ Tauri (lõi Rust thật)
cd ui; npx vite --port 1420        # cửa sổ 1
cargo run -p app-tauri             # cửa sổ 2

# Bản production (UI nhúng vào exe)
cd ui; npm run build; cd ..
cargo build --release -p app-tauri --features custom-protocol
.\target\release\multi-agent-studio.exe
```

Chạy UI trong trình duyệt nối với lõi Rust thật (dùng cho kiểm thử UI tự động), dữ liệu riêng ở `%APPDATA%\MultiAgentStudio2-dev\`:

```powershell
$env:MAS_BRIDGE_TOKEN = 'dev'; cargo run -p mas-app --bin mas-devserver
# mở http://localhost:1420/?bridge=ws%3A%2F%2F127.0.0.1%3A17420%2F%3Ftoken%3Ddev
```

Bộ cài Windows (NSIS, cài theo người dùng, không cần Admin). Lần đầu Tauri tự tải công cụ NSIS về:

```powershell
cd crates\app-tauri; ..\..\ui\node_modules\.bin\tauri build --bundles nsis
# kết quả: target\release\bundle\nsis\Multi-Agent Studio_<version>_x64-setup.exe
```

## Kiểm thử

```powershell
cargo test --workspace --exclude app-tauri   # lõi Rust, gồm test parity UI ↔ lõi
cd ui; npx tsc --noEmit; npx vitest run      # typecheck và unit test UI
```

## Dữ liệu

Toàn bộ phiên AI, Session Memory, workspaces, danh mục Apps và cài đặt nằm ở `%APPDATA%\MultiAgentStudio2\` (`mas.db` SQLite, `app-logs\`, `logs\`, `skills\`), tách khỏi thư mục cài đặt nên được giữ nguyên khi cập nhật. Dữ liệu v1 (`%APPDATA%\MultiAgentStudio\`) không được dùng nữa.

## Chưa làm

- Luồng phát hành tự động (CI build bộ cài và đăng lên GitHub Releases) cho v2.
