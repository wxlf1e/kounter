#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SHARE_ROOT="${ROOT_DIR}/dist-share"
BUNDLE_DIR="${SHARE_ROOT}/Kounter-Share"
ZIP_PATH="${SHARE_ROOT}/Kounter-Share.zip"
APP_SRC="${ROOT_DIR}/src-tauri/target/release/bundle/macos/Kounter.app"

echo "==> [1/5] Building macOS release bundle (Kounter.app)..."
cd "${ROOT_DIR}"
rm -rf "${ROOT_DIR}/src-tauri/target/release/bundle/macos/Figma AGY Studio.app"
npm run tauri build -- --bundles app

if [ ! -d "${APP_SRC}" ]; then
  echo "ERROR: Build did not produce ${APP_SRC}" >&2
  exit 1
fi

echo "==> [2/5] Ad-hoc signing Kounter.app..."
codesign --force --deep --sign - "${APP_SRC}"

echo "==> [3/5] Assembling clean share folder..."
rm -rf "${SHARE_ROOT}/Figma-AGY-Studio-Share" "${SHARE_ROOT}/Figma-AGY-Studio-Share.zip" "${BUNDLE_DIR}" "${ZIP_PATH}"
mkdir -p "${BUNDLE_DIR}/figma-plugin"

ditto "${APP_SRC}" "${BUNDLE_DIR}/Kounter.app"
cp "${ROOT_DIR}/figma-plugin/manifest.json" "${BUNDLE_DIR}/figma-plugin/manifest.json"
cp "${ROOT_DIR}/figma-plugin/code.js" "${BUNDLE_DIR}/figma-plugin/code.js"
cp "${ROOT_DIR}/figma-plugin/ui.html" "${BUNDLE_DIR}/figma-plugin/ui.html"

cat <<'EOF' > "${BUNDLE_DIR}/CAI_DAT_NHANH.command"
#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SRC_APP="${SCRIPT_DIR}/Kounter.app"
DEST_APP="/Applications/Kounter.app"

echo "============================================================"
echo "           CAI DAT NHANH - KOUNTER (macOS)"
echo "============================================================"
echo ""

if [ ! -d "${SRC_APP}" ]; then
  echo "[LOI] Khong tim thay 'Kounter.app' cung thu muc!"
  read -r -p "Nhan Enter de dong..."
  exit 1
fi

for pat in "Kounter.app/Contents/MacOS/" "Figma AGY Studio.app/Contents/MacOS/"; do
  if pgrep -f "${pat}" >/dev/null 2>&1; then
    echo "-> Dang dung phien ban cu dang chay..."
    pkill -f "${pat}" || true
    sleep 0.5
  fi
done

echo "-> Dang sao chep vao /Applications/Kounter.app ..."
rm -rf "${DEST_APP}"
ditto "${SRC_APP}" "${DEST_APP}"

echo "-> Dang go co quarantine de macOS cho phep mo app..."
xattr -dr com.apple.quarantine "${DEST_APP}" 2>/dev/null || true

echo ""
echo "=== KIEM TRA NHANH MOI TRUONG ==="
check_cmd() {
  local name="$1"
  local hint="$2"
  if command -v "${name}" >/dev/null 2>&1; then
    echo "  [OK]   ${name}: $(command -v "${name}")"
  else
    echo "  [THIEU] ${name} - ${hint}"
  fi
}

export PATH="/opt/homebrew/bin:/usr/local/bin:$HOME/.local/bin:$HOME/.claude/local:$HOME/.gemini/antigravity/bin:/Applications/Antigravity.app/Contents/Resources/app/bin:$PATH"
if [ -d "$HOME/.nvm/versions/node" ]; then
  LATEST_NVM="$(ls -1 "$HOME/.nvm/versions/node" 2>/dev/null | sort -V | tail -n 1 || true)"
  if [ -n "${LATEST_NVM}" ] && [ -d "$HOME/.nvm/versions/node/${LATEST_NVM}/bin" ]; then
    export PATH="$HOME/.nvm/versions/node/${LATEST_NVM}/bin:$PATH"
  fi
fi
check_cmd git "Can thiet cho Git Diff, VDI Packager & TLGP Nang cap"
check_cmd node "Can thiet cho VDI self-test & Live DOM Capture TLGP (cai qua brew install node hoac nvm)"
check_cmd python3 "Can thiet cho TLGP ve anh danh so & xuat Word .docx"

FOUND_AGENTS=""
for ag in agy claude codex gemini; do
  if command -v "${ag}" >/dev/null 2>&1; then
    FOUND_AGENTS="${FOUND_AGENTS} ${ag}"
    echo "  [OK]   AI Agent CLI (${ag}): $(command -v "${ag}")"
  fi
done
if [ -z "${FOUND_AGENTS}" ]; then
  echo "  [LUU Y] Chua thay Agent CLI (agy / claude / codex / gemini) trong PATH."
  echo "          -> Ban co the cai 1 trong cac CLI tren, HOAC dung nut 'Copy Prompt Agent ngoai' cho Cursor / Windsurf / Copilot."
fi

if [ -x "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" ] || [ -x "/Applications/Chromium.app/Contents/MacOS/Chromium" ]; then
  echo "  [OK]   Google Chrome / Chromium (san sang chup Live DOM Capture TLGP)"
else
  echo "  [LUU Y] Chua thay Google Chrome (tuy chon - can de tu chup man hinh Live App cho TLGP)"
fi

if command -v python3 >/dev/null 2>&1; then
  if python3 -c "import PIL, docx" >/dev/null 2>&1; then
    echo "  [OK]   Python TLGP libs (Pillow + python-docx)"
  else
    echo "  [LUU Y] De xuat TLGP (.docx), chay lenh: python3 -m pip install Pillow python-docx"
  fi
fi

echo ""
echo "=== BUOC TIEP THEO ==="
echo "1. Mo Figma Desktop -> Plugins -> Development -> Import plugin from manifest..."
echo "   Chon file: ${SCRIPT_DIR}/figma-plugin/manifest.json"
echo "2. Trong Kounter, bam Cmd+, (Cai dat) de chon thu muc Repo va kiem tra AI Agent CLI da nhan dien."
echo ""
echo "-> Dang mo Kounter..."
open "${DEST_APP}"
echo ""
read -r -p "Cai dat hoan tat! Nhan Enter de dong cua so nay..."
EOF
chmod +x "${BUNDLE_DIR}/CAI_DAT_NHANH.command"

cat <<'EOF' > "${BUNDLE_DIR}/HUONG_DAN_DONG_NGHIEP.md"
# Hướng dẫn cài đặt & dùng thử Kounter

Bộ gói này bao gồm ứng dụng desktop **Kounter** (macOS) và **Figma Plugin Kounter** đồng bộ thiết kế sang IDE, hỗ trợ **Multi-Agent** (`Antigravity`, `Claude Code`, `Codex`, `Gemini CLI`, hoặc bất kỳ Agent ngoài nào qua **Copy Prompt**) và **Tự động chụp ảnh + đánh số + sinh TLGP**.

## 1. Cài đặt nhanh (30 giây)

1. Giải nén file `Kounter-Share.zip`.
2. Nhấp đúp file **`CAI_DAT_NHANH.command`** (nếu macOS hỏi xác nhận lần đầu, chuột phải chọn **Open → Open**).
   - Script sẽ tự copy `Kounter.app` vào `/Applications`, gỡ cờ Gatekeeper (`com.apple.quarantine`), kiểm tra nhanh môi trường và mở ứng dụng.
3. Mở **Figma Desktop**:
   - Vào menu **Plugins → Development → Import plugin from manifest…**
   - Chọn file `figma-plugin/manifest.json` nằm trong thư mục vừa giải nén.

## 2. Thiết lập lần đầu & Kết nối Agent trong Kounter (`⌘,`)

1. Mở **Cài đặt** bằng nút bánh răng ở góc dưới thanh bên trái (hoặc phím tắt **`⌘,`**).
2. Chọn **Thư mục Repo mặc định** (ví dụ thư mục dự án frontend trên máy của bạn).
3. Ở mục **Kết nối AI Agent CLI**:
   - Kounter **tự động phát hiện** mọi Agent CLI đang có trên máy bạn: **`agy`** (Antigravity), **`claude`** (Claude Code), **`codex`** (OpenAI Codex), **`gemini`** (Gemini CLI), hoặc chọn **CLI tùy chỉnh** nếu dùng lệnh nội bộ.
   - Nếu bạn dùng Agent dạng IDE Chat (Cursor, Windsurf, Copilot, Antigravity Chat…) không có CLI: chỉ cần dùng nút **Copy Prompt Agent ngoài** ở tab **TLGP** hoặc **Agent** — Kounter sẽ tự chuẩn bị sẵn toàn bộ script + ngữ cảnh rồi copy prompt tối ưu vào clipboard để bạn dán và chạy ngay!
4. Kiểm tra bảng **Trạng thái môi trường** ngay trong hộp thoại Cài đặt:
   - **`git`**: bắt buộc cho tab Git Diff, Đóng gói VDI & TLGP Nâng cấp.
   - **`node`**: bắt buộc để chạy self-test VDI & script chụp ảnh Live App (`tlgp_live_capture.mjs`).
   - **`Chrome / Chromium`**: giúp Agent tự chụp màn hình thật + đo tọa độ DOM chính xác từng pixel khi tạo TLGP (tự động mở rộng bảng cuộn ngang để không cắt cột).
   - **`python3` + `Pillow` + `python-docx`**: cần để vẽ khung đỏ đánh số & xuất Word `.docx` ở tab TLGP. Nếu thiếu, chạy:
     ```bash
     python3 -m pip install Pillow python-docx
     ```

## 3. Quy trình làm việc 6 phân hệ (`⌘1` … `⌘6`)

| Phím | Phân hệ | Công dụng chính |
|---|---|---|
| `⌘1` | **Đầu vào** | Nhận màn hình + biến thể + SVG/PNG từ Figma Plugin Kounter, đính kèm tài liệu TLNV (`.md`/`.docx`/`.txt`) và Swagger/OpenAPI (`.json`/`.yaml`). |
| `⌘2` | **Phân luồng** | Tự đọc TLNV & API (dùng chính Agent CLI trên máy bạn) để dựng sơ đồ Swimlane + Sequence Diagram có chỉnh sửa trực tiếp và đối chiếu thay đổi. |
| `⌘3` | **Agent** | Chạy trực tiếp Agent CLI (`agy` / `claude` / `codex` / `gemini` / custom) ở chế độ **Plan** hoặc **Code**, hỗ trợ stream realtime & **Copy Prompt** cho IDE ngoài. |
| `⌘4` | **Git Diff** | Xem diff 2 cột / 1 cột + xem trước ảnh/SVG, stage/unstage/discard/commit và chạy Review code theo phạm vi. |
| `⌘5` | **VDI** | Đóng gói nhanh `vdi-apply.ps1` (thuần 7-bit ASCII, bảo toàn code đồng nghiệp & CRLF/LF, tự test sandbox trước khi xuất). |
| `⌘6` | **TLGP** | **Tự động chụp ảnh Live DOM (Chrome) → tự đánh số ≤ 20 đơn vị/component → xuất `.docx`, `spec.json` & đẩy Google Docs** (hỗ trợ cả Tạo mới và Nâng cấp theo Git Delta; vẫn có tùy chọn chỉnh khung tay hoặc **Copy Prompt Agent ngoài**). |

## 4. Phím tắt hữu ích

- **`⌘K`**: Mở Command Center (tìm nhanh feature / chạy lệnh).
- **`⌘B`**: Ẩn / hiện thanh Explorer Sidebar để mở rộng tối đa không gian làm việc.
- **`⌘N`**: Tạo tính năng mới.
- **`⌘,`**: Mở Cài đặt, chọn AI Agent CLI & Kiểm tra môi trường.
- **`⌘Enter`**: Chạy tác vụ chính của tab hiện tại.

## 5. Xử lý sự cố thường gặp

- **Figma Plugin báo không kết nối được Kounter**: đảm bảo ứng dụng `Kounter` đang mở (biểu tượng Bridge màu xanh ở thanh trạng thái dưới cùng, cổng mặc định `4789`).
- **macOS chặn mở app không rõ nhà phát triển**: chạy lại `CAI_DAT_NHANH.command` hoặc chạy lệnh `xattr -dr com.apple.quarantine "/Applications/Kounter.app"`.
- **Agent báo thiếu quyền ghi file**: bật công tắc **Tự động duyệt** (Auto-approve) ngay trên thông báo hoặc trong thanh cấu hình.
- **Đổi sang Agent khác trên máy** (ví dụ chuyển từ `agy` sang `claude` hoặc `codex`): mở `⌘,` → bấm chọn chip Agent trong mục **Kết nối AI Agent CLI** → Lưu cài đặt.
EOF

echo "==> [4/5] Verifying zero personal home paths or private data in share text files..."
if grep -rnE '/Users/[A-Za-z0-9._-]+/' "${BUNDLE_DIR}/figma-plugin" "${BUNDLE_DIR}/CAI_DAT_NHANH.command" "${BUNDLE_DIR}/HUONG_DAN_DONG_NGHIEP.md" "${BUNDLE_DIR}/Kounter.app/Contents/Info.plist" >/dev/null 2>&1; then
  echo "ERROR: Personal /Users/... path found in share bundle!" >&2
  grep -rnE '/Users/[A-Za-z0-9._-]+/' "${BUNDLE_DIR}/figma-plugin" "${BUNDLE_DIR}/CAI_DAT_NHANH.command" "${BUNDLE_DIR}/HUONG_DAN_DONG_NGHIEP.md" "${BUNDLE_DIR}/Kounter.app/Contents/Info.plist" >&2
  exit 1
fi

echo "==> [5/5] Creating macOS-safe zip archive..."
ditto -c -k --sequesterRsrc --keepParent "${BUNDLE_DIR}" "${ZIP_PATH}"

SIZE_HUMAN="$(du -sh "${ZIP_PATH}" | awk '{print $1}')"
echo ""
echo "DONE! Share bundle ready:"
echo "  Folder: ${BUNDLE_DIR}"
echo "  Zip   : ${ZIP_PATH} (${SIZE_HUMAN})"
