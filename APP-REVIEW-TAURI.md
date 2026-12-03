# Review Multi-Agent Studio v2 — bàn giao cho Claude

Phạm vi là checkout Rust/Tauri + React tại commit `2dca1fe`. Ứng dụng phục vụ một người dùng trên Windows, có thể quản lý nhiều repo, nhiều phiên AI và các tiến trình dev đồng thời. Review đi qua giao diện, RPC, Git, vòng đời phiên AI, Apps Studio, PostgreSQL, lưu trữ và quy trình build.

## Cách xử lý

Đối chiếu từng mục với mã đang có. Chỉ sửa khi ca cụ thể còn xảy ra. Nếu đã sửa hoặc hành vi có chủ đích, ghi bằng chứng và bỏ qua mục đó. Ưu tiên P1, sau đó P2. Giữ các thay đổi đang có trong working tree. Dùng repo, tiến trình, dữ liệu tạm hoặc mock để kiểm thử. Với PostgreSQL, dùng mock cho ca liên quan đến thao tác ghi và transaction.

## P1 — Cần xử lý trước khi phát hành

### 1. Vùng chọn chỉ có khoảng trắng có thể chạy toàn bộ SQL

- **Bằng chứng từ mã** — `runSql` dùng giá trị vùng chọn sau `.trim()` hoặc toàn bộ buffer. Vùng có độ dài nhưng chỉ chứa khoảng trắng sẽ rơi vào nhánh chạy toàn bộ. Nếu buffer có lệnh ghi, người dùng có thể gửi nhầm câu lệnh. [DatabaseWorkspace.tsx](ui/src/renderer/components/database/DatabaseWorkspace.tsx#L347)
- **Tiêu chí sửa** — Phân biệt con trỏ đứng yên với vùng chọn có độ dài. Vùng chọn chỉ có khoảng trắng kết thúc thao tác. Kiểm tra qua cả nút Chạy SQL và Ctrl+Enter với IPC giả.

### 2. Chuyển database có thể làm rollback transaction đang mở

- **Bằng chứng từ mã** — `DbModule::connect` mở client mới rồi thay client cũ mà chỉ kiểm tra ID phiên. Nếu client cũ đang có transaction, việc đóng kết nối sẽ rollback phần chưa commit. [mas-db/src/lib.rs](crates/mas-db/src/lib.rs#L211)
- **Tiêu chí sửa** — Giữ phiên cũ khi transaction còn mở hoặc đang lỗi. Yêu cầu người dùng hoàn tất transaction trước khi chuyển. Nếu driver thiếu API xác định chắc chắn, làm rõ hành vi đóng phiên và lấy xác nhận trước khi thay. Kiểm tra với client giả, gồm phiên rảnh, transaction mở, transaction lỗi và kết nối đích thất bại.

### 3. Discard hoặc Stage có thể áp dụng sai hunk/dòng

- **Đã tái hiện trên Rust v2** — Test trên repo tạm mở diff có một hunk, thêm một hunk độc lập phía trên rồi gọi Discard bằng chỉ số cũ. Hunk mới bị xóa, còn hunk muốn hoàn tác vẫn nguyên. Cùng đường xử lý chỉ số phục vụ Stage và chọn từng dòng. [ops.rs](crates/mas-git/src/ops.rs#L373)
- **Tiêu chí sửa** — Đối chiếu định danh của diff hoặc hunk đã hiển thị trước khi sửa index hay working tree. Nếu nội dung đã đổi, báo tải lại. Test ca có hunk mới chen phía trên cho cả Discard và Stage.

### 4. Checkpoint có thể hợp lệ về hash nhưng thiếu thay đổi

- **Đã tái hiện trên Rust v2** — Khi mô phỏng Git add thất bại trong repo tạm, `capture_root` vẫn trả hash. Đọc trực tiếp tree cho thấy file chứa bản đã commit và thiếu thay đổi cục bộ. [checkpoint.rs](crates/mas-git/src/checkpoint.rs#L21)
- **Tiêu chí sửa** — Chỉ tạo checkpoint khi các bước chuẩn bị thành công. Phân biệt repo chưa có commit với lỗi đọc repo. Khi không chụp được, báo đúng trạng thái và chặn thao tác restore dựa trên snapshot thiếu. Test Git add thất bại trên repo tạm.

### 5. Worktree đã mất liên kết Git vẫn có thể được dùng để restore

- **Bằng chứng từ mã** — `session_work_dir` chỉ kiểm tra đường dẫn còn tồn tại. Nếu thư mục cũ được tạo lại nhưng Git không đăng ký nó, Git có thể tìm repo cha. Đường restore dùng repo mà Git tìm được. [orchestrator.rs](crates/mas-ai/src/orchestrator.rs#L67) · [turn_dir](crates/mas-ai/src/lib.rs#L221)
- **Tiêu chí sửa** — Xác minh đường dẫn là đúng worktree đã đăng ký của repo trước các thao tác trên phiên. `turn_dir` cũng cần xác nhận turn thuộc session được yêu cầu. Test thư mục worktree cũ đã tạo lại, turn từ phiên khác và worktree hợp lệ.

### 6. Xóa worktree thường có thể xóa file bị ignore

- **Bằng chứng** — Backend gọi Git trực tiếp sau khi kiểm tra worktree đã đăng ký. Git có thể xóa file ignored trong worktree sạch ngay cả khi không có `--force`. Hành vi này từng được xác nhận trên repo tạm. [worktree.rs](crates/mas-git/src/worktree.rs#L153)
- **Tiêu chí sửa** — Kiểm tra file ignored trước khi xóa và báo nguy cơ mất dữ liệu để người dùng quyết định. Test với file cấu hình ignored trong worktree tạm.

### 7. Gửi yêu cầu sửa conflict sang Chat có thể nhắm sai repo

- **Bằng chứng từ mã** — Git Studio gửi yêu cầu cho `activeSession` mà chưa so khớp thư mục phiên với repo của hộp conflict. Khi pane đang mở repo B nhưng phiên AI thuộc repo A, AI nhận yêu cầu sửa và stage trong ngữ cảnh sai. [GitWorkspace.tsx](ui/src/renderer/components/git/GitWorkspace.tsx#L1472)
- **Tiêu chí sửa** — Xác minh cùng repo và đúng worktree trước khi gửi. Giữ hộp conflict khi thiếu phiên phù hợp hoặc gửi thất bại. Test hai repo với phiên AI thuộc repo khác.

### 8. Stop trong Apps Studio vẫn có thể chọn nhầm watcher

- **Bằng chứng từ mã** — Sau khi dừng tiến trình đã xác minh, `stop` tiếp tục quét các tiến trình có đường dẫn khớp thư mục dự án. Một watcher hoặc build do người dùng khởi chạy riêng trong cùng thư mục có thể bị dừng. [manager.rs](crates/mas-apps/src/manager.rs#L540)
- **Tiêu chí sửa** — Tách nhận diện trạng thái khỏi quyền dừng. Chỉ dừng tiến trình có danh tính và quan hệ với phiên chạy đã xác minh. Test bằng danh sách tiến trình giả có watcher độc lập cùng thư mục.

### 9. Kiểm tra đường dẫn khi tạo file mới chưa kiểm tra đầy đủ thư mục cha

- **Bằng chứng từ mã** — `check_real` chỉ so đường dẫn thật khi đích tồn tại và canonicalize thành công. Luồng ghi file mới tiếp tục tạo thư mục hoặc ghi sau kiểm tra đó. Trên Windows, thư mục cha dạng junction có thể làm thao tác ra ngoài workspace. [paths.rs](crates/mas-core/src/paths.rs#L68) · [mas-fs/src/lib.rs](crates/mas-fs/src/lib.rs#L154)
- **Tiêu chí sửa** — Kiểm tra thư mục cha gần nhất đã tồn tại trước khi ghi. Áp dụng tại helper dùng chung và kiểm tra các caller có thao tác ghi. Thêm kiểm tra hồi quy cho đường dẫn nội bộ hợp lệ và đường dẫn bị từ chối.

## P2 — Nên sửa sau P1

### 10. PostgreSQL giới hạn kết quả sau khi đã nạp toàn bộ

- **Bằng chứng từ mã** — `simple_query` trả toàn bộ messages vào bộ nhớ rồi `collect` mới áp dụng giới hạn hiển thị. Truy vấn nhiều hàng vẫn có thể làm tiến trình Rust tăng RAM mạnh. [mas-db/src/lib.rs](crates/mas-db/src/lib.rs#L233)
- **Tiêu chí sửa** — Đọc kết quả theo luồng và chỉ giữ phần hiển thị trong ngân sách. Giữ đồng bộ giao thức khi vượt giới hạn và cho phép chạy truy vấn tiếp theo. Test bằng luồng giả lớn với nhiều tập kết quả.

### 11. Thoát app vẫn có thể để Dev Tunnel công khai

- **Bằng chứng từ mã** — Tauri đã chờ cleanup, nhưng chỉ chờ tối đa ba giây cho mỗi module. `stop_all_tunnels` chỉ phát cảnh báo khi dừng lỗi. Sau đó app vẫn thoát, kể cả khi chưa xác nhận tunnel truy cập ẩn danh đã dừng. [app-tauri/src/lib.rs](crates/app-tauri/src/lib.rs#L280) · [mas-core/src/module.rs](crates/mas-core/src/module.rs#L93) · [manager.rs](crates/mas-apps/src/manager.rs#L845)
- **Tiêu chí sửa** — Giữ trạng thái cho tới khi xác nhận tunnel dừng. Trả kết quả cleanup về luồng thoát, xử lý lỗi và đồng thời tránh mở tunnel mới trong khi đang dừng. Mock tunnel dừng chậm, báo lỗi và dừng thành công.

### 12. Kiểm tra workspace lỗi trên Windows khi đường dẫn có hai dạng

- **Đã tái hiện** — Test có sẵn `studio::tests::workspaces_upsert_case_insensitively` thất bại ở bước kiểm tra một file con chưa tồn tại. Trên máy kiểm thử, TEMP dùng dạng ngắn `ADMINI~1`, còn đường dẫn chuẩn hóa dùng `Administrator`. Đây là nguyên nhân phù hợp với việc workspace lưu đường dẫn chuẩn hóa nhưng đầu vào được so theo chuỗi trước khi chuẩn hóa. Hiện helper `is_inside_workspace` chỉ có caller trong test, nên chưa kết luận gây lỗi giao diện. [studio.rs](crates/mas-core/src/studio.rs#L180)
- **Tiêu chí sửa** — Chuẩn hóa hai đầu đường dẫn theo cùng quy tắc Windows, kể cả đích mới. Giữ chặn đường dẫn ngoài workspace. Phối hợp với mục 9 và chạy lại test hiện có.

### 13. Các chế độ TLS của URL PostgreSQL bị gộp

- **Bằng chứng từ mã** — Parser chấp nhận `require`, `verify-ca` và `verify-full` nhưng chuyển cả ba thành cùng một giá trị boolean. Lõi sau đó dùng TLS với bộ xác thực mặc định. Một cấu hình URL hợp lệ có thể báo lỗi do chính sách kiểm tra khác với mode đã nhập. [postgres-url.ts](ui/src/renderer/components/database/postgres-url.ts#L7) · [mas-db/src/lib.rs](crates/mas-db/src/lib.rs#L194)
- **Tiêu chí sửa** — Chỉ nhận các mode app thực sự hỗ trợ hoặc biểu diễn mode rõ ràng qua UI, profile và RPC. Giữ xác thực TLS mặc định. Kiểm tra parse và mapping bằng mock.

### 14. Ghi chú có thể mất đánh số checklist khi lưu

- **Bằng chứng từ mã** — Editor chuyển checklist sang biểu tượng, bỏ marker đánh số. Khi lưu, nó dựng lại tất cả mục thành danh sách gạch đầu dòng. Sửa một dòng khác cũng có thể thay đổi cấu trúc checklist. [note-editor.ts](ui/src/renderer/components/layout/note-editor.ts#L19)
- **Tiêu chí sửa** — Giữ kiểu và thứ tự checklist qua vòng mở, sửa và lưu. Test checklist đánh số, gạch đầu dòng và lồng nhau.

### 15. Bảng Git trong Apps Studio hiển thị số 0 khi diff upstream không đọc được

- **Bằng chứng từ mã** — Khi nhánh đang chậm hơn upstream nhưng `incomingChanges` trống, giao diện hiện “0 file đang sửa”. Trạng thái thiếu dữ liệu có thể bị hiểu là upstream không đổi file trước khi Pull. [AppGitPanel.tsx](ui/src/renderer/components/apps/AppGitPanel.tsx#L111)
- **Tiêu chí sửa** — Hiển thị riêng trạng thái không đọc được thay đổi upstream. Kiểm tra cả trạng thái diff lỗi và diff hợp lệ có số file bằng 0.

## Hành vi đã công bố

README ghi rõ v2 dùng thư mục dữ liệu riêng và không đọc dữ liệu v1. Chỉ xem đây là lỗi nếu yêu cầu phát hành có cam kết nâng cấp giữ lịch sử. README cũng ghi CI phát hành installer v2 chưa được triển khai. [README.md](README.md#L70)

## Kiểm tra và bàn giao

- Typecheck UI và production build UI đều qua. Vitest đạt **12/12**.
- Rust workspace, bỏ crate cửa sổ Tauri và chạy hết các target với `--no-fail-fast`, đạt **95/96**. Ca lỗi là `studio::tests::workspaces_upsert_case_insensitively` ở mục 12.
- Hai ca kiểm chứng bổ sung chạy trên repo tạm đã tái hiện mục 3 và 4. File test tạm đã được gỡ.
- Graphify hiện trỏ chủ yếu vào mã Electron cũ. Các kết luận được đối chiếu trực tiếp với mã trong `crates/` và `ui/`.

Chạy lại các lệnh sau khi sửa. Thêm hồi quy cho mục đã xác nhận và ghi rõ kết quả từng mục.

```powershell
cargo test --locked --workspace --exclude app-tauri
cargo build --locked -p app-tauri
npm --prefix ui run typecheck
npm --prefix ui test
npm --prefix ui run build
```

Lần smoke test ngầm trước đã qua Git mở repo tạm, xem diff, stage/unstage, Ghi chú nhanh, hiển thị form PostgreSQL và mở/hủy form thêm ứng dụng. Smoke test dùng UI v2 với lõi Rust thật. Kết quả đó không bao phủ lỗi cạnh tranh, native dialog, PostgreSQL thật, IIS, Dev Tunnel hoặc bộ cài nâng cấp.
