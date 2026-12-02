# Hiệu năng v2 so với v1

Đo ngày 02/12/2026 trên cùng một máy Windows 11, lúc app rảnh, khoảng 12 giây sau khi mở. "Private" là bộ nhớ riêng (private bytes), cộng cho cả cây tiến trình, kể cả WebView2 hoặc Chromium.

| Chỉ số | v1 Electron (bản build) | v2 Tauri + Rust (production) | Thay đổi |
|---|---|---|---|
| RAM private | 318 MB (4 tiến trình) | **173 MB** (7 tiến trình) | −46% |
| RAM working set | 444 MB | 386 MB | −13% (WebView2 dùng chung DLL hệ thống) |
| Tiến trình lõi | Node + Electron main | **18 MB** private (Rust) | |
| File chạy | Electron runtime (~200 MB khi cài) | **18,9 MB** exe | |
| Cửa sổ hiện | không đo | **0,84 s** | ngân sách < 1 s: đạt |
| DOMContentLoaded | không đo | **138 ms** | |
| JS heap lúc rảnh | không đo | 5 MB | |
| Bundle UI khởi động | 5,77 MB (Monaco, Shiki, xterm, 14 workspace) | **1,03 MB** (gzip 282 KB) | −82% |
| `listDevApps` (Apps, kèm số liệu) | PowerShell CIM ~1 s/lần | **~50 ms** | sysinfo + probe song song |
| Ghi stream AI | 1 lệnh SQL cho mỗi token, ghi lại cả file DB | 1 transaction mỗi 250 ms, gộp delta | |
| Lưu dữ liệu | sql.js: cả DB nằm trong RAM, ghi lại cả file | SQLite WAL, ghi từng trang, có index và FK | |

Ngân sách trong plan:
- RAM lúc rảnh dưới 200MB: **đạt** (173MB).
- Mở app dưới 1 giây: **đạt** (0,84s).
- Ba phiên AI stream song song, DB 1GB, log 100MB: **chưa đo**. Cần dữ liệu tải lớn.
