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

## Đợt 2 (03/12/2026, v2.0.1 + nhánh `fix/monaco-freeze-prototype`)

Kiểm thử trong browser pane ở cửa sổ hẹp (~760px), nối với lõi Rust thật. Database dùng một cụm PostgreSQL 18 tạm (port 55432, 200.000 dòng), không đụng server thật trên máy.

| Khu vực | Kịch bản | Kết quả |
|---|---|---|
| AI Studio | Phiên Claude haiku: hỏi ở chế độ Plan, rồi sửa `calc.py` ở chế độ Cho sửa file, rồi Hoàn tác lượt | Đạt. File được sửa và khôi phục đúng |
| Database | Kết nối, xem bảng, `SELECT` 200.000 dòng (269ms, hiện 500), `BEGIN` rồi đổi database bị chặn, `ROLLBACK` rồi đổi được | Đạt |
| Database | Đọc kết quả theo luồng, không còn nạp hết vào RAM | Đạt |
| Cài đặt | Kiểm tra cập nhật thấy v2.0.1 trên GitHub | Đạt |
| Skills | Rules, MCP Servers, Slash Templates | Đạt sau khi sửa lỗi 6 |
| Thống kê | Hạn mức Claude, Codex, AGY | Đạt sau khi sửa lỗi 3 |

Lỗi tìm được và đã sửa:
1. Tab Database và Skills vỡ giao diện trong app Tauri (Monaco ghi vào prototype đã bị khóa). Đã gộp bản sửa `freezePrototype: false` của nhánh `fix/monaco-freeze-prototype`.
2. Khi chuyển module, màn hình trắng trơn trong lúc tải chunk. Giờ hiện "Đang tải…" và nạp sẵn mọi module khi app rảnh. Lỗi ở một module chỉ hiện trong module đó; thanh điều hướng vẫn dùng được.
3. Hạn mức Codex hiện số liệu đã cũ (mốc reset đã qua). Cửa sổ nào đã qua mốc reset thì hiện 0% kèm ghi chú.
4. Thước ngữ cảnh tính tổng token của mọi lần gọi trong một lượt (2 lượt nhỏ đã hiện 60%). Giờ dùng kích thước lần gọi cuối (`contextTokens`).
5. Khối suy nghĩ rỗng của Claude chia nhóm công cụ thành nhiều dòng trống. Đường dẫn tuyệt đối dài che mất tên file. Nhóm đếm "sửa 2 file" khi thực ra chỉ có 1 file.
6. MCP: bảng `[mcp_servers.x.env]` trong `~/.codex/config.toml` bị hiện thành một server riêng. Giờ đọc đúng `args` và `enabled`, hỗ trợ tên có dấu chấm.
7. Cửa sổ hẹp: Inspector ép khung chat còn khoảng 140px. Giờ Inspector nổi đè lên chat, và tự đóng một lần khi cửa sổ vừa bị thu hẹp.
8. "Hoàn tác lượt" và hoàn tác từng file chạy ngay mà không hỏi. Đã thêm xác nhận.
9. Cài đặt: ghi chú phát hành hiện markdown thô và bị cắt giữa chữ. Thư mục dữ liệu ghi sai tên (`MultiAgentStudio` thay vì `MultiAgentStudio2`).
10. Database: không thấy tổng số dòng khi kết quả bị rút gọn. Nhiều câu lệnh thì mở tập kết quả đầu (`BEGIN`) thay vì tập cuối.
11. Nhỏ: thẻ Plan bị cắt chữ, chữ gợi ý ô tìm Apps bị cắt, thẻ "14 ngày" không có trạng thái rỗng.

Dọn dẹp:
- Xóa component `WorkspaceTabBar` không ai dùng, cùng các biến thừa. Bật `noUnusedLocals` và `noUnusedParameters`.
- Clippy sạch với `-D warnings`. Xóa dependency `sysinfo` không dùng trong `mas-proc`.
- Chuyển `APP-REVIEW-TAURI.md` vào `docs/v2/codex-review.md`.

## Đợt 3 (03/12/2026): module Database

Báo lỗi từ người dùng: "không thêm được database khác". Kiểm thử trong browser pane, nối với lõi Rust thật. Database dùng một cụm PostgreSQL 18 tạm (port 55432) gồm 2 database `shop` và `crm`, một user không mật khẩu và một user có mật khẩu.

Nguyên nhân tìm được:
1. Lõi chỉ giữ một kết nối (`Option<Session>`), nên kết nối thứ hai bị từ chối với lỗi "Hãy đợi thao tác hiện tại hoàn tất". Khi đã kết nối, giao diện còn ẩn luôn danh sách nguồn và nút "+".
2. Sau khi tải lại giao diện (gồm cả nút "Tải lại giao diện" trong màn báo lỗi), lõi vẫn giữ kết nối cũ mà giao diện không biết. Từ đó mọi lần kết nối đều bị từ chối, và chỉ khởi động lại app mới thoát được.

Đã làm:
- **Nhiều kết nối song song** (tối đa 10). Mỗi kết nối có khoá riêng, nên một câu lệnh chạy lâu chỉ chặn kết nối của nó.
- **Liệt kê kết nối đang mở.** Giao diện tự nhận lại các kết nối sau khi tải lại.
- **Đổi database ngay trong lõi**, giữ nguyên id kết nối. Mật khẩu chỉ nằm trong lõi, giao diện không giữ. Danh sách database luôn được tải, nên đã bỏ ô "Hiển thị tất cả database".
- **Nút Dừng** huỷ câu lệnh đang chạy trên máy chủ (cancel token), và báo "Đã dừng câu lệnh".
- **Chỉ báo transaction:** hiện "Transaction đang mở" / "Transaction lỗi" kèm nút COMMIT và ROLLBACK. Ngắt kết nối khi còn transaction thì hỏi xác nhận trước khi rollback.
- **Thông báo lỗi dễ hiểu:** sai mật khẩu, database không tồn tại, hết thời gian chờ, máy chủ tắt. Trước đây chỉ hiện "db error". Khi máy chủ mất, kết nối chết được bỏ khỏi danh sách.
- **Cột "Kết nối" luôn hiện:** gồm danh sách đang mở và đã lưu (có user@host:port, biểu tượng mật khẩu đã lưu), cùng nút "+" để thêm. Form thêm mới điền sẵn máy chủ đang dùng.
- **Trạng thái riêng cho từng kết nối:** SQL, kết quả, bảng đang chọn và thông báo được giữ riêng khi chuyển qua lại.
- **Mật khẩu đã lưu:** xoá hồ sơ thì xoá luôn mật khẩu trong Windows Credential Manager. Kết nối lại bằng mật khẩu đã lưu không tạo thêm mục mới.
- **Ô SQL:** gợi ý tên bảng/view và từ khoá (Ctrl+Space). Nhãn kết quả theo câu lệnh (`SELECT`, `UPDATE`, `ROLLBACK`…). Nút "Chép" chép kết quả dạng TSV.

| Kịch bản | Kết quả |
|---|---|
| Mở `shop` rồi thêm `crm`, chuyển qua lại, mỗi bên giữ trạng thái riêng | Đạt |
| Tải lại giao diện khi đang có 2 kết nối | Đạt, cả 2 được nhận lại |
| `pg_sleep(15)` trên `crm`: `shop` vẫn dùng được, bấm Dừng huỷ ngay | Đạt |
| `BEGIN; UPDATE` → đổi database bị chặn → ngắt kết nối hỏi xác nhận → COMMIT ghi vào DB | Đạt (kiểm bằng psql) |
| `BEGIN; SELECT 1/0` → "Transaction lỗi" → ROLLBACK | Đạt |
| Sai mật khẩu → lưu mật khẩu → kết nối lại không cần gõ → xoá hồ sơ thì mật khẩu biến khỏi Credential Manager | Đạt |
| Tắt Postgres khi đang kết nối, rồi kết nối lại khi máy chủ vẫn tắt, rồi bật lại | Đạt |
| Theme sáng | Đạt |

Test tự động `live_multiple_connections_switch_and_cancel` chạy trên server thật khi có biến `MAS_TEST_PG=host:port:user`.

## Chưa kiểm thử được
- Cửa sổ native: chưa được cấp quyền điều khiển cửa sổ app. Hai tab Database và Skills sau bản sửa `freezePrototype` mới chỉ được người viết commit đó kiểm.
- Orchestrator 3 pha, Codex (chưa cài trên máy), IIS (cần quyền admin), DevTunnel.
