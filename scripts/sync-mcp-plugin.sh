#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SRC_DIR="$SCRIPT_DIR/../mcp-plugin"
DEST_DIR="${1:-$HOME/.gemini/config/plugins/kounter}"

mkdir -p "$DEST_DIR/assets" "$DEST_DIR/bin" "$DEST_DIR/server" "$DEST_DIR/skills/kounter" "$DEST_DIR/rules"

cp "$SRC_DIR/plugin.json" "$DEST_DIR/plugin.json"
cp "$SRC_DIR/mcp_config.json" "$DEST_DIR/mcp_config.json"
cp "$SRC_DIR/assets/logo.svg" "$DEST_DIR/assets/logo.svg"
cp "$SRC_DIR/bin/kounter-mcp.sh" "$DEST_DIR/bin/kounter-mcp.sh"
cp "$SRC_DIR/server/kounter-mcp.mjs" "$DEST_DIR/server/kounter-mcp.mjs"
cp "$SRC_DIR/skills/kounter/SKILL.md" "$DEST_DIR/skills/kounter/SKILL.md"
cp "$SRC_DIR/rules/AGENTS.md" "$DEST_DIR/rules/AGENTS.md"

chmod +x "$DEST_DIR/bin/kounter-mcp.sh"
echo "Synced kounter plugin to $DEST_DIR"
