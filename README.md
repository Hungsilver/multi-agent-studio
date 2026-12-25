# Multi-Agent Studio

Ứng dụng desktop Windows (lõi **Rust**, giao diện **Tauri 2 + React**) toàn diện cho **Multi-Agent AI Coding**, **Git Studio**, **Quản lý Ứng dụng Dev (.NET / Vite / IIS)** và **Skills & Rules**, tích hợp sẵn **Claude Code** (`claude`), **OpenAI Codex** (`codex`) và **Antigravity CLI** (`agy`).

## Tính năng chính

- **Đổi AI Tool giữ 100% ngữ cảnh**: Chuyển linh hoạt giữa Claude Code, Codex, AGY ngay trong một phiên làm việc; tự động đồng bộ `Session Memory` (mục tiêu, quyết định kỹ thuật, lưu ý ghim, file trọng tâm) và các lượt chưa đồng bộ (`<session_context_handoff>`).
- **Chế độ Orchestrator (Planner → Executor)**: Tự động điều phối tác nhân Lập kế hoạch → Thực thi → Kiểm duyệt lại giữa các AI model/tool khác nhau.
- **So sánh AI**: Giao cùng một việc cho 2–4 AI, mỗi AI một worktree riêng; xem câu trả lời, thời gian, chi phí và diff cạnh nhau rồi gộp bản tốt nhất. Có kiểu chỉ trả lời, không sửa code.
- **Sức khỏe**: Theo dõi CPU, RAM, mạng, ổ đĩa, nhiệt độ, pin và lớp bảo vệ của Windows; báo việc cần xem, tìm thư mục chiếm chỗ, dọn file rác, kết thúc ứng dụng nặng, bật tắt ứng dụng khởi động cùng Windows.
- **Hàng đợi yêu cầu**: Gõ tiếp khi AI đang chạy; các yêu cầu tự gửi lần lượt khi lượt trước hoàn thành.
- **Tìm mọi nơi (`Ctrl+K`)**: Phiên, lệnh, nội dung hội thoại, tên file và nội dung file, gõ không dấu vẫn ra. `Ctrl+/` mở bảng phím tắt.
- **Chạy song song & Git Worktree Isolation**: Chạy nhiều phiên AI đồng thời; hỗ trợ cô lập bằng Git Worktree (`.mas-worktrees/`) để tránh xung đột file, kèm modal xử lý merge conflict trực quan.
- **Turn Checkpoints & Monaco Diff**: Tự động chụp snapshot bằng `git write-tree` (không làm bẩn `git stash` hay `git log`) trước mỗi lượt AI; xem diff side-by-side bằng Monaco và hoàn tác 1 file hoặc cả lượt chỉ với 1 click.
- **Git Studio (tương đương SourceTree)**: Cây commit đồ họa nhiều nhánh, Staging/Hunk/Line Diff, Commit/Amend, Branch CRUD, Merge/Rebase/Cherry-pick/Revert, Stash & Tag, Pull/Push/Fetch.
- **Ứng dụng Dev (Apps Studio)**: Tự động quét & khởi chạy project `.NET 8`, `Vite`, Console Tool và quản lý site IIS; Start theo thứ tự (`tool → backend → bff → frontend`), xem CPU/RAM/HTTP health, Live Log theo thời gian thực, Auto-Restart khi sập, chia sẻ mạng LAN / Tailscale và DevTunnel.
- **Quản lý Skills (`SKILL.md`), `AGENTS.md` & MCP**: Trình chỉnh sửa tích hợp cho `SKILL.md`, `AGENTS.md` / `CLAUDE.md` / `GEMINI.md`, đồng bộ 1-click và kiểm tra MCP Servers.
- **Smart Composer & Embedded ConPTY Terminal**: Hỗ trợ `@file`, `@git-diff`, `/slash` templates/skills, dán ảnh `Ctrl+V`, theo dõi context/compact, vòng đo hạn mức CLI và terminal `xterm.js` tương tác trực tiếp.
- **Database (PostgreSQL)**: duyệt schema, xem dữ liệu bảng, chạy SQL, lịch sử câu lệnh, lưu kết quả ra CSV; mật khẩu lưu trong Windows Credential Manager.

> **Multi-Agent Studio v1.0.0** — Lõi viết bằng Rust (`crates/`), giao diện React + Tauri 2 ở `ui/`.
> Kiến trúc: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) · Hiệu năng: [docs/perf.md](docs/perf.md) · Kiểm thử thủ công: [docs/qa-log.md](docs/qa-log.md)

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

Chạy UI trong trình duyệt nối với lõi Rust thật (dùng cho kiểm thử UI tự động), dữ liệu riêng ở `%APPDATA%\MultiAgentStudio-dev\`:

```powershell
$env:MAS_BRIDGE_TOKEN = 'dev'; cargo run -p mas-app --bin mas-devserver
# mở http://localhost:1420/?bridge=ws%3A%2F%2F127.0.0.1%3A17420%2F%3Ftoken%3Ddev
```

Bộ cài Windows (NSIS, cài theo người dùng, không cần Admin). Lần đầu Tauri tự tải công cụ NSIS về:

```powershell
.\scripts\release.ps1 -Notes "Nội dung thay đổi"
# kết quả: target\release\bundle\publish\ gồm bộ cài và latest.json
```

Tạo GitHub Release với tag `v<version>` rồi tải cả hai file trong `publish\` lên. Studio đọc `latest.json` của Release mới nhất để tự tải bản mới. Tăng phiên bản ở `Cargo.toml`, `crates\app-tauri\tauri.conf.json` và `ui\package.json` trước khi build.

Bản cập nhật được ký bằng khóa riêng `%USERPROFILE%\.tauri\multi-agent-studio.key` (không nằm trong repo). Mất khóa này thì các máy đã cài không nhận được bản cập nhật nữa.

## Kiểm thử

```powershell
cargo test --workspace --exclude app-tauri   # lõi Rust, gồm test parity UI ↔ lõi
cd ui; npx tsc --noEmit; npx vitest run      # typecheck và unit test UI
```

## Dữ liệu

Toàn bộ phiên AI, Session Memory, workspaces, danh mục Apps và cài đặt nằm ở `%APPDATA%\MultiAgentStudio\` (`mas.db` SQLite, `app-logs\`, `logs\`, `skills\`), tách khỏi thư mục cài đặt nên được giữ nguyên khi cập nhật.

## Chưa làm

- Luồng phát hành tự động (CI build bộ cài và đăng lên GitHub Releases).
