# QA log: v2 (Rust core + Tauri)

Kiểm thử ngày 02/12/2026 trên Windows 11, máy dev, repo thật `D:\MyProject\multi-agent-studio`.
UI chạy trong browser pane, nối qua dev bridge vào lõi Rust thật (không dùng mock).

## Đã bấm thử và đạt
| Khu vực | Kịch bản | Kết quả |
|---|---|---|
| Khởi động | Mở app, tải settings và workspaces | Đạt. UI hiện ngay, việc dò CLI chạy nền |
| AI Studio | Tạo phiên Claude (haiku, plan), gửi prompt | Đạt. `session.init`, text "OK", `turn.complete` (4,6s, $0,1607), trạng thái về `idle`, tiêu đề phiên tự đặt, thước ngữ cảnh 20,1% |
| AI Studio | Inspector diff (Monaco lazy), Memory | Đạt |
| Git Studio | File Status, hunk diff, nhánh, remote, tag, worktree | Đạt |
| Git Studio | History Graph, chi tiết commit, diff side-by-side | Đạt |
| Apps | Quét repo, phát hiện `ui` (Vite :1420) đang chạy, PID, RAM theo cây, health 200 | Đạt. RAM khớp với Task Manager (node 259MB + esbuild 715MB) |
| Terminal | ConPTY: lệnh, tiếng Việt Unicode, resize, exit code | Đạt |
| Database | Màn chọn kết nối | Đạt (chưa có server Postgres để kết nối thật) |
| Skills | Danh sách skill (gồm cả skill từ plugin) | Đạt |
| Thống kê | Hạn mức live Claude, Codex, AGY và usage | Đạt |
| Cài đặt | Phiên bản, theme, chẩn đoán CLI (Claude 2.1.292, AGY 1.5.19, chưa có Codex) | Đạt |
| Theme | Đổi sang sáng rồi về tối, được lưu lại | Đạt |
| Git Studio | 6 thanh kéo panel (sidebar, danh sách file, Staged/Unstaged, khung commit, chi tiết History, file của commit): kéo, double-click đặt lại, giữ sau khi tải lại | Đạt |
| Git Studio | Màn Tổng quan nhiều repo: thẻ repo, bộ lọc, tìm kiếm, Làm mới tất cả, Mở Tab | Đạt (chưa bấm Fetch/Pull/Push/Auto Commit trên repo thật) |
| Git Studio | Đồ thị 1000 commit (repo thử 3000 commit): DOM chỉ giữ ~40–64 dòng, cuộn giữa và cuối đúng commit, đồ thị liền | Đạt |
| Toàn app | Đi qua 7 màn chính | Đạt, console không có error hay warning |
| Bảo mật | 9 chốt (path escape, credential, rule/skill, git ref, URL, terminal command) | Đạt, đều bị chặn |

## Lỗi tìm được và đã sửa
1. Test git-ai tràn stack, do `read_capped` giữ buffer 64KB ngay trong state của future. Đã chuyển buffer sang heap.
2. ConPTY không báo exit khi shell thoát. Đã thêm thread riêng chờ process và đóng pseudo-console.
3. `listDevApps` mất 1,26s vì probe IPv4 tới server chỉ nghe IPv6 phải chờ ~1s. Giờ probe IPv4 và IPv6 song song, còn khoảng 50ms.
4. Màn khởi động chờ việc dò CLI (`agy models` mất vài giây). Giờ việc dò CLI chạy nền.
5. Dev bridge mất kết nối thì UI thử lại mỗi 1s và spam console. Đã đổi sang backoff 0,5s → 10s.
6. Bundle khởi động 5,77MB. Workspace, Monaco và Shiki giờ lazy-load, bundle còn 1,03MB (gzip 282KB).

## Chưa kiểm thử được
- Cửa sổ native (title bar, kéo cửa sổ, quick note): computer-use không nhận exe chưa cài đặt.
- Orchestrator 3 pha, Codex (chưa cài trên máy), kết nối Postgres thật, IIS (cần quyền admin), DevTunnel.
