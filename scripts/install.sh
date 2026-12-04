#!/usr/bin/env bash
set -euo pipefail

# Kounter 1-command installer / updater for macOS
# Usage:
#   KOUNTER_REPO="org/kounter" curl -fsSL https://raw.githubusercontent.com/<org>/<repo>/main/scripts/install.sh | bash
# Or set DEFAULT_REPO below once you push Kounter to GitHub.

REPO="${KOUNTER_REPO:-YOUR_ORG/kounter}"
APP_NAME="Kounter.app"
DEST_APP="/Applications/${APP_NAME}"

if [[ "$REPO" == "YOUR_ORG/kounter" ]]; then
  echo "Loi: Hay dat bien KOUNTER_REPO='org/repo' hoac sua DEFAULT_REPO trong scripts/install.sh"
  exit 1
fi

ARCH="$(uname -m)"
echo "==> Dang kiem tra ban Kounter moi nhat tu github.com/${REPO} (${ARCH})..."

RELEASE_JSON="$(curl -fsSL "https://api.github.com/repos/${REPO}/releases/latest")"
DMG_URL="$(
  printf '%s' "$RELEASE_JSON" | python3 -c '
import json, sys, platform
data = json.load(sys.stdin)
arch = platform.machine().lower()
assets = data.get("assets", [])
dmgs = [a["browser_download_url"] for a in assets if a.get("name", "").endswith(".dmg")]
preferred = [u for u in dmgs if ("aarch64" in u or "arm64" in u) == (arch in ("arm64", "aarch64"))]
print((preferred or dmgs or [""])[0])
'
)"

if [[ -z "$DMG_URL" ]]; then
  echo "Khong tim thay file .dmg trong ban release moi nhat cua ${REPO}."
  exit 1
fi

TMP_DIR="$(mktemp -d)"
MOUNT_DIR="${TMP_DIR}/mnt"
DMG_FILE="${TMP_DIR}/Kounter.dmg"
mkdir -p "$MOUNT_DIR"

cleanup() {
  hdiutil detach "$MOUNT_DIR" -quiet 2>/dev/null || true
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

echo "==> Dang tai: ${DMG_URL}"
curl -fL --progress-bar "$DMG_URL" -o "$DMG_FILE"

echo "==> Dang dong Kounter (neu dang chay)..."
pkill -f "Kounter.app/Contents/MacOS/figma-agy-studio" 2>/dev/null || true
sleep 1

echo "==> Dang cai dat vao ${DEST_APP}..."
hdiutil attach "$DMG_FILE" -mountpoint "$MOUNT_DIR" -nobrowse -quiet
rm -rf "$DEST_APP"
cp -R "${MOUNT_DIR}/${APP_NAME}" "$DEST_APP"

echo "==> Go Gatekeeper quarantine..."
xattr -cr "$DEST_APP" || true

echo "==> Hoan tat! Dang mo Kounter..."
open "$DEST_APP"
