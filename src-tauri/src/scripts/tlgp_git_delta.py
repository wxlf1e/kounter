#!/usr/bin/env python3
"""Pure-code Git Delta Analyzer for Viettel OA TLGP Upgrade Mode (TLGP Nâng cấp).

Compares an upgrade branch (HEAD / working tree) against a base ref (default: `master`)
and outputs a structured JSON + Markdown delta report containing ONLY:
  1. New Angular components (`new_components`)
  2. Modified Angular components (`modified_components`) with added/removed HTML selectors,
     child tags (`<app-*>`, `<th>`, `<button>`, `<input>`), CSS classes, TS methods, and i18n keys
  3. Unchanged sibling components inside the same feature scope (`unchanged_components`, excluded)
  4. Added / Modified API endpoints from changed services (automatically following imports)
  5. Added / Modified Vietnamese i18n labels from `src/assets/i18n/vi.json`

Usage:
  python tlgp_git_delta.py --repo /path/to/repo --base master \
    --scope src/app/features/oa-management/employee-management \
    --out delta_report.json [--summary-md delta_summary.md]
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path
from typing import Any


def run_git(repo: Path, args: list[str], allow_fail: bool = False) -> str:
    proc = subprocess.run(
        ["git", "-C", str(repo), *args],
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0 and not allow_fail:
        raise RuntimeError(f"git {' '.join(args)} failed: {proc.stderr.strip()}")
    return proc.stdout


def resolve_base_ref(repo: Path, base: str) -> str:
    for cand in (base, f"origin/{base}", "main", "origin/main"):
        out = run_git(repo, ["rev-parse", "--verify", cand], allow_fail=True).strip()
        if out:
            return cand
    raise RuntimeError(f"Không tìm thấy nhánh gốc '{base}' trong repo {repo}")


def is_spec_file(rel_path: str) -> bool:
    return rel_path.endswith(".spec.ts") or rel_path.endswith(".test.ts")


def flatten_json(obj: Any, prefix: str = "") -> dict[str, str]:
    out: dict[str, str] = {}
    if isinstance(obj, dict):
        for k, v in obj.items():
            full = f"{prefix}.{k}" if prefix else str(k)
            if isinstance(v, dict):
                out.update(flatten_json(v, full))
            else:
                out[full] = str(v)
    return out


I18N_KEY_RE = re.compile(r"""['"]([a-zA-Z0-9_-]+\.[a-zA-Z0-9_.-]+)['"]\s*\|\s*translate""")


def extract_th_semantic_keys(html_src: str) -> list[str]:
    """Extract semantic column identifiers (i18n key, aria-label, or text) from <th> blocks."""
    keys: list[str] = []
    for m in re.finditer(r"<th\b([^>]*)>(.*?)</th>", html_src, flags=re.DOTALL | re.IGNORECASE):
        attrs, inner = m.group(1), m.group(2)
        i18n_m = I18N_KEY_RE.search(inner)
        if i18n_m:
            keys.append(i18n_m.group(1))
            continue
        if re.search(r'type="checkbox"', inner):
            keys.append("checkbox_select_all")
            continue
        cls_m = re.search(r'class="([^"]+)"', attrs)
        plain = re.sub(r"<[^>]+>", " ", inner)
        plain = re.sub(r"\s+", " ", plain).strip()
        if plain:
            keys.append(plain[:40])
        elif cls_m:
            keys.append(cls_m.group(1).strip())
    return sorted(set(keys))


def extract_html_delta(diff_text: str, old_html: str = "", new_html: str = "") -> dict[str, Any]:
    added_lines: list[str] = []
    removed_lines: list[str] = []
    for line in diff_text.splitlines():
        if line.startswith("+++") or line.startswith("---"):
            continue
        if line.startswith("+"):
            added_lines.append(line[1:])
        elif line.startswith("-"):
            removed_lines.append(line[1:])

    added_blob = "\n".join(added_lines)
    removed_blob = "\n".join(removed_lines)

    def extract_signals(blob: str) -> dict[str, list[str]]:
        app_tags = sorted(set(re.findall(r"<(app-[a-z0-9-]+)\b", blob)))
        classes = sorted(set(re.findall(r'class="([^"]+)"', blob)))
        flat_classes = sorted({c for grp in classes for c in grp.split() if c and not c.startswith("text-")})
        i18n_keys = sorted(set(I18N_KEY_RE.findall(blob)))
        th_classes = sorted(set(re.findall(r"<th[^>]*class=\"([^\"]+)\"", blob)))
        handlers = sorted(set(re.findall(r"\((?:click|change|input|submit|[a-zA-Z]+)\)=\"([a-zA-Z0-9_]+)\(", blob)))
        return {
            "childComponents": app_tags,
            "tableHeaders": th_classes,
            "i18nKeys": i18n_keys,
            "eventHandlers": handlers,
            "cssClasses": flat_classes[:40],
        }

    add_sig = extract_signals(added_blob)
    rem_sig = extract_signals(removed_blob)
    old_th = set(extract_th_semantic_keys(old_html)) if old_html else set()
    new_th = set(extract_th_semantic_keys(new_html)) if new_html else set()
    net_added_cols = sorted(new_th - old_th) if (old_html or new_html) else sorted(set(add_sig["tableHeaders"]) - set(rem_sig["tableHeaders"]))
    net_removed_cols = sorted(old_th - new_th) if (old_html or new_html) else sorted(set(rem_sig["tableHeaders"]) - set(add_sig["tableHeaders"]))
    return {
        "addedLineCount": len(added_lines),
        "removedLineCount": len(removed_lines),
        "added": add_sig,
        "removed": rem_sig,
        "netAddedChildComponents": sorted(set(add_sig["childComponents"]) - set(rem_sig["childComponents"])),
        "netRemovedChildComponents": sorted(set(rem_sig["childComponents"]) - set(add_sig["childComponents"])),
        "netAddedTableHeaders": net_added_cols,
        "netRemovedTableHeaders": net_removed_cols,
        "netAddedI18nKeys": sorted(set(add_sig["i18nKeys"]) - set(rem_sig["i18nKeys"])),
        "netRemovedI18nKeys": sorted(set(rem_sig["i18nKeys"]) - set(add_sig["i18nKeys"])),
        "netAddedHandlers": sorted(set(add_sig["eventHandlers"]) - set(rem_sig["eventHandlers"])),
    }


def extract_service_api_deltas(
    repo: Path,
    merge_base: str,
    rel_path: str,
    status: str,
    target: str = "HEAD",
) -> list[dict[str, Any]]:
    """Parse added/modified HTTP API methods in an Angular *.service.ts file vs merge_base (incl. working tree when target == HEAD)."""
    diff_spec = [merge_base] if target == "HEAD" else [f"{merge_base}..{target}"]
    diff_text = run_git(repo, ["diff", "-U8", *diff_spec, "--", rel_path], allow_fail=True)
    if status == "A" and (repo / rel_path).is_file():
        full_src = (repo / rel_path).read_text(encoding="utf-8", errors="ignore")
        added_lines = full_src.splitlines()
        diff_lines = ["+" + l for l in added_lines]
    else:
        diff_lines = diff_text.splitlines()

    apis: list[dict[str, Any]] = []
    seen: set[tuple[str, str]] = set()
    method_re = re.compile(r"^\+?\s*(?:public\s+|private\s+|protected\s+)?(?:async\s+)?([a-zA-Z_][a-zA-Z0-9_]*)\s*\(")
    http_re = re.compile(
        r"this\.(?:api|apiService|http)\.(get|post|put|patch|delete)\s*(?:<[^>]+>)?\s*\(\s*`?([^`,\n)]+)`?",
        re.IGNORECASE,
    )

    cur_method = ""
    cur_comment = ""
    pending_comment = ""
    for line in diff_lines:
        if line.startswith("@@"):
            pending_comment = ""
            continue
        raw = line[1:] if line[:1] in ("+", "-", " ") else line
        stripped = raw.strip()
        if stripped.startswith("//"):
            pending_comment = stripped.lstrip("/").strip()
            continue
        m_fn = method_re.match(line)
        if m_fn and not stripped.startswith(("if", "for", "while", "switch", "return", "catch", "const", "let")):
            cur_method = m_fn.group(1)
            cur_comment = pending_comment
            pending_comment = ""
        if line.startswith("+") and not line.startswith("+++"):
            m_http = http_re.search(raw)
            if m_http:
                verb = m_http.group(1).upper()
                url_expr = m_http.group(2).strip().strip("'\"")
                url_clean = url_expr.replace("${this.baseUrl}", "/api/v1").replace("${environment.api.oaGateway}", "/api/v1")
                key = (verb, url_clean)
                if key not in seen:
                    seen.add(key)
                    apis.append(
                        {
                            "serviceFile": rel_path,
                            "methodName": cur_method,
                            "httpMethod": verb,
                            "url": url_clean,
                            "comment": cur_comment,
                            "changeType": "added" if status == "A" else "added_or_modified",
                        }
                    )
                    cur_comment = ""
    return apis


def extract_imported_service_paths(repo: Path, ts_files: list[str]) -> set[str]:
    """Find shared *.service.ts files imported by changed components in scope."""
    imports: set[str] = set()
    imp_re = re.compile(r"""from\s+['"]([^'"]*service[^'"]*)['"]""")
    for rel in ts_files:
        p = repo / rel
        if not p.is_file():
            continue
        src = p.read_text(encoding="utf-8", errors="ignore")
        for m in imp_re.finditer(src):
            spec = m.group(1)
            if spec.startswith("@/"):
                cand = "src/" + spec[2:] + ".ts"
            elif spec.startswith("."):
                cand = str((p.parent / (spec + ".ts")).resolve().relative_to(repo.resolve()))
            else:
                continue
            cand = cand.replace("\\", "/")
            if (repo / cand).is_file():
                imports.add(cand)
    return imports


def _read_target_text(repo: Path, target: str, rel: str) -> str:
    if target == "HEAD":
        p = repo / rel
        return p.read_text(encoding="utf-8", errors="ignore") if p.is_file() else ""
    return run_git(repo, ["show", f"{target}:{rel}"], allow_fail=True)


def analyze_git_delta(
    repo: Path,
    base: str = "master",
    target: str = "HEAD",
    scope: str = "",
) -> dict[str, Any]:
    repo = repo.resolve()
    base_ref = resolve_base_ref(repo, base)
    current_branch = run_git(repo, ["branch", "--show-current"], allow_fail=True).strip() or "HEAD"
    raw_target = (target or "HEAD").strip() or "HEAD"
    effective_target = "HEAD" if raw_target in ("HEAD", current_branch) else raw_target
    display_target = current_branch if effective_target == "HEAD" else effective_target
    merge_base = run_git(repo, ["merge-base", base_ref, effective_target]).strip()

    # Collect committed + staged + working-tree diff vs merge_base when target == HEAD
    diff_range_arg = [merge_base] if effective_target == "HEAD" else [f"{merge_base}..{effective_target}"]
    name_status_raw = run_git(repo, ["-c", "core.quotepath=false", "diff", "--name-status", *diff_range_arg])
    file_status: dict[str, str] = {}
    for line in name_status_raw.splitlines():
        if not line.strip():
            continue
        parts = line.split("\t")
        st = parts[0][0]  # A / M / D / R
        rel = parts[-1].strip()
        file_status[rel] = st

    # Also fold in untracked new files when comparing against working tree (effective_target == HEAD)
    if effective_target == "HEAD":
        untracked_raw = run_git(
            repo,
            ["-c", "core.quotepath=false", "ls-files", "--others", "--exclude-standard"],
            allow_fail=True,
        )
        for line in untracked_raw.splitlines():
            rel = line.strip()
            if rel:
                file_status.setdefault(rel, "A")

    scope_norms = [
        s.strip().replace("\\", "/").strip("/")
        for s in re.split(r"[,\n;]+", scope or "")
        if s.strip().replace("\\", "/").strip("/")
    ]
    scoped_files = {
        rel: st
        for rel, st in file_status.items()
        if (
            not scope_norms
            or any(rel.startswith(sn + "/") or rel == sn for sn in scope_norms)
        )
    }

    # Discover Angular component directories inside scope
    comp_dirs_changed: dict[str, dict[str, str]] = {}
    for rel, st in scoped_files.items():
        if is_spec_file(rel):
            continue
        if rel.endswith((".html", ".ts", ".scss")):
            parent = str(Path(rel).parent).replace("\\", "/")
            # Ignore pure util/model/constant folders when classifying UI components
            if Path(parent).name in ("utils", "models", "constants", "enums", "pipes", "services"):
                continue
            comp_dirs_changed.setdefault(parent, {})[rel] = st

    # Detect ALL existing component directories under scope(s) on disk to report unchanged siblings
    unchanged_components: list[str] = []
    seen_unchanged: set[str] = set()
    for sn in scope_norms:
        if (repo / sn).is_dir():
            for hf in sorted((repo / sn).rglob("*.html")):
                d = str(hf.parent.relative_to(repo)).replace("\\", "/")
                if d not in comp_dirs_changed and d not in seen_unchanged:
                    seen_unchanged.add(d)
                    unchanged_components.append(d)

    new_components: list[dict[str, Any]] = []
    modified_components: list[dict[str, Any]] = []
    deleted_components: list[dict[str, Any]] = []
    referenced_i18n_keys: set[str] = set()
    changed_ts_files: list[str] = []

    for comp_dir, fdict in sorted(comp_dirs_changed.items()):
        statuses = set(fdict.values())
        html_files = [f for f in fdict if f.endswith(".html")]
        ts_files = [f for f in fdict if f.endswith(".ts")]
        changed_ts_files.extend(ts_files)

        # Check whether this component directory existed on merge_base
        existed_on_base = bool(
            run_git(repo, ["ls-tree", "--name-only", merge_base, "--", comp_dir], allow_fail=True).strip()
        )
        if not existed_on_base and statuses == {"A"}:
            # Extract all i18n keys from new component templates
            comp_i18n: list[str] = []
            for hf in html_files:
                src = _read_target_text(repo, effective_target, hf)
                comp_i18n.extend(I18N_KEY_RE.findall(src))
            referenced_i18n_keys.update(comp_i18n)
            new_components.append(
                {
                    "dir": comp_dir,
                    "name": Path(comp_dir).name,
                    "changeType": "new",
                    "files": sorted(fdict.keys()),
                    "i18nKeys": sorted(set(comp_i18n)),
                }
            )
        elif statuses == {"D"}:
            deleted_components.append({"dir": comp_dir, "name": Path(comp_dir).name, "files": sorted(fdict.keys())})
        else:
            html_deltas: dict[str, Any] = {}
            for hf in html_files:
                hdiff = run_git(repo, ["diff", "-w", "-U0", *diff_range_arg, "--", hf], allow_fail=True)
                old_html = run_git(repo, ["show", f"{merge_base}:{hf}"], allow_fail=True)
                new_html = _read_target_text(repo, effective_target, hf)
                hd = extract_html_delta(hdiff, old_html=old_html, new_html=new_html)
                html_deltas[hf] = hd
                referenced_i18n_keys.update(hd["added"]["i18nKeys"])
            modified_components.append(
                {
                    "dir": comp_dir,
                    "name": Path(comp_dir).name,
                    "changeType": "modified",
                    "files": {k: v for k, v in sorted(fdict.items())},
                    "htmlDeltas": html_deltas,
                }
            )

    # Extract added/modified API endpoints from services in scope OR imported by changed components
    candidate_services = {
        rel for rel in scoped_files if rel.endswith(".service.ts") and not is_spec_file(rel)
    }
    imported_services = extract_imported_service_paths(repo, changed_ts_files)
    for imp in imported_services:
        if imp in file_status:
            candidate_services.add(imp)

    api_deltas: list[dict[str, Any]] = []
    for svc in sorted(candidate_services):
        api_deltas.extend(
            extract_service_api_deltas(repo, merge_base, svc, file_status.get(svc, "M"), target=effective_target)
        )

    # Extract added/modified Vietnamese i18n strings from vi.json
    i18n_path = "src/assets/i18n/vi.json"
    i18n_added: dict[str, str] = {}
    i18n_modified: dict[str, dict[str, str]] = {}
    if i18n_path in file_status:
        old_raw = run_git(repo, ["show", f"{merge_base}:{i18n_path}"], allow_fail=True)
        new_raw = _read_target_text(repo, effective_target, i18n_path)
        try:
            old_map = flatten_json(json.loads(old_raw)) if old_raw.strip() else {}
            new_map = flatten_json(json.loads(new_raw)) if new_raw.strip() else {}
            # Filter to prefixes referenced by scope components if scope is provided
            prefixes = {k.split(".", 1)[0] + "." for k in referenced_i18n_keys if "." in k}
            for k, new_val in new_map.items():
                if scope_norms and prefixes and not any(k.startswith(pf) for pf in prefixes):
                    continue
                if k not in old_map:
                    i18n_added[k] = new_val
                elif old_map[k] != new_val:
                    i18n_modified[k] = {"before": old_map[k], "after": new_val}
        except Exception:
            pass

    report = {
        "ok": True,
        "repo": str(repo),
        "currentBranch": display_target,
        "targetBranch": display_target,
        "baseRef": base_ref,
        "mergeBase": merge_base[:10],
        "scope": ", ".join(scope_norms) or "(entire repo)",
        "summary": {
            "newComponentsCount": len(new_components),
            "modifiedComponentsCount": len(modified_components),
            "unchangedComponentsCount": len(unchanged_components),
            "deletedComponentsCount": len(deleted_components),
            "apiChangesCount": len(api_deltas),
            "i18nAddedCount": len(i18n_added),
            "i18nModifiedCount": len(i18n_modified),
        },
        "newComponents": new_components,
        "modifiedComponents": modified_components,
        "unchangedComponents": unchanged_components,
        "deletedComponents": deleted_components,
        "apiDeltas": api_deltas,
        "i18nAdded": i18n_added,
        "i18nModified": i18n_modified,
    }
    report["summaryMarkdown"] = render_delta_markdown(report)
    return report


def render_delta_markdown(report: dict[str, Any]) -> str:
    s = report["summary"]
    lines = [
        f"# Báo cáo Delta Nâng cấp TLGP (`{report['currentBranch']}` vs `{report['baseRef']}` @ `{report['mergeBase']}`)",
        "",
        f"- **Phạm vi:** `{report['scope']}`",
        f"- **Component mới (bóc tách 100%):** {s['newComponentsCount']}",
        f"- **Component chỉnh sửa (chỉ bóc tách phần thêm/sửa):** {s['modifiedComponentsCount']}",
        f"- **Component giữ nguyên (loại bỏ khỏi TLGP nâng cấp):** {s['unchangedComponentsCount']}",
        f"- **API thêm/sửa:** {s['apiChangesCount']} | **i18n mới/sửa:** {s['i18nAddedCount']}/{s['i18nModifiedCount']}",
        "",
    ]
    if report["newComponents"]:
        lines.append("## 1. Component thêm mới (đánh số toàn bộ ≤ 20 đơn vị)")
        for c in report["newComponents"]:
            lines.append(f"- **`{c['name']}`** (`{c['dir']}`) — {len(c['files'])} file mới")
        lines.append("")
    if report["modifiedComponents"]:
        lines.append("## 2. Component / Màn hình chỉnh sửa (chỉ đánh số phần thay đổi)")
        for c in report["modifiedComponents"]:
            lines.append(f"- **`{c['name']}`** (`{c['dir']}`)")
            for hf, hd in c["htmlDeltas"].items():
                lines.append(
                    f"  - `{Path(hf).name}`: +{hd['addedLineCount']}/-{hd['removedLineCount']} dòng"
                    + (f" | Child mới: `{', '.join(hd['netAddedChildComponents'])}`" if hd["netAddedChildComponents"] else "")
                    + (f" | Cột bảng mới: `{', '.join(hd.get('netAddedTableHeaders') or [])}`" if hd.get("netAddedTableHeaders") else "")
                    + (f" | Handler mới: `{', '.join(hd['netAddedHandlers'][:8])}`" if hd["netAddedHandlers"] else "")
                )
        lines.append("")
    if report["unchangedComponents"]:
        lines.append("## 3. Component không đổi (BỎ QUA trong TLGP nâng cấp)")
        for u in report["unchangedComponents"]:
            lines.append(f"- `{u}`")
        lines.append("")
    if report["apiDeltas"]:
        lines.append("## 4. API thêm mới / thay đổi")
        lines.append("| Method | URL | Hàm Service | Ghi chú |")
        lines.append("|---|---|---|---|")
        for a in report["apiDeltas"]:
            lines.append(f"| `{a['httpMethod']}` | `{a['url']}` | `{a['methodName']}` | {a['comment']} |")
        lines.append("")
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(description="Analyze git diff vs master for TLGP Upgrade/Delta mode")
    parser.add_argument("--repo", required=True, help="Git repository root path")
    parser.add_argument("--base", default="master", help="Base branch or commit (default: master)")
    parser.add_argument("--target", default="HEAD", help="Target branch or commit (default: HEAD)")
    parser.add_argument("--scope", default="", help="Optional relative path filter (e.g. src/app/features/...)")
    parser.add_argument("--out", default="", help="Optional output JSON path")
    parser.add_argument("--summary-md", default="", help="Optional output Markdown summary path")
    args = parser.parse_args()

    rep = analyze_git_delta(Path(args.repo), base=args.base, target=args.target, scope=args.scope)
    if args.out:
        out_p = Path(args.out).resolve()
        out_p.parent.mkdir(parents=True, exist_ok=True)
        out_p.write_text(json.dumps(rep, ensure_ascii=False, indent=2), encoding="utf-8")
    if args.summary_md:
        md_p = Path(args.summary_md).resolve()
        md_p.parent.mkdir(parents=True, exist_ok=True)
        md_p.write_text(render_delta_markdown(rep), encoding="utf-8")
    print(json.dumps(rep, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
