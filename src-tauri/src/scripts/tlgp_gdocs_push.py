#!/usr/bin/env python3
"""Deterministic TLGP -> Google Docs publisher using the `gdocs` CLI.

Implements TLGP 2 formatting + skill_tlgp/SKILL.md Section 3.2 (Zero Index Drift):
  1. Inspects doc / tab via `gdocs readonly dump-body` and locates the Mục (e.g. 1.4) zone.
  2. Step A (`gdocs mutate batch`): deletes stale section body (when replacing), inserts text
     wrapped in temporary START/END markers, clears inherited bullets, applies HEADING_2..5,
     explicitly resets `indentStart: 0 PT, indentFirstLine: 0 PT` AFTER headings, styles bold
     prefixes & placeholders, and inserts empty tables in reverse UTF-16 offset order.
  3. Step B (`gdocs readonly dump-body` -> `gdocs mutate batch`): locates the newly inserted
     tables strictly between START/END markers, styles headers (#F2F2F2, bold, centered) and
     borders (#7F7F7F, 0.75pt), fills all table cells in descending UTF-16 startIndex order,
     and deletes the temporary START/END marker lines.
  4. Step C: uploads & inserts annotated red-box PNG images via `gdocs mutate insert-image-from-file`
     under unique image slot markers (then deletes markers), runs
     `gdocs mutate auto-fit-tables --target-width 450`, and returns verified TOC + share URL.
"""

from __future__ import annotations

import argparse
import getpass
import hashlib
import json
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import time
import unicodedata
import uuid
from dataclasses import dataclass, field
from datetime import datetime
from pathlib import Path
from typing import Any

FONT_FAMILY = "Times New Roman"
BODY_FONT_PT = 12.0
TABLE_FONT_PT = 11.0
PLACEHOLDER_FONT_PT = 11.0
HEADING_FONT_PT: dict[int, float] = {
    1: 17.0,
    2: 16.0,
    3: 15.0,
    4: 14.0,
    5: 13.0,
}

UI_HEADERS = [
    "STT",
    "Tên",
    "Loại Control",
    "Bắt buộc",
    "Độ dài tối đa",
    "Chỉnh sửa",
    "Mô tả",
]
INTERACTION_HEADERS = ["Hành động của tác nhân", "Phản ứng của hệ thống"]

BLACK = {"red": 0.0, "green": 0.0, "blue": 0.0}
MUTED_GRAY = {"red": 0.4, "green": 0.4, "blue": 0.4}
HEADER_BG = {"red": 242 / 255.0, "green": 242 / 255.0, "blue": 242 / 255.0}
BORDER_GRAY = {"red": 127 / 255.0, "green": 127 / 255.0, "blue": 127 / 255.0}


def u16len(text: str) -> int:
    """Return Google Docs API character length (UTF-16 code units)."""
    return len(text.encode("utf-16-le")) // 2


def tab_loc(index: int, tab_id: str) -> dict[str, Any]:
    """Build a Docs API Location object."""
    loc: dict[str, Any] = {"index": int(index)}
    if tab_id:
        loc["tabId"] = tab_id
    return loc


def tab_range(start: int, end: int, tab_id: str) -> dict[str, Any]:
    """Build a Docs API Range object."""
    rng: dict[str, Any] = {"startIndex": int(start), "endIndex": int(end)}
    if tab_id:
        rng["tabId"] = tab_id
    return rng


def rgb_color(rgb: dict[str, float]) -> dict[str, Any]:
    """Build a Docs API OptionalColor wrapper."""
    return {"color": {"rgbColor": rgb}}


def resolve_gdocs_bin(explicit: str = "") -> str:
    """Find the `gdocs` CLI binary, preferring `PATH` so Antigravity plugin OAuth shims work first."""
    home = Path.home()
    candidates: list[str] = []
    if explicit:
        candidates.append(explicit)
    env_bin = os.environ.get("GDOCS_BIN", "").strip()
    if env_bin:
        candidates.append(env_bin)
    # Prefer bare `gdocs` on PATH so Antigravity-managed OAuth wrapper (`agy-plugin-cli`) is picked first.
    which_hit = shutil.which("gdocs")
    if which_hit:
        candidates.append(which_hit)
    candidates.append(str(home / ".gemini" / "antigravity" / "bin" / "gdocs"))
    candidates.append(
        str(
            home
            / ".gemini"
            / "config"
            / "plugins"
            / "gdocs"
            / "skills"
            / "gdocs"
            / "scripts"
            / "gdocs"
        )
    )

    for c in candidates:
        p = Path(c)
        if p.exists() and os.access(p, os.X_OK):
            return str(p)
    raise RuntimeError(
        "Không tìm thấy lệnh `gdocs` CLI (~/.gemini/antigravity/bin/gdocs). "
        "Hãy kiểm tra plugin Google Docs (`gdocs`) đã được cài đặt chưa."
    )


def translate_gdocs_error(raw: str) -> str:
    """Translate raw gdocs CLI errors into actionable Vietnamese hints."""
    low = raw.lower()
    if "must not be an office file" in low or "office file" in low:
        return (
            "File đích trên Google Drive đang ở định dạng Word (.docx / Office), "
            "Google Docs API không cho ghi trực tiếp. Hãy mở file trên Drive -> "
            "Tệp (File) -> Lưu dưới dạng Google Tài liệu (Save as Google Docs) "
            "rồi dán link tài liệu mới."
        )
    if (
        "no credentials found" in low
        or "needs authentication" in low
        or "unauthenticated" in low
        or "invalid_grant" in low
        or "http 401" in low
        or "auth login" in low
    ):
        return (
            "Chưa đăng nhập Google Docs (`gdocs`). Hãy bấm nút 'Đăng nhập Google Docs' "
            "ngay trong giao diện (hoặc kết nối plugin `gdocs` trong Antigravity Plugins Manager) "
            "rồi thử lại."
        )
    if (
        "rate_limit_exceeded" in low
        or "ratelimitexceeded" in low
        or "quota exceeded" in low
        or "http 429" in low
        or "too many requests" in low
    ):
        return (
            "Google Drive/Docs API đang tạm giới hạn tần suất (RATE_LIMIT_EXCEEDED). "
            "Hãy đợi vài giây rồi thử lại."
        )
    if (
        "permission_denied" in low
        or "http 403" in low
        or "does not have permission" in low
        or "forbidden" in low
    ):
        return (
            "Tài khoản Google Docs hiện tại không có quyền Chỉnh sửa (Editor) trên tài liệu đích. "
            "Hãy cấp quyền Editor hoặc đăng nhập lại đúng tài khoản."
        )
    if (
        "http 404" in low
        or "requested entity was not found" in low
        or "file not found" in low
        or "document not found" in low
    ):
        return "Không tìm thấy tài liệu Google Docs đích (sai DOC_ID hoặc chưa được chia sẻ)."
    return raw.strip()


def _is_transient_rate_limit(msg: str) -> bool:
    low = msg.lower()
    return any(
        k in low
        for k in (
            "rate_limit_exceeded",
            "ratelimitexceeded",
            "quota exceeded",
            "http 429",
            "error 429",
            "too many requests",
            "http 503",
            "error 503",
            "backenderror",
        )
    )


def run_gdocs(
    gdocs_bin: str,
    args: list[str],
    expect_json: bool = False,
    allow_fail: bool = False,
) -> Any:
    """Invoke `gdocs` CLI with jittered exponential backoff on transient Drive/Docs rate limits."""
    cmd = [gdocs_bin, *args]
    # Total retry window > 80s (with jitter) to cross Google Drive's 60s rolling quota window
    # even when 3+ colleagues push back-to-back.
    backoffs = (5.0, 12.0, 25.0, 35.0)
    attempt = 0
    while True:
        proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
        stdout = (proc.stdout or "").strip()
        stderr = (proc.stderr or "").strip()
        if proc.returncode == 0:
            break
        combined = f"{stderr}\n{stdout}".strip()
        if attempt < len(backoffs) and _is_transient_rate_limit(combined):
            time.sleep(backoffs[attempt] + random.uniform(0.5, 2.5))
            attempt += 1
            continue
        if allow_fail:
            return None
        raise RuntimeError(translate_gdocs_error(combined or f"gdocs exit code {proc.returncode}"))
    if expect_json:
        if not stdout:
            return {}
        try:
            return json.loads(stdout)
        except json.JSONDecodeError:
            # Handle warning lines prefixed with `[gdocs]` before JSON payload.
            for idx, line in enumerate(stdout.splitlines()):
                s = line.lstrip()
                if s.startswith("{") or s.startswith("["):
                    return json.loads("\n".join(stdout.splitlines()[idx:]))
            raise RuntimeError(f"gdocs trả về JSON không hợp lệ: {stdout[:300]}")
    return stdout


def extract_body_elements(raw_dump: Any) -> list[dict[str, Any]]:
    """Normalize `gdocs readonly dump-body` output across possible JSON shapes."""
    if isinstance(raw_dump, list):
        return [el for el in raw_dump if isinstance(el, dict)]
    if isinstance(raw_dump, dict):
        if isinstance(raw_dump.get("content"), list):
            return [el for el in raw_dump["content"] if isinstance(el, dict)]
        body = raw_dump.get("body")
        if isinstance(body, dict) and isinstance(body.get("content"), list):
            return [el for el in body["content"] if isinstance(el, dict)]
    return []


def paragraph_text(el: dict[str, Any]) -> str:
    """Extract concatenated text from a paragraph StructuralElement."""
    para = el.get("paragraph")
    if not isinstance(para, dict):
        return ""
    parts: list[str] = []
    for pe in para.get("elements", []) or []:
        tr = pe.get("textRun")
        if isinstance(tr, dict):
            c = tr.get("content")
            if isinstance(c, str):
                parts.append(c)
    return "".join(parts)


def heading_level_of(el: dict[str, Any]) -> int | None:
    """Return heading level (1..6) for a paragraph StructuralElement or None."""
    para = el.get("paragraph")
    if not isinstance(para, dict):
        return None
    ps = para.get("paragraphStyle") or {}
    nst = str(ps.get("namedStyleType") or "")
    m = re.match(r"^HEADING_([1-6])$", nst)
    return int(m.group(1)) if m else None


DEFAULT_STOP_HEADINGS: tuple[str, ...] = (
    "chi tiết các nghiệp vụ ảnh hưởng",
    "các nghiệp vụ ảnh hưởng",
    "nghiệp vụ ảnh hưởng",
)


def normalize_heading_compare(text: str) -> str:
    """Normalize heading label for comparison (NFC, lowercase, collapsed whitespace, no trailing :)."""
    clean = unicodedata.normalize("NFC", str(text or ""))
    clean = re.sub(r"^\s*\d+(?:\.\d+)*\.?\s+", "", clean.strip())
    clean = clean.rstrip(":").strip().lower()
    return re.sub(r"\s+", " ", clean)


def normalize_module_key(text: str) -> str:
    """Normalize a module/subsystem title for matching ('Quản lý' == 'Phân hệ Quản lý')."""
    norm = normalize_heading_compare(text)
    norm = re.sub(r"^(?:phân hệ|module|chức năng)\s+", "", norm).strip()
    return norm


def is_stop_heading(heading_text: str, explicit_stop: str = "") -> bool:
    """Return True when `heading_text` marks the post-feature boundary inside Mục 1.4
    (e.g. `Chi tiết các nghiệp vụ ảnh hưởng`) that TLGP insertion MUST stop before."""
    norm = normalize_heading_compare(heading_text)
    if not norm:
        return False
    if explicit_stop.strip():
        target = normalize_heading_compare(explicit_stop)
        return bool(target) and (norm == target or target in norm)
    for pat in DEFAULT_STOP_HEADINGS:
        if norm == pat or norm.startswith(pat + " ") or norm.startswith(pat + ":"):
            return True
    return False


def strip_leading_numbering(text: str) -> str:
    """Strip leading numeric section prefixes like '1.4 ' or '1.4.1. '."""
    return re.sub(r"^\s*\d+(?:\.\d+)*\.?\s+", "", unicodedata.normalize("NFC", str(text or "")).strip())


def format_prefixed_title(label: str, prefix: str) -> str:
    """Prepend 'Component ' or 'Màn hình ' without duplicating existing prefixes/numbers."""
    clean = strip_leading_numbering(label)
    if clean.lower().startswith(f"{prefix.lower()} "):
        return clean
    return f"{prefix} {clean}" if clean else prefix


def _paragraph_nonempty_at(content: list[dict[str, Any]], index: int) -> bool:
    """Return True if the paragraph containing `index` already contains non-newline text."""
    for el in content:
        start = int(el.get("startIndex", 0) or 0)
        end = int(el.get("endIndex", 0) or 0)
        if start <= index <= end and "paragraph" in el:
            txt = paragraph_text(el).rstrip("\n")
            return len(txt) > 0
    return False


@dataclass
class InsertionPlan:
    insert_at: int
    delete_end: int
    prepend_newline: bool
    emit_top_h2: bool
    next_module_index: int
    anchor_heading_text: str = ""
    next_heading_text: str = ""
    stop_heading_text: str = ""
    matched_module_text: str = ""
    resolved_module_title: str = ""
    anchor_has_numbered_bullet: bool = False
    anchor_list_id: str = ""
    skip_start_tag_bullet: bool = False
    bullet_base_nest: int = 0
    action_taken: str = ""


def _bullet_list_id(el: dict[str, Any] | None) -> str:
    if not isinstance(el, dict):
        return ""
    para = el.get("paragraph")
    if not isinstance(para, dict):
        return ""
    bullet = para.get("bullet")
    if isinstance(bullet, dict) and bullet.get("listId"):
        return str(bullet["listId"])
    return ""


def _bullet_nesting_level(el: dict[str, Any] | None) -> int:
    if not isinstance(el, dict):
        return 0
    para = el.get("paragraph")
    if not isinstance(para, dict):
        return 0
    bullet = para.get("bullet")
    if isinstance(bullet, dict) and bullet.get("listId"):
        return int(bullet.get("nestingLevel", 0) or 0)
    return 0


def _has_numbered_bullet(el: dict[str, Any] | None) -> bool:
    return bool(_bullet_list_id(el))


def _element_ending_at(content: list[dict[str, Any]], index: int) -> dict[str, Any] | None:
    for el in content:
        if int(el.get("endIndex", -1) or -1) == index:
            return el
    return None


def _element_starting_at(content: list[dict[str, Any]], index: int) -> dict[str, Any] | None:
    for el in content:
        if int(el.get("startIndex", -1) or -1) == index:
            return el
    return None


def _resolve_module_heading_title(
    module_title: str,
    sibling_modules: list[tuple[int, int, str, dict[str, Any], str]],
    matched_module: tuple[int, int, str, dict[str, Any], str] | None,
) -> str:
    """Align `module_title` with sibling H3 naming convention (e.g. 'Phân hệ Gói cước' -> 'Phân hệ Quản lý')."""
    clean_mod = strip_leading_numbering(module_title)
    if not clean_mod:
        return ""
    if matched_module is not None:
        existing_clean = strip_leading_numbering(matched_module[2])
        if existing_clean.lower().startswith("phân hệ ") and not clean_mod.lower().startswith(
            ("phân hệ ", "module ")
        ):
            return f"Phân hệ {clean_mod}"
    siblings_use_phan_he = any(
        strip_leading_numbering(sib[2]).lower().startswith("phân hệ ")
        for sib in sibling_modules
    )
    if siblings_use_phan_he and not clean_mod.lower().startswith(("phân hệ ", "module ")):
        return f"Phân hệ {clean_mod}"
    return clean_mod


def plan_insertion_zone(
    content: list[dict[str, Any]],
    mode: str,
    section_prefix: str,
    section_title: str,
    module_title: str = "",
    stop_heading: str = "",
) -> InsertionPlan:
    """Locate the exact UTF-16 insertion/replacement range inside the Google Doc body.

    Boundary-aware rules for Viettel TLGP templates:
    - Inside `1.4 Chi tiết các chức năng yêu cầu`, automatically stops BEFORE the child
      boundary heading `Chi tiết các nghiệp vụ ảnh hưởng` (or explicit `stop_heading`) so
      that section is NEVER deleted or skipped past.
    - In `upsert_module` mode (recommended default):
      * Preserves existing sibling H3 modules (e.g. `1.4.1 Phân hệ Gói cước`).
      * If an H3 matching `module_title` already exists inside `1.4`, replaces ONLY that
        module's H3 range (idempotent re-push).
      * Otherwise inserts cleanly right BEFORE `Chi tiết các nghiệp vụ ảnh hưởng`.
    - In `append_section` mode: inserts right BEFORE `Chi tiết các nghiệp vụ ảnh hưởng`.
    - In `replace_section` mode: replaces the functional body under `1.4` up to (but NEVER
      deleting) `Chi tiết các nghiệp vụ ảnh hưởng`.
    """
    # Ignore trailing `[[TLGP_LOCK:...]]` mutex lines when locating the end of real document content.
    max_end = 2
    first_lock_start: int | None = None
    for el in content:
        txt = paragraph_text(el)
        if "[[TLGP_LOCK:" in txt:
            ls = int(el.get("startIndex", 0) or 0)
            if ls > 0 and (first_lock_start is None or ls < first_lock_start):
                first_lock_start = ls
            continue
        max_end = max(max_end, int(el.get("endIndex", 2) or 2))
    safe_doc_end = max(1, (first_lock_start if first_lock_start is not None else max_end - 1))

    headings: list[tuple[int, int, str, dict[str, Any], str]] = []
    # Track simulated multilevel numbering counters per listId so auto-numbered headings
    # (whose textRun.content lacks literal "1.4") still match `--section-prefix 1.4`!
    list_counters: dict[str, list[int]] = {}
    for idx, el in enumerate(content):
        lvl = heading_level_of(el)
        if lvl is not None:
            txt = paragraph_text(el).strip()
            if txt:
                sim_num = ""
                para = el.get("paragraph") or {}
                bullet = para.get("bullet")
                if isinstance(bullet, dict) and bullet.get("listId"):
                    lid = str(bullet["listId"])
                    nest = int(bullet.get("nestingLevel", 0) or 0)
                    cnt = list_counters.setdefault(lid, [0] * 9)
                    if 0 <= nest < len(cnt):
                        cnt[nest] += 1
                        for k in range(nest + 1, len(cnt)):
                            cnt[k] = 0
                        sim_num = ".".join(str(max(1, cnt[k])) for k in range(nest + 1))
                headings.append((idx, lvl, txt, el, sim_num))

    anchor: tuple[int, int, str, dict[str, Any], str] | None = None
    norm_title = normalize_heading_compare(section_title) if section_title else ""
    prefix_re = (
        re.compile(rf"^\s*{re.escape(section_prefix)}(?:\.|\s|:|$)")
        if section_prefix
        else None
    )

    for item in headings:
        _, _, txt, _, sim_num = item
        if prefix_re and (prefix_re.match(txt) or (sim_num and sim_num == section_prefix)):
            anchor = item
            break
    if anchor is None and norm_title:
        for item in headings:
            if normalize_heading_compare(item[2]) == norm_title:
                anchor = item
                break
    # Fallback for Viettel TLGP docs whose 1.4 heading has a different/missing list prefix.
    if anchor is None and section_prefix.strip() == "1.4":
        for item in headings:
            if normalize_heading_compare(item[2]) == "chi tiết các chức năng yêu cầu":
                anchor = item
                break

    any_heading_bullet = any(_has_numbered_bullet(h[3]) for h in headings)
    clean_module_fallback = strip_leading_numbering(module_title)

    if mode not in ("upsert_module", "replace_section", "append_section") or anchor is None:
        return InsertionPlan(
            insert_at=safe_doc_end,
            delete_end=safe_doc_end,
            prepend_newline=_paragraph_nonempty_at(content, safe_doc_end),
            emit_top_h2=bool(section_prefix or section_title),
            next_module_index=1,
            resolved_module_title=clean_module_fallback,
            anchor_has_numbered_bullet=any_heading_bullet,
            action_taken="append_doc_end",
        )

    anchor_idx, anchor_lvl, anchor_txt, anchor_el, _ = anchor
    anchor_list_id = _bullet_list_id(anchor_el)
    anchor_numbered = bool(anchor_list_id) or any_heading_bullet

    next_outer_h: tuple[int, int, str, dict[str, Any], str] | None = None
    for item in headings:
        if item[0] > anchor_idx and item[1] <= anchor_lvl:
            next_outer_h = item
            break

    outer_upper_idx = next_outer_h[0] if next_outer_h else len(content)

    # Detect internal boundary heading (e.g., H3 `Chi tiết các nghiệp vụ ảnh hưởng`) inside anchor.
    stop_h: tuple[int, int, str, dict[str, Any], str] | None = None
    for item in headings:
        if anchor_idx < item[0] < outer_upper_idx and is_stop_heading(item[2], stop_heading):
            stop_h = item
            break

    zone_end_h = stop_h if stop_h is not None else next_outer_h
    zone_end_idx = zone_end_h[0] if zone_end_h else len(content)
    zone_end_offset = (
        min(int(zone_end_h[3].get("startIndex", safe_doc_end) or safe_doc_end), safe_doc_end)
        if zone_end_h is not None
        else safe_doc_end
    )

    # Direct module headings (H3 under H2 `1.4`) strictly before `zone_end_h`.
    sibling_modules = [
        item
        for item in headings
        if anchor_idx < item[0] < zone_end_idx and item[1] == anchor_lvl + 1
    ]

    # Detect matching existing module heading (so upsert_module updates it in-place cleanly).
    target_mod_key = normalize_module_key(module_title) if module_title.strip() else ""
    matched_pos: int | None = None
    matched_module: tuple[int, int, str, dict[str, Any], str] | None = None
    if target_mod_key:
        for pos, sib in enumerate(sibling_modules):
            if normalize_module_key(sib[2]) == target_mod_key:
                matched_pos = pos
                matched_module = sib
                break

    resolved_mod_title = _resolve_module_heading_title(
        module_title, sibling_modules, matched_module
    )

    # Detect highest existing `1.4.<N>` child number BEFORE `zone_end_h` (excluding stop heading!).
    max_sub = len(sibling_modules)
    if section_prefix:
        sub_re = re.compile(rf"^\s*{re.escape(section_prefix)}\.(\d+)(?:\s|\.|:|$)")
        for item in headings:
            if anchor_idx < item[0] < zone_end_idx:
                m = sub_re.match(item[2]) or (sub_re.match(item[4]) if item[4] else None)
                if m:
                    max_sub = max(max_sub, int(m.group(1)))

    def _compute_bullet_bridge(ins_at: int, del_end: int) -> tuple[bool, int]:
        """Return `(skip_start_tag_bullet, bullet_base_nest)` for `createParagraphBullets`.

        Google Docs API joins `createParagraphBullets` into the list of the paragraph
        immediately preceding the range and adds THAT preceding paragraph's `nestingLevel`
        to each leading `\\t` count.
        - If `prev_el` has NO bullet while `after_el` (split by `insertText`) belongs to the
          heading list (e.g. `Chi tiết các nghiệp vụ ảnh hưởng` in `kix.list.3`, nest=2),
          skip line 0 (`[[TLGP_START_...]]\\n`) in `createParagraphBullets` so line 0 acts as
          the live `kix.list.3` bridge with `base_nest = after_el.nestingLevel`.
        - If `prev_el` already belongs to the heading list (e.g. `1.4` H2, nest=1), start at
          line 0 with `base_nest = prev_el.nestingLevel`.
        """
        if not anchor_numbered:
            return False, 0
        prev_el = _element_ending_at(content, ins_at)
        after_el = _element_starting_at(content, del_end)
        prev_lid = _bullet_list_id(prev_el)
        after_lid = _bullet_list_id(after_el)
        if not prev_lid and after_lid:
            if not anchor_list_id or after_lid == anchor_list_id:
                return True, _bullet_nesting_level(after_el)
        if prev_lid and (not anchor_list_id or prev_lid == anchor_list_id):
            return False, _bullet_nesting_level(prev_el)
        return False, 0

    anchor_end = int(anchor_el.get("endIndex", 1) or 1)

    if mode == "upsert_module":
        if matched_module is not None and matched_pos is not None:
            mod_start = int(matched_module[3].get("startIndex", anchor_end) or anchor_end)
            next_after_mod = (
                sibling_modules[matched_pos + 1]
                if matched_pos + 1 < len(sibling_modules)
                else zone_end_h
            )
            mod_end = (
                min(int(next_after_mod[3].get("startIndex", safe_doc_end) or safe_doc_end), safe_doc_end)
                if next_after_mod is not None
                else safe_doc_end
            )
            if mod_end < mod_start:
                mod_end = mod_start
            skip_start, base_nest = _compute_bullet_bridge(mod_start, mod_end)
            return InsertionPlan(
                insert_at=mod_start,
                delete_end=mod_end,
                prepend_newline=False,
                emit_top_h2=False,
                next_module_index=matched_pos + 1,
                anchor_heading_text=anchor_txt,
                next_heading_text=next_after_mod[2] if next_after_mod else "",
                stop_heading_text=stop_h[2] if stop_h else "",
                matched_module_text=matched_module[2],
                resolved_module_title=resolved_mod_title,
                anchor_has_numbered_bullet=anchor_numbered,
                anchor_list_id=anchor_list_id,
                skip_start_tag_bullet=skip_start,
                bullet_base_nest=base_nest,
                action_taken="replace_module",
            )
        # No existing module with same name -> insert right BEFORE `zone_end_h` (e.g. `Chi tiết các nghiệp vụ ảnh hưởng`)!
        prepend_nl = (zone_end_h is None) and _paragraph_nonempty_at(content, zone_end_offset)
        skip_start, base_nest = _compute_bullet_bridge(zone_end_offset, zone_end_offset)
        return InsertionPlan(
            insert_at=zone_end_offset,
            delete_end=zone_end_offset,
            prepend_newline=prepend_nl,
            emit_top_h2=False,
            next_module_index=max_sub + 1,
            anchor_heading_text=anchor_txt,
            next_heading_text=zone_end_h[2] if zone_end_h else "",
            stop_heading_text=stop_h[2] if stop_h else "",
            resolved_module_title=resolved_mod_title,
            anchor_has_numbered_bullet=anchor_numbered,
            anchor_list_id=anchor_list_id,
            skip_start_tag_bullet=skip_start,
            bullet_base_nest=base_nest,
            action_taken="insert_before_stop" if stop_h is not None else "append_section",
        )

    if mode == "append_section":
        prepend_nl = (zone_end_h is None) and _paragraph_nonempty_at(content, zone_end_offset)
        skip_start, base_nest = _compute_bullet_bridge(zone_end_offset, zone_end_offset)
        return InsertionPlan(
            insert_at=zone_end_offset,
            delete_end=zone_end_offset,
            prepend_newline=prepend_nl,
            emit_top_h2=False,
            next_module_index=max_sub + 1,
            anchor_heading_text=anchor_txt,
            next_heading_text=zone_end_h[2] if zone_end_h else "",
            stop_heading_text=stop_h[2] if stop_h else "",
            resolved_module_title=resolved_mod_title,
            anchor_has_numbered_bullet=anchor_numbered,
            anchor_list_id=anchor_list_id,
            skip_start_tag_bullet=skip_start,
            bullet_base_nest=base_nest,
            action_taken="insert_before_stop" if stop_h is not None else "append_section",
        )

    # mode == "replace_section" (still protects `stop_h` e.g. `Chi tiết các nghiệp vụ ảnh hưởng`!)
    if anchor_end > safe_doc_end:
        # The anchor heading sits on the final line before segment end; close it with `\n`.
        return InsertionPlan(
            insert_at=safe_doc_end,
            delete_end=safe_doc_end,
            prepend_newline=True,
            emit_top_h2=False,
            next_module_index=1,
            anchor_heading_text=anchor_txt,
            next_heading_text=zone_end_h[2] if zone_end_h else "",
            stop_heading_text=stop_h[2] if stop_h else "",
            resolved_module_title=resolved_mod_title,
            anchor_has_numbered_bullet=anchor_numbered,
            anchor_list_id=anchor_list_id,
            action_taken="replace_section",
        )

    del_end = zone_end_offset
    if del_end < anchor_end:
        del_end = anchor_end
    skip_start, base_nest = _compute_bullet_bridge(anchor_end, del_end)
    return InsertionPlan(
        insert_at=anchor_end,
        delete_end=del_end,
        prepend_newline=False,
        emit_top_h2=False,
        next_module_index=1,
        anchor_heading_text=anchor_txt,
        next_heading_text=zone_end_h[2] if zone_end_h else "",
        stop_heading_text=stop_h[2] if stop_h else "",
        resolved_module_title=resolved_mod_title,
        anchor_has_numbered_bullet=anchor_numbered,
        anchor_list_id=anchor_list_id,
        skip_start_tag_bullet=skip_start,
        bullet_base_nest=base_nest,
        action_taken="replace_section_before_stop" if stop_h is not None else "replace_section",
    )


@dataclass
class TableSpec:
    """A pending table anchor and its styled row matrix."""

    offset: int
    rows: list[list[str]]
    font_size_pt: float = TABLE_FONT_PT
    center_col0: bool = False


@dataclass
class ImageSlotSpec:
    """An image slot marker and resolved local PNG file paths."""

    marker: str
    image_paths: list[str]


@dataclass
class DocBlockBuilder:
    """Accumulates plain UTF-16 text plus formatting spans, tables, and image anchors."""

    tab_id: str
    start_tag: str
    end_tag: str
    parts: list[str] = field(default_factory=list)
    cursor: int = 0
    heading_spans: list[tuple[int, int, int]] = field(default_factory=list)
    bold_spans: list[tuple[int, int]] = field(default_factory=list)
    italic_muted_spans: list[tuple[int, int]] = field(default_factory=list)
    tables: list[TableSpec] = field(default_factory=list)
    image_slots: list[ImageSlotSpec] = field(default_factory=list)

    def _emit(self, text: str) -> tuple[int, int]:
        # Normalize CRLF / CR -> LF so Google Docs API UTF-16 offsets never drift.
        clean = str(text).replace("\r\n", "\n").replace("\r", "\n")
        s = self.cursor
        self.parts.append(clean)
        self.cursor += u16len(clean)
        return s, self.cursor

    def add_line(self, text: str) -> tuple[int, int]:
        return self._emit(f"{text}\n")

    def add_heading(self, level: int, text: str) -> None:
        s, e = self.add_line(text)
        self.heading_spans.append((s, e, level))

    def add_labeled_line(self, label: str, value: str) -> None:
        prefix = f"{label}: "
        ls, _ = self._emit(prefix)
        self.bold_spans.append((ls, ls + u16len(label) + 1))
        self._emit(f"{value}\n")

    def add_bold_line(self, text: str) -> None:
        s, e = self.add_line(text)
        self.bold_spans.append((s, e - 1))

    def add_placeholder(self, text: str) -> None:
        s, e = self.add_line(text)
        self.italic_muted_spans.append((s, e - 1))

    def add_table(
        self,
        rows: list[list[str]],
        font_size_pt: float = TABLE_FONT_PT,
        center_col0: bool = False,
    ) -> None:
        s, _ = self.add_line("")
        self.tables.append(
            TableSpec(offset=s, rows=rows, font_size_pt=font_size_pt, center_col0=center_col0)
        )

    def add_image_slot(self, marker: str, image_paths: list[str]) -> None:
        self.add_line(marker)
        self.image_slots.append(ImageSlotSpec(marker=marker, image_paths=image_paths))

    def full_text(self) -> str:
        return "".join(self.parts)


def collect_dfs_components(spec: dict[str, Any]) -> tuple[list[dict[str, Any]], dict[str, Any] | None, dict[str, dict[str, Any]]]:
    """Traverse `spec.json` nodes in exact `doc_builder.py` post-order DFS."""
    nodes = spec.get("nodes") or []
    nodes_map: dict[str, dict[str, Any]] = {
        str(n["id"]): n for n in nodes if isinstance(n, dict) and n.get("id") is not None
    }
    root_id = str(spec.get("rootId") or "root")
    dfs_order: list[str] = []
    visited: set[str] = set()

    def dfs(node_id: str) -> None:
        if node_id in visited:
            return
        visited.add(node_id)
        node = nodes_map.get(node_id)
        if not node:
            return
        for cid in node.get("childrenIds") or []:
            child_id = str(cid)
            child = nodes_map.get(child_id)
            if child and len(child.get("childrenIds") or []) > 0:
                dfs(child_id)
        if node_id != root_id:
            dfs_order.append(node_id)

    dfs(root_id)
    # Also include any standalone modal/drawer component sections defined in `spec.nodes`
    # that are triggered dynamically (not static children of root) in their declared Bottom-Up order.
    for n in nodes:
        if not isinstance(n, dict) or n.get("id") is None:
            continue
        nid = str(n["id"])
        if nid != root_id and nid not in visited and len(n.get("childrenIds") or []) > 0:
            dfs(nid)
    sub_components = [nodes_map[cid] for cid in dfs_order if cid in nodes_map]
    screen_node = nodes_map.get(root_id)
    return sub_components, screen_node, nodes_map


def resolve_node_location(node: dict[str, Any], spec: dict[str, Any]) -> str:
    """Resolve `Vị trí màn hình` with exact parity to `doc_builder.py`."""
    loc = str(node.get("screenLocation") or "").strip()
    if loc:
        return loc
    top_loc = str(spec.get("screenLocation") or "").strip()
    if top_loc:
        return top_loc
    screen_id = str(spec.get("rootId") or "root")
    nodes = {str(n.get("id")): n for n in spec.get("nodes") or [] if isinstance(n, dict)}
    lbl = strip_leading_numbering(str((nodes.get(screen_id) or {}).get("label") or ""))
    return format_prefixed_title(lbl, "Màn hình")


def resolve_images(node: dict[str, Any], spec_dir: Path) -> list[str]:
    """Resolve existing annotated PNG paths for a component or screen node."""
    resolved: list[str] = []
    for rel in node.get("annotatedImages") or []:
        rel_s = str(rel or "").strip()
        if not rel_s:
            continue
        cand = Path(rel_s) if os.path.isabs(rel_s) else (spec_dir / rel_s)
        if cand.is_file():
            resolved.append(str(cand.resolve()))
    return resolved


def parse_bool(v: Any) -> bool:
    if isinstance(v, bool):
        return v
    if isinstance(v, (int, float)):
        return v != 0
    if isinstance(v, str):
        return v.strip().lower() in ("true", "1", "yes", "có", "co", "y")
    return False


def fmt_opt_bool(v: Any) -> str:
    if v is None:
        return "Không"
    return "Có" if parse_bool(v) else "Không"


def build_ui_rows(children_ids: list[Any], nodes_map: dict[str, dict[str, Any]]) -> list[list[str]]:
    rows: list[list[str]] = [UI_HEADERS]
    for idx, cid in enumerate(children_ids):
        child = nodes_map.get(str(cid))
        if not child:
            rows.append([str(idx + 1), f"Node {cid}", "", "", "", "", ""])
            continue
        control_type = (
            "Component"
            if len(child.get("childrenIds") or []) > 0
            else str(child.get("controlType") or "")
        )
        max_len = child.get("maxLength")
        rows.append(
            [
                str(idx + 1),
                str(child.get("label") or ""),
                control_type,
                fmt_opt_bool(child.get("required")),
                "" if max_len is None else str(max_len),
                fmt_opt_bool(child.get("editable")),
                str(child.get("description") or ""),
            ]
        )
    return rows


def populate_builder_from_specs(
    builder: DocBlockBuilder,
    spec_paths: list[Path],
    plan: InsertionPlan,
    section_prefix: str,
    section_title: str,
    module_title: str,
    number_headings: bool,
) -> int:
    """Populate Headings, Descriptions, Image Slots, and Tables across 1 or more specs."""
    builder.add_line(builder.start_tag)

    clean_section = strip_leading_numbering(section_title)
    clean_module = plan.resolved_module_title or strip_leading_numbering(module_title)
    prefix = section_prefix.strip() or "1.4"

    if plan.emit_top_h2:
        h2_text = f"{prefix} {clean_section}".strip() if number_headings else (clean_section or prefix)
        builder.add_heading(2, h2_text)

    if clean_module:
        comp_base = f"{prefix}.{plan.next_module_index}"
        h3_text = f"{comp_base} {clean_module}" if number_headings else clean_module
        builder.add_heading(3, h3_text)
    else:
        comp_base = prefix

    section_counter = 0
    img_slot_counter = 0

    for sp in spec_paths:
        spec_raw = json.loads(sp.read_text(encoding="utf-8"))
        spec_dir = sp.parent
        sub_components, screen_node, nodes_map = collect_dfs_components(spec_raw)

        ordered_sections: list[tuple[dict[str, Any], str]] = [
            (comp, format_prefixed_title(str(comp.get("label") or ""), "Component"))
            for comp in sub_components
        ]
        if screen_node is not None:
            ordered_sections.append(
                (screen_node, format_prefixed_title(str(screen_node.get("label") or ""), "Màn hình"))
            )

        for node, base_title in ordered_sections:
            section_counter += 1
            num = f"{comp_base}.{section_counter}"
            h4_text = f"{num} {base_title}" if number_headings else base_title
            builder.add_heading(4, h4_text)

            # Part 1: Thông tin chung về chức năng
            h5_1 = f"{num}.1 Thông tin chung về chức năng:" if number_headings else "Thông tin chung về chức năng"
            builder.add_heading(5, h5_1)
            builder.add_labeled_line("Vai trò nghiệp vụ", str(node.get("description") or "").strip())
            change_summary = str(node.get("changeSummary") or "").strip()
            if change_summary:
                builder.add_labeled_line("Phạm vi nâng cấp", change_summary)
            explicit_loc = str(node.get("screenLocation") or spec_raw.get("screenLocation") or "").strip()
            if explicit_loc:
                builder.add_labeled_line("Vị trí màn hình", explicit_loc)

            # Part 2: Mô tả các thành phần trên màn hình
            h5_2 = (
                f"{num}.2 Mô tả các thành phần trên màn hình:"
                if number_headings
                else "Mô tả các thành phần trên màn hình"
            )
            builder.add_heading(5, h5_2)

            img_paths = resolve_images(node, spec_dir)
            if img_paths:
                img_slot_counter += 1
                tag_token = re.sub(r"[^A-Za-z0-9]", "", builder.start_tag)[-8:]
                marker = f"[[TLGP_IMG_{tag_token}_{img_slot_counter}]]"
                builder.add_image_slot(marker, img_paths)
            else:
                builder.add_placeholder("[Placeholder: Input ảnh minh họa màn hình tại đây]")

            children_ids = node.get("childrenIds") or []
            if children_ids:
                builder.add_table(build_ui_rows(children_ids, nodes_map), center_col0=True)

            # Part 3: Xử lý luồng sự kiện tương tác
            h5_3 = (
                f"{num}.3 Xử lý luồng sự kiện tương tác:"
                if number_headings
                else "Xử lý luồng sự kiện tương tác"
            )
            builder.add_heading(5, h5_3)

            raw_interactions = node.get("interactions") or []
            interactions = [
                it
                for it in raw_interactions
                if isinstance(it, dict)
                and (str(it.get("action") or "").strip() or str(it.get("reaction") or "").strip())
            ]
            if interactions:
                inter_rows = [INTERACTION_HEADERS]
                for it in interactions:
                    inter_rows.append(
                        [str(it.get("action") or ""), str(it.get("reaction") or "")]
                    )
                builder.add_table(inter_rows)
            else:
                builder.add_placeholder("(Không có luồng sự kiện tương tác)")

    builder.add_line(builder.end_tag)
    return section_counter


def _non_heading_spans(builder: DocBlockBuilder) -> list[tuple[int, int]]:
    """Return sorted relative (start, end) ranges for all non-heading body text inside `builder`."""
    heading_ranges = sorted((hs, he) for hs, he, _ in builder.heading_spans)
    spans: list[tuple[int, int]] = []
    cur_pos = 0
    for hs, he in heading_ranges:
        if hs > cur_pos:
            spans.append((cur_pos, hs))
        cur_pos = max(cur_pos, he)
    if cur_pos < builder.cursor:
        spans.append((cur_pos, builder.cursor))
    return spans


def _build_tabbed_heading_text(builder: DocBlockBuilder, base_nest: int = 0) -> str:
    """Insert `max(0, (lvl - 1) - base_nest)` leading `\\t` characters before each heading line
    so Google Docs `createParagraphBullets(NUMBERED_DECIMAL_NESTED)` assigns exact
    `nestingLevel = lvl - 1` (accounting for the preceding list bridge paragraph's `base_nest`)
    and consumes those leading tabs back to the exact original UTF-16 offsets.
    Strips accidental leading tabs from non-heading body lines so Docs won't consume them and shift offsets."""
    raw = builder.full_text()
    heading_by_start = {hs: lvl for hs, _, lvl in builder.heading_spans}
    out: list[str] = []
    pos = 0
    for line in raw.splitlines(keepends=True):
        lvl = heading_by_start.get(pos)
        if lvl is not None and lvl > 1:
            tab_count = max(0, (lvl - 1) - max(0, base_nest))
            if tab_count > 0:
                out.append("\t" * tab_count)
            out.append(line)
        elif lvl is None and line.startswith("\t"):
            # Replace leading tabs on body lines with spaces of same UTF-16 length (1 tab -> 1 space)
            # so createParagraphBullets will NOT eat them and shift subsequent offsets!
            lead_tabs = len(line) - len(line.lstrip("\t"))
            out.append((" " * lead_tabs) + line[lead_tabs:])
        else:
            out.append(line)
        pos += u16len(line)
    return "".join(out)


def build_step_a_requests(
    builder: DocBlockBuilder,
    plan: InsertionPlan,
    auto_number_bullets: bool = False,
) -> list[dict[str, Any]]:
    """Build Step A raw Google Docs API requests wrapped for `gdocs mutate batch`.

    When `auto_number_bullets` is True (target Google Doc uses Google Docs multilevel
    numbered headings and `number_headings == False`), Step A inserts headings with leading
    tabs, applies `NUMBERED_DECIMAL_NESTED` across the inserted block (merging with the
    preceding anchor heading's `listId` when replacing under it), and strips bullets ONLY
    from non-heading body ranges so every Heading 2..5 auto-numbers natively (`1.4.1`,
    `1.4.1.1`, `1.4.1.1.1`)."""
    tab_id = builder.tab_id
    reqs: list[dict[str, Any]] = []

    if plan.delete_end > plan.insert_at:
        reqs.append(
            {
                "deleteContentRange": {
                    "range": tab_range(plan.insert_at, plan.delete_end, tab_id)
                }
            }
        )

    raw_text = (
        _build_tabbed_heading_text(builder, base_nest=plan.bullet_base_nest)
        if auto_number_bullets
        else builder.full_text()
    )
    if plan.prepend_newline:
        raw_text = "\n" + raw_text
        base = plan.insert_at + 1
    else:
        base = plan.insert_at

    reqs.append(
        {
            "insertText": {
                "location": tab_loc(plan.insert_at, tab_id),
                "text": raw_text,
            }
        }
    )

    body_spans = _non_heading_spans(builder)
    if auto_number_bullets:
        # Apply multilevel decimal numbering across the inserted block (Google Docs consumes
        # every leading `\t` we inserted, restoring exact UTF-16 offsets of `builder.full_text()`).
        # When inserting right before an existing numbered heading (e.g. `Chi tiết các nghiệp vụ ảnh hưởng`)
        # whose preceding paragraph has NO bullet, `[[TLGP_START_...]]\n` already inherited the target
        # listId (e.g. `kix.list.3`). Starting `createParagraphBullets` immediately AFTER the start tag
        # lets Google Docs see that inherited listId on line 0 and continue the EXACT same list!
        inserted_len = u16len(raw_text) - (1 if plan.prepend_newline else 0)
        start_tag_len = u16len(builder.start_tag + "\n") if plan.skip_start_tag_bullet else 0
        bullets_start = base + start_tag_len
        if bullets_start < base + inserted_len:
            # CRITICAL: Strip any inherited bullets from `[bullets_start, base + inserted_len)` FIRST!
            # Google Docs API only parses and consumes leading `\t` nesting tabs on UNBULLETED
            # paragraphs. If `insertText` split an existing bulleted heading (e.g. `Chi tiết các
            # nghiệp vụ ảnh hưởng`), leaving those inherited bullets prevents tab consumption and
            # shifts every downstream table/style offset. Leaving `[[TLGP_START_...]]\n` (before
            # `bullets_start`) untouched preserves its `kix.list.*` bridge for seamless continuation.
            reqs.append(
                {
                    "deleteParagraphBullets": {
                        "range": tab_range(bullets_start, base + inserted_len, tab_id)
                    }
                }
            )
            reqs.append(
                {
                    "updateParagraphStyle": {
                        "range": tab_range(bullets_start, base + inserted_len, tab_id),
                        "paragraphStyle": {
                            "indentStart": {"magnitude": 0, "unit": "PT"},
                            "indentFirstLine": {"magnitude": 0, "unit": "PT"},
                        },
                        "fields": "indentStart,indentFirstLine",
                    }
                }
            )
            reqs.append(
                {
                    "createParagraphBullets": {
                        "range": tab_range(bullets_start, base + inserted_len, tab_id),
                        "bulletPreset": "NUMBERED_DECIMAL_NESTED",
                    }
                }
            )

    content_start = base
    content_end = base + builder.cursor
    full_rng = tab_range(content_start, content_end, tab_id)

    if auto_number_bullets:
        # Remove list bullets ONLY from non-heading body ranges; keep auto-numbering on Headings.
        for ns, ne in body_spans:
            reqs.append(
                {
                    "deleteParagraphBullets": {
                        "range": tab_range(base + ns, base + ne, tab_id)
                    }
                }
            )
    else:
        # Clear inherited paragraph bullets before styling headings or body text.
        reqs.append({"deleteParagraphBullets": {"range": full_rng}})

    # Reset base paragraph & text style across the inserted block.
    reqs.append(
        {
            "updateParagraphStyle": {
                "range": full_rng,
                "paragraphStyle": {
                    "namedStyleType": "NORMAL_TEXT",
                    "spaceAbove": {"magnitude": 2, "unit": "PT"},
                    "spaceBelow": {"magnitude": 3, "unit": "PT"},
                },
                "fields": "namedStyleType,spaceAbove,spaceBelow",
            }
        }
    )
    reqs.append(
        {
            "updateTextStyle": {
                "range": full_rng,
                "textStyle": {
                    "fontSize": {"magnitude": BODY_FONT_PT, "unit": "PT"},
                    "weightedFontFamily": {"fontFamily": FONT_FAMILY, "weight": 400},
                    "bold": False,
                    "italic": False,
                    "foregroundColor": rgb_color(BLACK),
                },
                "fields": "fontSize,weightedFontFamily,bold,italic,foregroundColor",
            }
        }
    )

    # Apply HEADING_2..5 styles with explicit clean indents so auto-numbered headings
    # (`1.4.2.`, `1.4.2.3.`, `1.4.2.3.1.`) sit flush with the left margin and a uniform
    # 4pt gap before the title (never inheriting Word/Docs 70.87pt gaps or margin overflow).
    for hs, he, lvl in builder.heading_spans:
        abs_s = base + hs
        abs_e = base + he
        space_above, space_below = {
            2: (14, 6),
            3: (12, 6),
            4: (12, 4),
            5: (8, 4),
        }.get(lvl, (8, 4))
        if auto_number_bullets:
            first_pt, start_pt = {
                2: (24.0, 28.0),
                3: (36.0, 40.0),
                4: (48.0, 52.0),
                5: (54.0, 58.0),
            }.get(lvl, (48.0, 52.0))
        else:
            first_pt, start_pt = (0.0, 0.0)
        reqs.append(
            {
                "updateParagraphStyle": {
                    "range": tab_range(abs_s, abs_e, tab_id),
                    "paragraphStyle": {
                        "namedStyleType": f"HEADING_{lvl}",
                        "spaceAbove": {"magnitude": space_above, "unit": "PT"},
                        "spaceBelow": {"magnitude": space_below, "unit": "PT"},
                        "indentFirstLine": {"magnitude": first_pt, "unit": "PT"},
                        "indentStart": {"magnitude": start_pt, "unit": "PT"},
                        "keepWithNext": True,
                    },
                    "fields": "namedStyleType,spaceAbove,spaceBelow,indentFirstLine,indentStart,keepWithNext",
                }
            }
        )
        reqs.append(
            {
                "updateTextStyle": {
                    "range": tab_range(abs_s, abs_e - 1, tab_id),
                    "textStyle": {
                        "fontSize": {"magnitude": HEADING_FONT_PT.get(lvl, 13.0), "unit": "PT"},
                        "weightedFontFamily": {"fontFamily": FONT_FAMILY, "weight": 700},
                        "bold": True,
                        "italic": False,
                        "foregroundColor": rgb_color(BLACK),
                    },
                    "fields": "fontSize,weightedFontFamily,bold,italic,foregroundColor",
                }
            }
        )

    # Force zero indent ONLY on non-heading body ranges AFTER applying HEADING_* styles
    # so tables/body never inherit negative hanging indent, while preserving native
    # auto-numbered Heading indents of the target Google Doc.
    for ns, ne in body_spans:
        reqs.append(
            {
                "updateParagraphStyle": {
                    "range": tab_range(base + ns, base + ne, tab_id),
                    "paragraphStyle": {
                        "indentStart": {"magnitude": 0, "unit": "PT"},
                        "indentFirstLine": {"magnitude": 0, "unit": "PT"},
                    },
                    "fields": "indentStart,indentFirstLine",
                }
            }
        )

    for bs, be in builder.bold_spans:
        if be > bs:
            reqs.append(
                {
                    "updateTextStyle": {
                        "range": tab_range(base + bs, base + be, tab_id),
                        "textStyle": {"bold": True},
                        "fields": "bold",
                    }
                }
            )

    for ps, pe in builder.italic_muted_spans:
        if pe > ps:
            reqs.append(
                {
                    "updateTextStyle": {
                        "range": tab_range(base + ps, base + pe, tab_id),
                        "textStyle": {
                            "italic": True,
                            "fontSize": {"magnitude": PLACEHOLDER_FONT_PT, "unit": "PT"},
                            "foregroundColor": rgb_color(MUTED_GRAY),
                        },
                        "fields": "italic,fontSize,foregroundColor",
                    }
                }
            )

    # Insert empty tables in REVERSE offset order so earlier positions never shift.
    for ts in sorted(builder.tables, key=lambda t: t.offset, reverse=True):
        rows = len(ts.rows)
        cols = len(ts.rows[0]) if rows else 0
        if rows > 0 and cols > 0:
            reqs.append(
                {
                    "insertTable": {
                        "rows": rows,
                        "columns": cols,
                        "location": tab_loc(base + ts.offset, tab_id),
                    }
                }
            )

    return [{"op": "raw", "raw_request": r} for r in reqs]


def build_step_b_requests(
    content: list[dict[str, Any]],
    builder: DocBlockBuilder,
) -> list[dict[str, Any]]:
    """Locate newly inserted tables between START/END markers and fill cells in reverse index order."""
    tab_id = builder.tab_id
    start_el: dict[str, Any] | None = None
    end_el: dict[str, Any] | None = None
    found_tables: list[dict[str, Any]] = []

    in_zone = False
    for el in content:
        txt = paragraph_text(el)
        if builder.start_tag in txt:
            start_el = el
            in_zone = True
            continue
        if in_zone and builder.end_tag in txt:
            end_el = el
            break
        if in_zone and "table" in el:
            found_tables.append(el)

    if start_el is None or end_el is None:
        raise RuntimeError(
            "Không tìm thấy vùng marker START/END sau Step A khi đồng bộ bảng trên Google Docs."
        )
    if len(found_tables) != len(builder.tables):
        raise RuntimeError(
            f"Số bảng tìm thấy ({len(found_tables)}) không khớp số bảng cần điền ({len(builder.tables)})."
        )

    cell_writes: list[tuple[int, str, bool, float, bool]] = []
    table_style_reqs: list[dict[str, Any]] = []

    border_spec = {
        "color": rgb_color(BORDER_GRAY),
        "width": {"magnitude": 0.75, "unit": "PT"},
        "dashStyle": "SOLID",
    }

    for tbl_el, spec in zip(found_tables, builder.tables):
        tbl_start = int(tbl_el.get("startIndex", 0) or 0)
        tbl = tbl_el["table"]
        t_rows = tbl.get("tableRows") or []
        row_count = len(spec.rows)
        col_count = len(spec.rows[0]) if row_count else 0

        # Apply borders & cell padding across whole table, and #F2F2F2 shading to header row 0.
        table_style_reqs.append(
            {
                "updateTableCellStyle": {
                    "tableRange": {
                        "tableCellLocation": {
                            "tableStartLocation": tab_loc(tbl_start, tab_id),
                            "rowIndex": 0,
                            "columnIndex": 0,
                        },
                        "rowSpan": row_count,
                        "columnSpan": col_count,
                    },
                    "tableCellStyle": {
                        "borderTop": border_spec,
                        "borderBottom": border_spec,
                        "borderLeft": border_spec,
                        "borderRight": border_spec,
                        "paddingTop": {"magnitude": 4.5, "unit": "PT"},
                        "paddingBottom": {"magnitude": 4.5, "unit": "PT"},
                        "paddingLeft": {"magnitude": 5.5, "unit": "PT"},
                        "paddingRight": {"magnitude": 5.5, "unit": "PT"},
                    },
                    "fields": (
                        "borderTop,borderBottom,borderLeft,borderRight,"
                        "paddingTop,paddingBottom,paddingLeft,paddingRight"
                    ),
                }
            }
        )
        if row_count > 0:
            table_style_reqs.append(
                {
                    "updateTableCellStyle": {
                        "tableRange": {
                            "tableCellLocation": {
                                "tableStartLocation": tab_loc(tbl_start, tab_id),
                                "rowIndex": 0,
                                "columnIndex": 0,
                            },
                            "rowSpan": 1,
                            "columnSpan": col_count,
                        },
                        "tableCellStyle": {"backgroundColor": rgb_color(HEADER_BG)},
                        "fields": "backgroundColor",
                    }
                }
            )

        for r_idx, row_vals in enumerate(spec.rows):
            if r_idx >= len(t_rows):
                continue
            t_cells = t_rows[r_idx].get("tableCells") or []
            for c_idx, val in enumerate(row_vals):
                if c_idx >= len(t_cells):
                    continue
                cell = t_cells[c_idx]
                c_content = cell.get("content") or []
                if not c_content:
                    continue
                c_start = int(c_content[0].get("startIndex", 0) or 0)
                is_hdr = r_idx == 0
                is_center = is_hdr or (spec.center_col0 and c_idx == 0)
                cell_writes.append((c_start, val, is_hdr, spec.font_size_pt, is_center))

    reqs: list[dict[str, Any]] = []
    # 1. Delete END tag first (highest index above all tables); guard against deleting doc's final newline.
    max_body_end = max((int(el.get("endIndex", 2) or 2) for el in content), default=2)
    end_del_stop = min(int(end_el["endIndex"]), max(1, max_body_end - 1))
    if end_del_stop > int(end_el["startIndex"]):
        reqs.append(
            {
                "deleteContentRange": {
                    "range": tab_range(int(end_el["startIndex"]), end_del_stop, tab_id)
                }
            }
        )
    # 2. Apply table cell styles BEFORE deleting START tag so tableStartLocation never shifts.
    reqs.extend(table_style_reqs)

    # 3. Populate & style every cell strictly in descending UTF-16 startIndex order.
    cell_writes.sort(key=lambda item: item[0], reverse=True)
    for c_start, raw_val, is_hdr, font_pt, is_center in cell_writes:
        val = str(raw_val or "").replace("\r\n", "\n").replace("\r", "\n")
        if val:
            reqs.append(
                {
                    "insertText": {
                        "location": tab_loc(c_start, tab_id),
                        "text": val,
                    }
                }
            )
            reqs.append(
                {
                    "updateTextStyle": {
                        "range": tab_range(c_start, c_start + u16len(val), tab_id),
                        "textStyle": {
                            "fontSize": {"magnitude": font_pt, "unit": "PT"},
                            "weightedFontFamily": {
                                "fontFamily": FONT_FAMILY,
                                "weight": 700 if is_hdr else 400,
                            },
                            "bold": is_hdr,
                            "italic": False,
                            "foregroundColor": rgb_color(BLACK),
                        },
                        "fields": "fontSize,weightedFontFamily,bold,italic,foregroundColor",
                    }
                }
            )
        if is_center:
            reqs.append(
                {
                    "updateParagraphStyle": {
                        "range": tab_range(c_start, c_start + u16len(val) + 1, tab_id),
                        "paragraphStyle": {
                            "alignment": "CENTER",
                            "spaceAbove": {"magnitude": 2, "unit": "PT"},
                            "spaceBelow": {"magnitude": 2, "unit": "PT"},
                        },
                        "fields": "alignment,spaceAbove,spaceBelow",
                    }
                }
            )
        else:
            reqs.append(
                {
                    "updateParagraphStyle": {
                        "range": tab_range(c_start, c_start + u16len(val) + 1, tab_id),
                        "paragraphStyle": {
                            "spaceAbove": {"magnitude": 2, "unit": "PT"},
                            "spaceBelow": {"magnitude": 2, "unit": "PT"},
                        },
                        "fields": "spaceAbove,spaceBelow",
                    }
                }
            )

    # 4. Delete START tag last (lowest index; shifting subsequent elements is now harmless).
    reqs.append(
        {
            "deleteContentRange": {
                "range": tab_range(
                    int(start_el["startIndex"]), int(start_el["endIndex"]), tab_id
                )
            }
        }
    )
    return [{"op": "raw", "raw_request": r} for r in reqs]


LOCK_RE = re.compile(r"\[\[TLGP_LOCK:([A-Z0-9]+):(\d+):([^\]]+)\]\]")
IN_FLIGHT_MARKER_RE = re.compile(r"\[\[TLGP_(?:START|END|IMG)_[A-Z0-9_]+\]\]")
LOCK_TTL_SECONDS = 240
LOCK_WAIT_TIMEOUT_SECONDS = 180.0


def parse_doc_locks(
    content: list[dict[str, Any]], now_ts: float | None = None
) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    """Return `(active_locks, expired_locks)` in document order (ascending startIndex)."""
    now = time.time() if now_ts is None else now_ts
    active: list[dict[str, Any]] = []
    expired: list[dict[str, Any]] = []
    for el in content:
        txt = paragraph_text(el)
        m = LOCK_RE.search(txt)
        if not m:
            continue
        info = {
            "lock_id": m.group(1),
            "expires": int(m.group(2)),
            "who": m.group(3),
            "raw": m.group(0),
            "startIndex": int(el.get("startIndex", 0) or 0),
            "endIndex": int(el.get("endIndex", 0) or 0),
        }
        if info["expires"] > now:
            active.append(info)
        else:
            expired.append(info)
    active.sort(key=lambda item: item["startIndex"])
    expired.sort(key=lambda item: item["startIndex"])
    return active, expired


def find_in_flight_markers(content: list[dict[str, Any]]) -> list[str]:
    """Find any in-flight `[[TLGP_START/END/IMG_...]]` markers present in the document."""
    found: list[str] = []
    for el in content:
        txt = paragraph_text(el)
        if "[[TLGP_" in txt:
            for m in IN_FLIGHT_MARKER_RE.finditer(txt):
                found.append(m.group(0))
    return found


def content_fingerprint_before_locks(content: list[dict[str, Any]]) -> str:
    """Hash all document text & table shapes before any `[[TLGP_LOCK:...]]` line.

    Used to detect live human edits (e.g. boss typing) without false-positives when
    a contending Kounter process briefly appends and deletes its own lock at doc end.
    """
    h = hashlib.sha256()
    for el in content:
        if "paragraph" in el:
            txt = paragraph_text(el)
            if "[[TLGP_LOCK:" in txt:
                break
            h.update(b"P:")
            h.update(txt.encode("utf-8", errors="replace"))
        elif "table" in el:
            rows = el["table"].get("tableRows") or []
            cols = len(rows[0].get("tableCells") or []) if rows else 0
            h.update(f"T:{len(rows)}x{cols}:".encode("ascii"))
    return h.hexdigest()


def extract_text_in_range(content: list[dict[str, Any]], start: int, end: int) -> str:
    """Collect plain text overlapping `[start, end)` to detect open review comments."""
    if end <= start:
        return ""
    chunks: list[str] = []
    for el in content:
        si = int(el.get("startIndex", 0) or 0)
        ei = int(el.get("endIndex", 0) or 0)
        if ei <= start or si >= end:
            continue
        if "paragraph" in el:
            chunks.append(paragraph_text(el))
        elif "table" in el:
            for row in el["table"].get("tableRows") or []:
                for cell in row.get("tableCells") or []:
                    for cel in cell.get("content") or []:
                        if "paragraph" in cel:
                            chunks.append(paragraph_text(cel))
    return " ".join("".join(chunks).split())


def find_overlapping_open_comments(
    comments_raw: Any, deleted_text: str
) -> list[dict[str, str]]:
    """Return open (unresolved) comments whose quoted anchor text sits inside `deleted_text`."""
    if not deleted_text.strip():
        return []
    items = (
        comments_raw
        if isinstance(comments_raw, list)
        else (comments_raw.get("comments") if isinstance(comments_raw, dict) else [])
    )
    if not isinstance(items, list):
        return []
    haystack = unicodedata.normalize("NFC", " ".join(deleted_text.split())).lower()
    hits: list[dict[str, str]] = []
    for cm in items:
        if not isinstance(cm, dict):
            continue
        if cm.get("resolved") is True or cm.get("deleted") is True:
            continue
        status = str(cm.get("status") or "").strip().lower()
        if status in ("resolved", "deleted"):
            continue
        q_raw = cm.get("quote")
        if not q_raw and isinstance(cm.get("quotedFileContent"), dict):
            q_raw = cm["quotedFileContent"].get("value")
        quote = unicodedata.normalize("NFC", " ".join(str(q_raw or "").split()))
        if not quote or len(quote) < 3:
            continue
        if quote.lower() in haystack:
            author_obj = cm.get("author")
            author = (
                str(author_obj.get("displayName") or author_obj.get("emailAddress") or "")
                if isinstance(author_obj, dict)
                else str(author_obj or "")
            )
            hits.append(
                {
                    "id": str(cm.get("id") or ""),
                    "author": author or "Người nhận xét",
                    "quote": quote[:120],
                    "content": str(cm.get("content") or cm.get("comment") or "")[:160],
                }
            )
    return hits


def find_inserted_table_numbers(
    content: list[dict[str, Any]],
    builder: DocBlockBuilder,
) -> list[int]:
    """Return 1-indexed global table numbers strictly between `builder.start_tag` and `builder.end_tag`.

    Ensures `auto-fit-tables --table N` resizes ONLY our newly inserted tables and NEVER alters
    the boss's cover tables, revision history tables, or colleagues' tables!
    """
    table_idx = 0
    in_zone = False
    inserted_nums: list[int] = []
    for el in content:
        if "paragraph" in el:
            txt = paragraph_text(el)
            if builder.start_tag in txt:
                in_zone = True
            elif in_zone and builder.end_tag in txt:
                break
        elif "table" in el:
            table_idx += 1
            if in_zone:
                inserted_nums.append(table_idx)
    return inserted_nums


def _prepare_image_for_upload(img_path: str, tmp_dir: Path, idx: int) -> str:
    """Downscale oversized PNGs (>1600px wide or >700KB) into `tmp_dir` to cut Drive upload load."""
    src = Path(img_path)
    try:
        size_bytes = src.stat().st_size
        from PIL import Image  # type: ignore[import-not-found]

        with Image.open(src) as im:
            w, h = im.size
            if w <= 1600 and size_bytes <= 700_000:
                return img_path
            out = tmp_dir / f"upload_{idx}_{src.stem}.png"
            if w > 1600:
                new_h = max(1, int(round(h * (1600.0 / w))))
                im = im.resize((1600, new_h), Image.Resampling.LANCZOS)
            im.save(out, format="PNG", optimize=True, compress_level=6)
            return str(out)
    except Exception:  # noqa: BLE001
        return img_path


def _delete_paragraphs_by_markers(
    gdocs_bin: str,
    doc_id: str,
    tab_flags: list[str],
    markers: list[str],
    tmp_dir: Path,
    file_name: str,
) -> None:
    if not markers:
        return
    ops = [{"op": "delete-paragraph-by-text", "find": m} for m in markers]
    f = tmp_dir / file_name
    f.write_text(json.dumps(ops, ensure_ascii=False), encoding="utf-8")
    run_gdocs(gdocs_bin, ["mutate", "batch", doc_id, *tab_flags, "-f", str(f)], allow_fail=True)


def acquire_doc_lock(
    gdocs_bin: str,
    doc_id: str,
    tab_id: str,
    tab_flags: list[str],
    tmp_dir: Path,
    wait_timeout: float = LOCK_WAIT_TIMEOUT_SECONDS,
    lock_ttl: int = LOCK_TTL_SECONDS,
) -> tuple[str, list[dict[str, Any]], int]:
    """Acquire an exclusive cooperative mutex at the very end of the Google Doc.

    Protocol (zero external server required, safe for 3+ simultaneous colleagues):
    1. Waits while any colleague holds a non-expired `[[TLGP_LOCK:...]]` or while active
       `[[TLGP_START/END/IMG_...]]` markers exist.
    2. Appends a unique `[[TLGP_LOCK:<ID>:<EXPIRES>:<USER>]]` at `safe_doc_end` (strictly AFTER
       section 1.4 so contending locks never shift any section 1.4 UTF-16 index).
    3. Sleeps 1.5s+jitter, re-reads `dump-body`, and checks deterministic document order:
       ONLY the first active lock (`active[0]`) wins; all losers immediately delete their own
       lock via unique UUID and retry with jitter until the winner finishes!
    4. Verifies document content stability before the lock (protects against live human edits).
    """
    lock_id = uuid.uuid4().hex[:10].upper()
    raw_who = re.sub(r"[^A-Za-z0-9._-]", "", getpass.getuser() or "kounter")[:24] or "kounter"
    deadline = time.monotonic() + max(15.0, wait_timeout)
    waited_cycles = 0
    in_flight_polls = 0

    while True:
        raw_body = run_gdocs(
            gdocs_bin,
            ["readonly", "dump-body", doc_id, *tab_flags, "--json"],
            expect_json=True,
        )
        content = extract_body_elements(raw_body)
        active_locks, expired_locks = parse_doc_locks(content)
        in_flight = find_in_flight_markers(content)

        if active_locks:
            holder = active_locks[0]["who"]
            if time.monotonic() >= deadline:
                raise RuntimeError(
                    f"Đồng nghiệp ({holder}) đang đẩy TLGP vào tài liệu này quá {int(wait_timeout)}s. "
                    "Đã dừng an toàn để không ghi đè lẫn nhau — vui lòng thử lại sau ít phút."
                )
            waited_cycles += 1
            time.sleep(random.uniform(3.5, 6.5))
            continue

        if in_flight:
            in_flight_polls += 1
            if in_flight_polls <= 3 and time.monotonic() < deadline:
                waited_cycles += 1
                time.sleep(random.uniform(4.0, 6.0))
                continue
            raise RuntimeError(
                "Phát hiện marker phiên ghi dang dở trong tài liệu ("
                + ", ".join(in_flight[:3])
                + "). Có thể một đồng nghiệp khác đang dùng phiên bản cũ hoặc bị ngắt giữa chừng — "
                "hãy kiểm tra tài liệu trước khi đẩy tiếp để bảo vệ dữ liệu gốc."
            )

        if expired_locks:
            _delete_paragraphs_by_markers(
                gdocs_bin,
                doc_id,
                tab_flags,
                [lk["raw"] for lk in expired_locks],
                tmp_dir,
                f"clean_expired_locks_{waited_cycles}.json",
            )
            continue

        max_end = max((int(el.get("endIndex", 2) or 2) for el in content), default=2)
        safe_end = max(1, max_end - 1)
        expires_at = int(time.time()) + lock_ttl
        lock_text = f"[[TLGP_LOCK:{lock_id}:{expires_at}:{raw_who}]]"
        insert_payload = (
            f"\n{lock_text}\n"
            if _paragraph_nonempty_at(content, safe_end)
            else f"{lock_text}\n"
        )
        claim_ops = [
            {
                "op": "raw",
                "raw_request": {
                    "insertText": {
                        "location": tab_loc(safe_end, tab_id),
                        "text": insert_payload,
                    }
                },
            }
        ]
        claim_file = tmp_dir / f"lock_claim_{waited_cycles}.json"
        claim_file.write_text(json.dumps(claim_ops, ensure_ascii=False), encoding="utf-8")
        run_gdocs(gdocs_bin, ["mutate", "batch", doc_id, *tab_flags, "-f", str(claim_file)])

        # Wait past Google Docs batch propagation so simultaneous contenders appear in dump-body.
        time.sleep(1.5 + random.uniform(0.0, 0.5))

        check_body = run_gdocs(
            gdocs_bin,
            ["readonly", "dump-body", doc_id, *tab_flags, "--json"],
            expect_json=True,
        )
        check_content = extract_body_elements(check_body)
        active_after, _ = parse_doc_locks(check_content)
        if active_after and active_after[0]["lock_id"] == lock_id:
            # Verify no human (e.g. boss) is actively typing right now by checking fingerprint stability.
            fp1 = content_fingerprint_before_locks(check_content)
            time.sleep(1.2)
            stable_body = run_gdocs(
                gdocs_bin,
                ["readonly", "dump-body", doc_id, *tab_flags, "--json"],
                expect_json=True,
            )
            stable_content = extract_body_elements(stable_body)
            fp2 = content_fingerprint_before_locks(stable_content)
            if fp1 == fp2:
                return lock_text, stable_content, waited_cycles
            # Someone is actively editing live — wait briefly & re-verify while holding our mutex.
            for _ in range(5):
                fp1 = fp2
                time.sleep(2.5)
                stable_body = run_gdocs(
                    gdocs_bin,
                    ["readonly", "dump-body", doc_id, *tab_flags, "--json"],
                    expect_json=True,
                )
                stable_content = extract_body_elements(stable_body)
                fp2 = content_fingerprint_before_locks(stable_content)
                if fp1 == fp2:
                    return lock_text, stable_content, waited_cycles
            # Still actively edited -> release lock cleanly and abort safely!
            _delete_paragraphs_by_markers(
                gdocs_bin, doc_id, tab_flags, [lock_text], tmp_dir, "release_human_edit.json"
            )
            raise RuntimeError(
                "Có người (sếp hoặc đồng nghiệp) đang trực tiếp gõ chỉnh sửa trên tài liệu Google Docs này. "
                "Đã tự động tạm dừng an toàn để không làm xô lệch nội dung đang soạn — hãy thử lại sau vài giây."
            )

        # Lost tie-break to an earlier contender -> immediately delete ONLY our own lock and retry.
        _delete_paragraphs_by_markers(
            gdocs_bin,
            doc_id,
            tab_flags,
            [lock_text],
            tmp_dir,
            f"lock_backoff_{waited_cycles}.json",
        )
        if time.monotonic() >= deadline:
            raise RuntimeError(
                "Nhiều đồng nghiệp đang đẩy TLGP đồng thời quá thời gian chờ. "
                "Đã hủy phiên ghi an toàn để bảo vệ tài liệu gốc — vui lòng thử lại."
            )
        waited_cycles += 1
        time.sleep(random.uniform(4.0, 8.0))


def _rollback_pure_insert(
    gdocs_bin: str,
    doc_id: str,
    tab_id: str,
    tab_flags: list[str],
    builder: DocBlockBuilder,
    tmp_dir: Path,
) -> bool:
    """Atomically remove everything between START/END markers if Step B fails on a pure insert."""
    try:
        raw = run_gdocs(
            gdocs_bin,
            ["readonly", "dump-body", doc_id, *tab_flags, "--json"],
            expect_json=True,
            allow_fail=True,
        )
        content = extract_body_elements(raw)
        start_el = None
        end_el = None
        max_end = max((int(el.get("endIndex", 2) or 2) for el in content), default=2)
        for el in content:
            txt = paragraph_text(el)
            if builder.start_tag in txt and start_el is None:
                start_el = el
            elif start_el is not None and builder.end_tag in txt:
                end_el = el
                break
        if start_el is None or end_el is None:
            return False
        s_idx = int(start_el.get("startIndex", 0) or 0)
        e_idx = min(int(end_el.get("endIndex", 0) or 0), max(1, max_end - 1))
        if e_idx <= s_idx:
            return False
        rb_ops = [
            {
                "op": "raw",
                "raw_request": {"deleteContentRange": {"range": tab_range(s_idx, e_idx, tab_id)}},
            }
        ]
        rb_file = tmp_dir / "rollback_step_a.json"
        rb_file.write_text(json.dumps(rb_ops, ensure_ascii=False), encoding="utf-8")
        run_gdocs(gdocs_bin, ["mutate", "batch", doc_id, *tab_flags, "-f", str(rb_file)], allow_fail=True)
        return True
    except Exception:  # noqa: BLE001
        return False


def _sanitize_leftover_img_markers(
    gdocs_bin: str,
    doc_id: str,
    tab_flags: list[str],
    markers: list[str],
    tmp_dir: Path,
) -> None:
    """Replace any unuploaded `[[TLGP_IMG_...]]` tags so raw markers never leak to customers."""
    if not markers:
        return
    ops = [
        {
            "op": "replace",
            "find": m,
            "text": "[Chưa tải được ảnh minh họa — hãy đẩy lại phân hệ này]",
        }
        for m in markers
    ]
    f = tmp_dir / "sanitize_img_markers.json"
    f.write_text(json.dumps(ops, ensure_ascii=False), encoding="utf-8")
    run_gdocs(gdocs_bin, ["mutate", "batch", doc_id, *tab_flags, "-f", str(f)], allow_fail=True)


def push_to_google_doc(args: argparse.Namespace) -> dict[str, Any]:
    spec_paths = [Path(p).resolve() for p in args.specs]
    for sp in spec_paths:
        if not sp.is_file():
            raise RuntimeError(f"Không tìm thấy spec.json: {sp}")

    gdocs_bin = "" if (args.dry_run and args.mock_body_file) else resolve_gdocs_bin(args.gdocs_bin)
    tab_id = (args.tab or "").strip()
    tab_flags = ["--tab", tab_id] if tab_id else []

    effective_module_title = (args.module_title or "").strip()
    if not effective_module_title and spec_paths:
        try:
            first_spec = json.loads(spec_paths[0].read_text(encoding="utf-8"))
            effective_module_title = str(first_spec.get("moduleTitle") or "").strip()
        except Exception:  # noqa: BLE001
            effective_module_title = ""

    number_headings_flag = args.number_headings.lower() == "true"

    if args.dry_run:
        if args.mock_body_file:
            raw_body = json.loads(Path(args.mock_body_file).read_text(encoding="utf-8"))
            comments_raw: Any = []
        else:
            run_gdocs(gdocs_bin, ["readonly", "info", args.doc_id, "--json"], expect_json=True)
            raw_body = run_gdocs(
                gdocs_bin,
                ["readonly", "dump-body", args.doc_id, *tab_flags, "--json"],
                expect_json=True,
            )
            comments_raw = run_gdocs(
                gdocs_bin,
                ["readonly", "list-comments", args.doc_id, "--json"],
                expect_json=True,
                allow_fail=True,
            )

        content = extract_body_elements(raw_body)
        active_locks, _ = parse_doc_locks(content)
        in_flight = find_in_flight_markers(content)
        plan = plan_insertion_zone(
            content=content,
            mode=args.mode,
            section_prefix=args.section_prefix,
            section_title=args.section_title,
            module_title=effective_module_title,
            stop_heading=args.stop_heading,
        )
        del_text = extract_text_in_range(content, plan.insert_at, plan.delete_end)
        overlapping_comments = find_overlapping_open_comments(comments_raw, del_text)

        run_tag = uuid.uuid4().hex[:10].upper()
        builder = DocBlockBuilder(
            tab_id=tab_id,
            start_tag=f"[[TLGP_START_{run_tag}]]",
            end_tag=f"[[TLGP_END_{run_tag}]]",
        )
        section_count = populate_builder_from_specs(
            builder=builder,
            spec_paths=spec_paths,
            plan=plan,
            section_prefix=args.section_prefix,
            section_title=args.section_title,
            module_title=effective_module_title,
            number_headings=number_headings_flag,
        )
        auto_number_bullets = (not number_headings_flag) and plan.anchor_has_numbered_bullet
        step_a_ops = build_step_a_requests(builder, plan, auto_number_bullets=auto_number_bullets)
        return {
            "ok": True,
            "dryRun": True,
            "docId": args.doc_id,
            "tabId": tab_id,
            "sectionCount": section_count,
            "tableCount": len(builder.tables),
            "imageSlotCount": len(builder.image_slots),
            "autoNumberBullets": auto_number_bullets,
            "activeLocks": active_locks,
            "inFlightMarkers": in_flight,
            "overlappingComments": overlapping_comments,
            "plan": {
                "insertAt": plan.insert_at,
                "deleteEnd": plan.delete_end,
                "emitTopH2": plan.emit_top_h2,
                "nextModuleIndex": plan.next_module_index,
                "anchorHeading": plan.anchor_heading_text,
                "nextHeading": plan.next_heading_text,
                "stopHeading": plan.stop_heading_text,
                "matchedModule": plan.matched_module_text,
                "resolvedModuleTitle": plan.resolved_module_title,
                "anchorHasNumberedBullet": plan.anchor_has_numbered_bullet,
                "anchorListId": plan.anchor_list_id,
                "skipStartTagBullet": plan.skip_start_tag_bullet,
                "bulletBaseNest": plan.bullet_base_nest,
                "actionTaken": plan.action_taken,
            },
            "stepAOpsCount": len(step_a_ops),
            "stepAOpsPreview": step_a_ops,
        }

    # Live push path: read metadata, optionally create Drive backup copy, then acquire exclusive mutex.
    doc_info = run_gdocs(
        gdocs_bin, ["readonly", "info", args.doc_id, "--json"], expect_json=True
    )
    doc_title = str((doc_info or {}).get("title") or "")
    pre_push_rev = str((doc_info or {}).get("revisionId") or "")

    backup_doc_id = ""
    backup_web_url = ""
    if args.create_backup:
        stamp = datetime.now().strftime("%Y-%m-%d %H-%M")
        backup_title = f"{doc_title or args.doc_id} [Backup {stamp}]"
        backup_res = run_gdocs(
            gdocs_bin,
            ["mutate", "copy", args.doc_id, backup_title, "--json"],
            expect_json=True,
        )
        if isinstance(backup_res, dict):
            backup_doc_id = str(
                backup_res.get("documentId")
                or backup_res.get("id")
                or backup_res.get("docId")
                or ""
            )
            if backup_doc_id:
                backup_web_url = f"https://docs.google.com/document/d/{backup_doc_id}/edit"

    with tempfile.TemporaryDirectory(prefix="tlgp-gdocs-") as tmpdir:
        tmp = Path(tmpdir)
        lock_text = ""
        waited_cycles = 0
        if not args.no_lock:
            lock_text, content, waited_cycles = acquire_doc_lock(
                gdocs_bin=gdocs_bin,
                doc_id=args.doc_id,
                tab_id=tab_id,
                tab_flags=tab_flags,
                tmp_dir=tmp,
                wait_timeout=float(args.lock_timeout),
            )
        else:
            raw_body = run_gdocs(
                gdocs_bin,
                ["readonly", "dump-body", args.doc_id, *tab_flags, "--json"],
                expect_json=True,
            )
            content = extract_body_elements(raw_body)

        step_a_applied = False
        step_b_applied = False
        uploaded_images = 0
        fitted_tables: list[int] = []
        plan: InsertionPlan | None = None
        builder: DocBlockBuilder | None = None
        remaining_img_markers: list[str] = []

        try:
            # Always re-compute insertion plan on the FRESH locked document body (zero stale indices!).
            plan = plan_insertion_zone(
                content=content,
                mode=args.mode,
                section_prefix=args.section_prefix,
                section_title=args.section_title,
                module_title=effective_module_title,
                stop_heading=args.stop_heading,
            )

            # Open-comment protection: never silently destroy reviewer/boss comments in a replaced range.
            if plan.delete_end > plan.insert_at and not args.allow_overwrite_comments:
                comments_raw = run_gdocs(
                    gdocs_bin,
                    ["readonly", "list-comments", args.doc_id, "--json"],
                    expect_json=True,
                    allow_fail=True,
                )
                del_text = extract_text_in_range(content, plan.insert_at, plan.delete_end)
                overlaps = find_overlapping_open_comments(comments_raw, del_text)
                if overlaps:
                    preview = "; ".join(
                        f'{c["author"]}: "{c["quote"][:60]}"' for c in overlaps[:3]
                    )
                    raise RuntimeError(
                        f"Phát hiện {len(overlaps)} bình luận chưa đóng (open comment) trong vùng sắp ghi đè ({preview}). "
                        "Đã dừng an toàn để không làm mất comment nhận xét của sếp/reviewer — "
                        "hãy xử lý/resolve comment đó trước hoặc bật tùy chọn cho phép ghi đè comment."
                    )

            run_tag = uuid.uuid4().hex[:10].upper()
            builder = DocBlockBuilder(
                tab_id=tab_id,
                start_tag=f"[[TLGP_START_{run_tag}]]",
                end_tag=f"[[TLGP_END_{run_tag}]]",
            )
            section_count = populate_builder_from_specs(
                builder=builder,
                spec_paths=spec_paths,
                plan=plan,
                section_prefix=args.section_prefix,
                section_title=args.section_title,
                module_title=effective_module_title,
                number_headings=number_headings_flag,
            )
            remaining_img_markers = [s.marker for s in builder.image_slots]
            auto_number_bullets = (not number_headings_flag) and plan.anchor_has_numbered_bullet
            step_a_ops = build_step_a_requests(
                builder, plan, auto_number_bullets=auto_number_bullets
            )

            step_a_file = tmp / "step_a.json"
            step_a_file.write_text(json.dumps(step_a_ops, ensure_ascii=False), encoding="utf-8")
            run_gdocs(
                gdocs_bin,
                ["mutate", "batch", args.doc_id, *tab_flags, "-f", str(step_a_file)],
            )
            step_a_applied = True

            body_after_a = run_gdocs(
                gdocs_bin,
                ["readonly", "dump-body", args.doc_id, *tab_flags, "--json"],
                expect_json=True,
            )
            content_after_a = extract_body_elements(body_after_a)
            inserted_table_nums = find_inserted_table_numbers(content_after_a, builder)
            step_b_ops = build_step_b_requests(content_after_a, builder)
            step_b_file = tmp / "step_b.json"
            step_b_file.write_text(json.dumps(step_b_ops, ensure_ascii=False), encoding="utf-8")
            run_gdocs(
                gdocs_bin,
                ["mutate", "batch", args.doc_id, *tab_flags, "-f", str(step_b_file)],
            )
            step_b_applied = True

            delete_markers: list[str] = []
            for slot_idx, slot in enumerate(builder.image_slots):
                for img_idx, img_path in enumerate(reversed(slot.image_paths)):
                    if uploaded_images > 0:
                        time.sleep(1.5 + random.uniform(0.0, 0.5))
                    upload_path = _prepare_image_for_upload(
                        img_path, tmp, slot_idx * 10 + img_idx
                    )
                    run_gdocs(
                        gdocs_bin,
                        [
                            "mutate",
                            "insert-image-from-file",
                            args.doc_id,
                            upload_path,
                            "--after",
                            slot.marker,
                            *tab_flags,
                        ],
                    )
                    uploaded_images += 1
                delete_markers.append(slot.marker)
                if slot.marker in remaining_img_markers:
                    remaining_img_markers.remove(slot.marker)

            if delete_markers:
                _delete_paragraphs_by_markers(
                    gdocs_bin,
                    args.doc_id,
                    tab_flags,
                    delete_markers,
                    tmp,
                    "delete_img_markers.json",
                )

            # Scoped auto-fit: resize ONLY our newly inserted tables so boss's / colleagues'
            # cover tables, revision tables, and other modules remain 100% untouched!
            for t_pos, t_num in enumerate(inserted_table_nums):
                if t_pos > 0:
                    time.sleep(0.35)
                run_gdocs(
                    gdocs_bin,
                    [
                        "mutate",
                        "auto-fit-tables",
                        args.doc_id,
                        "--table",
                        str(t_num),
                        "--target-width",
                        "450",
                        *tab_flags,
                    ],
                )
                fitted_tables.append(t_num)
        except Exception:
            # Self-healing cleanup so partial failures never leave raw tags or broken empty tables.
            if (
                step_a_applied
                and not step_b_applied
                and plan is not None
                and builder is not None
                and plan.delete_end == plan.insert_at
            ):
                _rollback_pure_insert(gdocs_bin, args.doc_id, tab_id, tab_flags, builder, tmp)
            elif step_b_applied and remaining_img_markers:
                _sanitize_leftover_img_markers(
                    gdocs_bin, args.doc_id, tab_flags, remaining_img_markers, tmp
                )
            raise
        finally:
            if lock_text:
                _delete_paragraphs_by_markers(
                    gdocs_bin,
                    args.doc_id,
                    tab_flags,
                    [lock_text],
                    tmp,
                    "release_doc_lock.json",
                )

    toc = run_gdocs(
        gdocs_bin,
        ["readonly", "toc", args.doc_id, *tab_flags, "--json"],
        expect_json=True,
        allow_fail=True,
    )
    heading_anchor_args = (
        ["--heading", plan.resolved_module_title]
        if (plan and plan.resolved_module_title)
        else []
    )
    web_url = run_gdocs(
        gdocs_bin,
        ["readonly", "get-url", args.doc_id, *tab_flags, *heading_anchor_args],
        expect_json=False,
        allow_fail=True,
    )
    if not isinstance(web_url, str) or "http" not in web_url:
        web_url = f"https://docs.google.com/document/d/{args.doc_id}/edit" + (
            f"?tab={tab_id}" if tab_id else ""
        )
    else:
        for line in web_url.splitlines():
            if "https://docs.google.com/" in line:
                m = re.search(r"https://docs\.google\.com/\S+", line)
                if m:
                    web_url = m.group(0)
                    break

    return {
        "ok": True,
        "docId": args.doc_id,
        "tabId": tab_id,
        "docTitle": doc_title,
        "webUrl": web_url,
        "mode": args.mode,
        "actionTaken": plan.action_taken if plan else "",
        "resolvedModuleTitle": plan.resolved_module_title if plan else "",
        "stopHeading": plan.stop_heading_text if plan else "",
        "matchedModule": plan.matched_module_text if plan else "",
        "sectionCount": section_count,
        "tableCount": len(builder.tables) if builder else 0,
        "fittedTableNumbers": fitted_tables,
        "uploadedImages": uploaded_images,
        "prePushRevisionId": pre_push_rev,
        "backupDocId": backup_doc_id,
        "backupWebUrl": backup_web_url,
        "lockWaitedCycles": waited_cycles,
        "toc": toc or [],
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Publish TLGP spec.json + PNGs to Google Docs.")
    parser.add_argument("--doc-id", required=True)
    parser.add_argument("--tab", default="")
    parser.add_argument(
        "--mode",
        choices=["upsert_module", "replace_section", "append_section", "append"],
        default="upsert_module",
    )
    parser.add_argument("--section-prefix", default="1.4")
    parser.add_argument("--section-title", default="")
    parser.add_argument("--module-title", default="")
    parser.add_argument("--stop-heading", default="")
    parser.add_argument("--number-headings", default="false")
    parser.add_argument("--gdocs-bin", default="")
    parser.add_argument("--specs", nargs="+", required=True)
    parser.add_argument("--mock-body-file", default="")
    parser.add_argument("--create-backup", action="store_true")
    parser.add_argument("--allow-overwrite-comments", action="store_true")
    parser.add_argument("--lock-timeout", type=float, default=LOCK_WAIT_TIMEOUT_SECONDS)
    parser.add_argument("--no-lock", action="store_true")
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args()

    try:
        res = push_to_google_doc(args)
        print(json.dumps(res, ensure_ascii=False))
        return 0
    except Exception as exc:  # noqa: BLE001
        print(json.dumps({"ok": False, "error": str(exc)}, ensure_ascii=False), file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
