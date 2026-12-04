#!/usr/bin/env bash
set -euo pipefail

# Bump version across package.json, Cargo.toml, tauri.conf.json, then commit, tag & push.
# Usage: ./scripts/release.sh 2.0.1

VERSION="${1:-}"
if [[ ! "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "Usage: ./scripts/release.sh <major.minor.patch>  (vi du: ./scripts/release.sh 2.0.1)"
  exit 1
fi

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

if [[ -n "$(git status --porcelain)" ]]; then
  echo "Working tree dang co file chua commit. Hay commit hoac stash truoc khi release."
  exit 1
fi

python3 - "$VERSION" <<'PY'
import json, re, sys
from pathlib import Path

ver = sys.argv[1]

pkg_path = Path("package.json")
pkg = json.loads(pkg_path.read_text("utf-8"))
pkg["version"] = ver
pkg_path.write_text(json.dumps(pkg, indent=2, ensure_ascii=False) + "\n", "utf-8")

conf_path = Path("src-tauri/tauri.conf.json")
conf = json.loads(conf_path.read_text("utf-8"))
conf["version"] = ver
conf_path.write_text(json.dumps(conf, indent=2, ensure_ascii=False) + "\n", "utf-8")

cargo_path = Path("src-tauri/Cargo.toml")
cargo = cargo_path.read_text("utf-8")
cargo_new, n = re.subn(r'(?m)^version\s*=\s*"[^"]+"', f'version = "{ver}"', cargo, count=1)
assert n == 1, "Khong tim thay version trong src-tauri/Cargo.toml"
cargo_path.write_text(cargo_new, "utf-8")
PY

git add package.json src-tauri/tauri.conf.json src-tauri/Cargo.toml
git commit -m "chore(release): bump version to v${VERSION}"
git tag "v${VERSION}"
git push origin HEAD
git push origin "v${VERSION}"

echo "==> Da day tag v${VERSION}! GitHub Actions dang tu dong build ban macOS (.dmg) & Windows (.exe)."
