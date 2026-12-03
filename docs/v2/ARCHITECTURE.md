# Multi-Agent Studio v2: kiến trúc

Lõi viết bằng Rust, giao diện React chạy trong Tauri 2 (WebView2). Lõi không phụ thuộc vào Tauri, nên có thể thay shell (ví dụ GPUI) mà không phải viết lại logic.

```
crates/
  mas-core     Hạ tầng dùng chung: RPC Router, Events (gom batch 16ms), Storage (SQLite WAL + migration
               theo module), Secrets (Windows Credential Manager), Paths (allowlist), Module + Ctx (service
               contracts giữa các module), module Studio (settings, workspaces)
  mas-proc     Môi trường cho process con (PATH dựng lại từ registry/fnm/npm), Job Object, tree kill, run_capture
  mas-pty      Terminal ConPTY (portable-pty), output cắt đúng ranh giới UTF-8, thread riêng chờ exit
  mas-fs       Duyệt, đọc, ghi (atomic), tìm file (ignore/ripgrep), ảnh clipboard
  mas-system   VS Code, kiểm tra cập nhật, cập nhật từ mã nguồn
  mas-git      Git Studio đầy đủ (gọi git CLI): status, hunk/line, nhánh, graph, stash, tag, remote,
               worktree, conflict, turn checkpoint (write-tree)
  mas-gov      Skills, rule files, MCP, prompt templates
  mas-ai       Adapter Claude/Codex/AGY (stream-json), session store (event ghi theo lô), handoff + compact,
               orchestrator Planner → Executor → Reviewer, quota, import transcript, Git AI
  mas-apps     Danh mục app (SQLite), scanner .NET/Vite, nhận diện process theo cây và thư mục (sysinfo),
               start/stop, start theo thứ tự, phát hiện sập + tự khởi động lại, log, DevTunnel, IIS
  mas-db       PostgreSQL (tokio-postgres), mật khẩu lưu trong keyring
  mas-app      Ghép các module thành Studio; dev bridge WebSocket; binary mas-devserver
  app-tauri    Shell mỏng: lệnh `rpc` duy nhất, push event, cửa sổ, quick note, dialog, thông báo
ui/            React 19 + Vite + Tailwind 4 + zustand (chuyển từ UI v1, chạy qua lớp transport mới)
  src/core     transport.ts (Tauri invoke hoặc WebSocket), api.ts (WorkspaceApi qua RPC), window-drag.ts
```

## Luồng gọi
UI gọi `window.workspaceApi.<method>(...)`, `api.ts` chuyển thành `rpc(method, args)`, và `Router::call` dispatch tới handler của module.
- Mỗi handler chạy trên task riêng: handler panic chỉ thành lỗi `INTERNAL`, không làm sập transport.
- Lỗi trả về luôn có dạng `{ code, message }`, trong đó `code` cố định để UI xử lý theo mã.
- Push (`ai:event`, `pty:data`, `apps:alert`…) đi qua `Events`. Mọi thứ phát ra trong cùng một frame 16ms được gộp thành một message cho mỗi channel.

## Thêm một module mới
1. Tạo crate `crates/mas-<tên>`, implement `mas_core::Module`: `id`, `migrations` (bảng riêng của module) và `routes`.
2. Nếu module cần gọi module khác, khai báo trait trong `mas_core::contracts` rồi lấy qua `ctx.get::<dyn Trait>()`.
3. Đăng ký module trong `crates/mas-app/src/lib.rs` (`build_studio`).
4. Thêm method vào `ui/src/shared/types/ipc.ts`. Test `crates/mas-app/tests/parity.rs` sẽ fail nếu UI có method mà lõi chưa có handler.

## Chạy và phát triển
```powershell
# Toàn bộ app desktop (cần Rust MSVC + workload C++ của Visual Studio)
cd ui; npm install; cd ..
cargo build -p app-tauri
cd ui; npx vite --port 1420   # cửa sổ khác
.\target\debug\multi-agent-studio.exe

# Chỉ lõi + UI trong trình duyệt (kiểm thử UI tự động)
$env:MAS_BRIDGE_TOKEN = 'dev'; cargo run -p mas-app --bin mas-devserver
# mở http://localhost:1420/?bridge=ws%3A%2F%2F127.0.0.1%3A17420%2F%3Ftoken%3Ddev

# Kiểm thử
cargo test --workspace --exclude app-tauri
cd ui; npx vitest run; npx tsc --noEmit
```

Dữ liệu v2 nằm ở `%APPDATA%\MultiAgentStudio2\` (`mas.db`, `app-logs\`, `logs\`, `skills\`), tách biệt hoàn toàn với dữ liệu v1.

## Bảo mật
- UI chỉ gọi được lệnh `rpc`, và lõi chỉ thực thi các method đã đăng ký trong router.
- Terminal không bao giờ chạy lệnh do UI gửi lên (`initialCommand` và `args` bị bỏ qua). CLI AI, cài đặt CLI và dev app chỉ được chạy từ cấu hình mà lõi đang giữ.
- Đọc và ghi file bị giới hạn trong root (`resolve_within`, chặn `..` và symlink trỏ ra ngoài). `readExternalFile` chỉ mở file text và từ chối file trông giống credential.
- Rule và skill chỉ được ghi hoặc xóa trong các thư mục skill và rule đã biết. Ref git, hash và stash đều được kiểm tra hợp lệ trước khi truyền cho git.
- Mật khẩu Postgres nằm trong Windows Credential Manager, UI chỉ giữ handle `kr:<id>`, và handle này gắn với host, port, user và ssl.
- CSP chặt trong `tauri.conf.json`. Dev bridge chỉ có trong bản debug khi bật feature `dev-bridge`, chỉ bind 127.0.0.1 và yêu cầu token.
