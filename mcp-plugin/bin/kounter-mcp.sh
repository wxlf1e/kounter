#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

find_node() {
  if command -v node >/dev/null 2>&1; then
    command -v node
    return 0
  fi
  for candidate in /opt/homebrew/bin/node /usr/local/bin/node; do
    if [ -x "$candidate" ]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done
  local nvm_node
  nvm_node="$(ls -1d "$HOME"/.nvm/versions/node/*/bin/node 2>/dev/null | tail -n 1 || true)"
  if [ -n "$nvm_node" ] && [ -x "$nvm_node" ]; then
    printf '%s\n' "$nvm_node"
    return 0
  fi
  return 1
}

NODE_BIN="$(find_node || true)"
if [ -z "$NODE_BIN" ]; then
  echo "kounter-mcp: cannot locate node binary (checked PATH, /opt/homebrew/bin, /usr/local/bin, ~/.nvm)." >&2
  exit 1
fi

exec "$NODE_BIN" "$SCRIPT_DIR/../server/kounter-mcp.mjs" "$@"
