# Kounter (Rust / Tauri v2)

IDE desktop siêu nhẹ viết bằng **Rust (Tauri v2 + Axum + Tokio)** và **Svelte 5 + Tailwind CSS 4 + Lucide Icons**, thiết kế theo chuẩn **VS Code Dark Modern** với Activity Bar, Explorer Sidebar kéo giãn được, Command Center (`⌘K`), Editor Tabs và Status Bar.

## Khởi chạy nhanh

```bash
./figma-agy-studio-rs/start.sh
```

Hoặc mở trực tiếp gói ứng dụng macOS:
`figma-agy-studio-rs/src-tauri/target/release/bundle/macos/Kounter.app`

## Đóng gói gửi đồng nghiệp dùng thử

```bash
cd figma-agy-studio-rs
./scripts/package-share.sh
```

Script tự động build bản release `Kounter.app`, ad-hoc codesign, gom kèm `figma-plugin/`, trình cài nhanh `CAI_DAT_NHANH.command` và `HUONG_DAN_DONG_NGHIEP.md` vào `dist-share/Kounter-Share.zip` (sạch 100%, không chứa đường dẫn cá nhân hay dữ liệu task cũ).

## Phát triển & Kiểm chứng

```bash
cd figma-agy-studio-rs

# Chạy chế độ dev (hot-reload UI + biên dịch Rust)
npm run app:dev

# Kiểm tra TypeScript / Svelte 5
npm run check

# Chạy toàn bộ test Rust (backend + VDI packager)
cargo test --manifest-path src-tauri/Cargo.toml --workspace

# Build gói macOS .app
npm run app:build
```

## Kiến trúc & Tính năng chính

- **Figma Plugin Bridge (`127.0.0.1:4789`)**: Nhận thiết kế + biến thể + SVG/PNG trực tiếp từ Figma Design & Dev Mode, tự động tối ưu SVG an toàn (`currentColor` bỏ qua mask/defs, bảo toàn `opacity`/`<style>`/`aria-*`, giữ đúng kích thước gốc, tách icon `ic_*.svg` và ảnh minh họa `img_*.svg`).
- **Phân luồng TLNV & OpenAPI**: Đọc `.md`/`.docx`/`.txt` và OpenAPI JSON/YAML (giải đệ quy `$ref`/`allOf`/`oneOf`), dựng sơ đồ Swimlane + Sequence Diagram có chỉnh sửa trực tiếp.
- **AGY Agent Runner**: Chạy Plan/Code streaming qua CLI `agy`, tự gắn `--add-dir` cho tài liệu liên kết, hiển thị công cụ đang chạy, cảnh báo khi bị từ chối quyền kèm nút bật Auto-approve 1 chạm.
- **Git Diff Explorer**: Xem diff 2 cột / 1 cột + xem trước ảnh/SVG, stage/unstage/discard an toàn (bảo vệ thư mục, hỗ trợ đổi tên & conflict), review code theo phạm vi.
- **VDI Packager (4-Tier Non-Destructive)**: Xuất `vdi-apply.ps1` thuần 7-bit ASCII + Gzip Base64, tự kiểm thử trong sandbox cô lập (không chạm repo thật), bảo toàn BOM/CRLF/LF và code đồng nghiệp.
- **TLGP Standalone**: Annotator tích hợp + engine Python độc lập (chỉ cần Python 3 + `Pillow` + `python-docx`), hỗ trợ cả chế độ Tạo mới và Nâng cấp (Git Delta), xuất Word `.docx` và đẩy trực tiếp lên Google Docs.
- **Cài đặt & Kiểm tra môi trường (`⌘,`)**: Cho phép chọn thư mục Repo mặc định, cấu hình đường dẫn `agy`/Python/cổng Bridge và kiểm tra trạng thái môi trường trên máy bất kỳ.

## Phím tắt

- `⌘K` — Command Center (Bảng lệnh nhanh)
- `⌘B` — Thu gọn / mở rộng thanh Explorer Sidebar
- `⌘N` — Tạo tính năng mới
- `⌘,` — Mở Cài đặt & Kiểm tra môi trường
- `⌘1` … `⌘6` — Chuyển nhanh 6 phân hệ (`Đầu vào`, `Phân luồng`, `Agent`, `Git Diff`, `VDI`, `TLGP`)
- `⌘Enter` — Chạy hành động chính của tab hiện tại
