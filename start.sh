#!/usr/bin/env bash
set -euo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if [ -z "${STUDIO_DEFAULT_REPO:-}" ] && git -C "${DIR}" rev-parse --show-toplevel >/dev/null 2>&1; then
  export STUDIO_DEFAULT_REPO="$(git -C "${DIR}" rev-parse --show-toplevel)"
fi

stop_if_running() {
  local pattern="$1"
  if pgrep -f "${pattern}" >/dev/null 2>&1; then
    pkill -f "${pattern}" || true
    for _ in $(seq 1 15); do
      if ! pgrep -f "${pattern}" >/dev/null 2>&1; then
        break
      fi
      sleep 0.2
    done
  fi
}

# Dừng phiên bản cũ nếu đang chạy để tránh xung đột cổng Bridge (4789)
stop_if_running "figma-agy-studio/dist-app"
stop_if_running "Figma AGY Studio.app/Contents/MacOS/"
stop_if_running "Kounter.app/Contents/MacOS/"

APP_PATH="${DIR}/src-tauri/target/release/bundle/macos/Kounter.app"
if [ -d "${APP_PATH}" ]; then
  if [ -n "${STUDIO_DEFAULT_REPO:-}" ]; then
    open --env "STUDIO_DEFAULT_REPO=${STUDIO_DEFAULT_REPO}" "${APP_PATH}"
  else
    open "${APP_PATH}"
  fi
  exit 0
fi

exec npm --prefix "${DIR}" run app:dev
