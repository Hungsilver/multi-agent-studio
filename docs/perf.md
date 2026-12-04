# Hiệu năng Multi-Agent Studio

Đo ngày 02/12/2026 trên máy Windows 11, lúc app rảnh, khoảng 12 giây sau khi mở (bản build production Tauri + Rust). "Private" là bộ nhớ riêng (private bytes), cộng cho cả cây tiến trình, kể cả WebView2.

| Chỉ số | Kết quả (Tauri + Rust) | Ghi chú |
|---|---|---|
| RAM private | **173 MB** (7 tiến trình) | |
| RAM working set | 386 MB | WebView2 dùng chung DLL hệ thống |
| Tiến trình lõi | **18 MB** private (Rust) | |
| File chạy | **18,9 MB** exe | |
| Cửa sổ hiện | **0,84 s** | ngân sách < 1 s: đạt |
| DOMContentLoaded | **138 ms** | |
| JS heap lúc rảnh | 5 MB | |
| Bundle UI khởi động | **1,03 MB** (gzip 282 KB) | Lazy-load Monaco, Shiki, xterm theo workspace |
| `listDevApps` (Apps, kèm số liệu) | **~50 ms** | `sysinfo` + probe song song |
| Ghi stream AI | 1 transaction mỗi 250 ms | Gộp delta theo batch |
| Lưu dữ liệu | SQLite WAL | Ghi từng trang, có index và FK |

Ngân sách hiệu năng:
- RAM lúc rảnh dưới 200 MB: **đạt** (173 MB).
- Mở app dưới 1 giây: **đạt** (0,84 s).
- Ba phiên AI stream song song, DB 1 GB, log 100 MB: **chưa đo** (cần dữ liệu tải lớn).
