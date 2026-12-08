#!/usr/bin/env python3
"""Automated TLGP Generator Engine (Viettel OA Standard):
- Enforces the <= 20 units/component maximization rule:
  * Keeps fine-grained items (labels, icons, dividers) when total <= 20
  * Drops low-priority Divider items first if total > 20
  * Merges label+input mergeGroup pairs next if total still > 20
  * Drops priority-2 decorative items last if total still > 20
- Renders crisp red-box (#EE0033) annotated PNGs with smart collision-avoiding badges
- Always fills `Có`/`Không` on all 7-column UI table rows
- Emits unnumbered Heading 3/4/5 ready for Google Docs / Word auto-numbering
- Outputs `spec.json` (100% compatible with `tlgp_gdocs_push.py`), `.docx`, and Markdown preview
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Any

from PIL import Image, ImageDraw, ImageFont

MAX_UNITS_PER_COMPONENT = 20
MIN_STATIC_COMPONENT_UNITS = 8
PROTECTED_STATE_RE = re.compile(
    r"(popup|modal|dialog|drawer|dropdown|menu|tooltip|popover|bulk|alert|confirm|sheet|sidebar|overlay|expanded)",
    re.IGNORECASE,
)
RED = (238, 0, 51)
WHITE = (255, 255, 255)


def load_font(size_px: int) -> ImageFont.FreeTypeFont | ImageFont.ImageFont:
    candidates = [
        "/System/Library/Fonts/SFNS.ttf",
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
        "/Library/Fonts/Arial Bold.ttf",
    ]
    for path in candidates:
        if os.path.isfile(path):
            try:
                return ImageFont.truetype(path, size_px)
            except Exception:
                continue
    return ImageFont.load_default()


def _union_bounds(a: list[int], b: list[int]) -> list[int]:
    return [min(a[0], b[0]), min(a[1], b[1]), max(a[2], b[2]), max(a[3], b[3])]


def optimize_component_items(
    items: list[dict[str, Any]],
    max_units: int = MAX_UNITS_PER_COMPONENT,
) -> tuple[list[dict[str, Any]], list[str]]:
    """Maximize item count while strictly enforcing len(items) <= max_units.

    Priority rules:
      - priority 3 (or controlType == 'Divider'): lowest priority, dropped first if > max_units
      - mergeGroup: label+input pairs merged into 1 TextField/Tabbar if still > max_units
      - priority 2: secondary decorative items dropped last if still > max_units
    """
    notes: list[str] = []
    cur = [dict(it) for it in items]

    if len(cur) <= max_units:
        return cur, notes

    # Pass 1: drop lowest-priority Dividers one by one from the end
    while len(cur) > max_units:
        div_idx = next(
            (
                i
                for i in range(len(cur) - 1, -1, -1)
                if cur[i].get("priority", 1) >= 3
                or str(cur[i].get("controlType", "")).lower() == "divider"
            ),
            None,
        )
        if div_idx is None:
            break
        removed = cur.pop(div_idx)
        notes.append(f"Dropped low-priority Divider '{removed.get('label', '')}' to stay <= {max_units}")

    # Pass 2: merge mergeGroup pairs (e.g. Label + Input -> single TextField)
    if len(cur) > max_units:
        seen_groups: list[str] = []
        for it in cur:
            mg = str(it.get("mergeGroup") or "").strip()
            if mg and mg not in seen_groups:
                seen_groups.append(mg)
        for mg in seen_groups:
            if len(cur) <= max_units:
                break
            members = [(i, it) for i, it in enumerate(cur) if str(it.get("mergeGroup") or "").strip() == mg]
            if len(members) < 2:
                continue
            # Prefer the interactive input/tabbar as primary merged node
            primary_idx, primary = next(
                (
                    (i, it)
                    for i, it in members
                    if str(it.get("controlType", "")).lower()
                    in ("textfield", "tabbar", "checkbox", "select", "datepicker")
                ),
                members[-1],
            )
            merged = dict(primary)
            box = list(primary["bounds"])
            for _, other in members:
                if other is not primary and other.get("bounds"):
                    box = _union_bounds(box, list(other["bounds"]))
            merged["bounds"] = box
            first_pos = members[0][0]
            drop_indices = {i for i, _ in members}
            cur = [it for i, it in enumerate(cur) if i not in drop_indices]
            cur.insert(first_pos, merged)
            notes.append(f"Merged group '{mg}' ({len(members)} -> 1 {merged.get('controlType')}) to stay <= {max_units}")

    # Pass 3: drop priority 2 decorative items if still over limit
    while len(cur) > max_units:
        p2_idx = next(
            (i for i in range(len(cur) - 1, -1, -1) if cur[i].get("priority", 1) == 2),
            None,
        )
        if p2_idx is None:
            break
        removed = cur.pop(p2_idx)
        notes.append(f"Dropped secondary item '{removed.get('label', '')}' to stay <= {max_units}")

    if len(cur) > max_units:
        cur = cur[:max_units]
        notes.append(f"Trimmed tail items to strictly cap at {max_units} units")

    return cur, notes


def _dedup_interactions(
    left: list[dict[str, Any]],
    right: list[dict[str, Any]],
) -> list[dict[str, Any]]:
    out: list[dict[str, Any]] = []
    seen: set[tuple[str, str]] = set()
    for it in [*left, *right]:
        if not isinstance(it, dict):
            continue
        key = (str(it.get("action") or "").strip(), str(it.get("reaction") or "").strip())
        if not key[0] and not key[1]:
            continue
        if key not in seen:
            seen.add(key)
            out.append(dict(it))
    return out


def _strip_component_prefix(title: str) -> str:
    return re.sub(r"^\s*component\s+", "", str(title or "").strip(), flags=re.IGNORECASE).strip()


def _merge_component_titles(title_a: str, title_b: str) -> str:
    ca = _strip_component_prefix(title_a)
    cb = _strip_component_prefix(title_b)
    if not cb or cb.lower() in ca.lower():
        return f"Component {ca}" if ca else str(title_a or title_b)
    if not ca or ca.lower() in cb.lower():
        return f"Component {cb}"
    return f"Component {ca} & {cb}"


def _resolve_sec_source_path(sec: dict[str, Any], default_src: Path | None) -> Path | None:
    raw = sec.get("sourceImage")
    if raw:
        return Path(str(raw)).resolve()
    return default_src


def _same_capture_state(
    sec_a: dict[str, Any],
    sec_b: dict[str, Any],
    default_src: Path | None,
) -> bool:
    pa = _resolve_sec_source_path(sec_a, default_src)
    pb = _resolve_sec_source_path(sec_b, default_src)
    if pa is None or pb is None or pa != pb:
        return False
    ca = str(sec_a.get("captureRef") or "").strip()
    cb = str(sec_b.get("captureRef") or "").strip()
    if ca and cb and ca != cb:
        return False
    return True


def _is_protected_state_section(
    sec: dict[str, Any],
    parent_sec: dict[str, Any] | None,
    default_src: Path | None,
) -> bool:
    """Return True if `sec` represents an expanded/dynamic/independent UI state
    (popup, modal, drawer, menu, bulk bar, widened table, multi-slice tall block)
    that MUST remain a standalone Component and never be dissolved or merged."""
    if bool(sec.get("isScreen")):
        return True
    if bool(sec.get("hasExpandedState")) or bool(sec.get("standalone")) or bool(sec.get("preserveComponent")):
        return True
    if len(sec.get("imageSlices") or []) > 1:
        return True
    if parent_sec is not None and not _same_capture_state(sec, parent_sec, default_src):
        return True
    name_blob = f"{sec.get('id') or ''} {sec.get('title') or ''}"
    if PROTECTED_STATE_RE.search(name_blob):
        return True
    for it in sec.get("items") or []:
        if it.get("refSectionId") or str(it.get("controlType") or "").strip().lower() == "component":
            return True
    return False


def _is_crowded_on_parent(
    child_sec: dict[str, Any],
    parent_sec: dict[str, Any],
    min_comp_units: int,
    max_width: int = 1600,
) -> bool:
    """Keep dense large static components (>= min_comp_units) separate if their controls
    would shrink to micro-crowded boxes on the parent screen canvas."""
    c_items = child_sec.get("items") or []
    if len(c_items) < min_comp_units:
        return False
    p_crop = parent_sec.get("crop")
    if not p_crop or len(p_crop) < 4:
        return False
    pw = max(1, int(p_crop[2]) - int(p_crop[0]))
    scale = min(1.0, max_width / float(pw))
    micro_count = 0
    for it in c_items:
        b = it.get("bounds")
        if not b or len(b) < 4:
            continue
        bw = (int(b[2]) - int(b[0])) * scale
        bh = (int(b[3]) - int(b[1])) * scale
        if bw < 22.0 or bh < 18.0:
            micro_count += 1
    return (micro_count / float(len(c_items))) > 0.30


def _match_parent_item_to_child_id(
    parent_sec: dict[str, Any],
    item: dict[str, Any],
    candidates_by_id: dict[str, dict[str, Any]],
    default_src: Path | None,
    used_ids: set[str],
) -> str | None:
    ref_id = str(item.get("refSectionId") or "").strip()
    if ref_id and ref_id not in used_ids and ref_id in candidates_by_id:
        cand = candidates_by_id[ref_id]
        if not bool(cand.get("isScreen")) and _same_capture_state(cand, parent_sec, default_src):
            return ref_id

    ct_lower = str(item.get("controlType") or "").strip().lower()
    if not bool(parent_sec.get("isScreen")) and ct_lower != "component":
        return None
    pb = item.get("bounds")
    if not pb or len(pb) < 4:
        return None
    px1, py1, px2, py2 = [int(v) for v in pb]
    pad = 24
    ex1, ey1, ex2, ey2 = px1 - pad, py1 - pad, px2 + pad, py2 + pad

    best_id: str | None = None
    best_score: tuple[float, int] = (0.0, 0)
    for cid, cand in candidates_by_id.items():
        if cid in used_ids or bool(cand.get("isScreen")):
            continue
        if not _same_capture_state(cand, parent_sec, default_src):
            continue
        c_items = cand.get("items") or []
        if not c_items:
            continue
        inside = 0
        for cit in c_items:
            cb = cit.get("bounds")
            if not cb or len(cb) < 4:
                continue
            cx = (int(cb[0]) + int(cb[2])) / 2.0
            cy = (int(cb[1]) + int(cb[3])) / 2.0
            if ex1 <= cx <= ex2 and ey1 <= cy <= ey2:
                inside += 1
        ratio = inside / float(len(c_items))
        if ratio < 0.6:
            continue
        cc = cand.get("crop")
        if cc and len(cc) >= 4:
            ox = max(0, min(px2, int(cc[2])) - max(px1, int(cc[0])))
            oy = max(0, min(py2, int(cc[3])) - max(py1, int(cc[1])))
            if ox <= 0 or oy <= 0:
                continue
        score = (ratio, len(c_items))
        if score > best_score:
            best_score = score
            best_id = cid
    return best_id


def optimize_section_hierarchy(
    blueprint: dict[str, Any],
    max_units: int = MAX_UNITS_PER_COMPONENT,
    min_comp_units: int = MIN_STATIC_COMPONENT_UNITS,
) -> dict[str, Any]:
    """2-Phase Smart Component Granularity & Coalescing Optimizer:
    - Never dissolves/merges sections that have their own expanded/dynamic state
      (modals, popups, drawers, dropdown menus, bulk bars, auto-widened tables, multi-slice blocks).
    - Phase 1 (Exact 0/1 Knapsack Static Inlining): dissolves static sub-components
      (especially tiny ones < min_comp_units) directly into the parent Screen in-place
      while maximizing unit utilization <= max_units (20).
    - Phase 2 (Adjacent Static Sibling Coalescing): when the parent Screen is already too
      full to inline remaining small static sub-components (< min_comp_units), merges
      spatially adjacent static siblings (e.g. Header 4 + Toolbar 5 -> 9 units) into one
      cohesive Component without crossing any protected component in between.
    """
    if blueprint.get("autoOptimizeHierarchy") is False:
        return blueprint

    bp = json.loads(json.dumps(blueprint))
    sections: list[dict[str, Any]] = bp.get("sections") or []
    if len(sections) < 2:
        return bp

    default_src = Path(bp["sourceImage"]).resolve() if bp.get("sourceImage") else None

    # Pre-normalize IDs and optimize each section's raw item count so sizing decisions are exact
    for idx, sec in enumerate(sections):
        if not sec.get("id"):
            sec["id"] = f"sec_{idx + 1}"
        opt_items, _ = optimize_component_items(sec.get("items") or [], max_units=max_units)
        sec["items"] = opt_items

    def _run_inline_pass(
        screen_sec: dict[str, Any],
        sec_by_id: dict[str, dict[str, Any]],
        dissolved_ids: set[str],
        tiny_only: bool = False,
    ) -> bool:
        p_items = screen_sec.get("items") or []
        if not p_items:
            return False
        used_match_ids: set[str] = set()
        cands: list[tuple[int, str, int, bool]] = []  # (parent_item_idx, child_id, child_len, is_tiny)
        for p_idx, p_it in enumerate(p_items):
            cid = _match_parent_item_to_child_id(screen_sec, p_it, sec_by_id, default_src, used_match_ids)
            if cid is None or cid in dissolved_ids:
                continue
            used_match_ids.add(cid)
            child = sec_by_id[cid]
            if _is_protected_state_section(child, screen_sec, default_src):
                continue
            c_items = child.get("items") or []
            if not c_items:
                continue
            is_tiny = len(c_items) < min_comp_units
            if tiny_only and not is_tiny:
                continue
            if not is_tiny and _is_crowded_on_parent(child, screen_sec, min_comp_units):
                continue
            cands.append((p_idx, cid, len(c_items), is_tiny))

        if not cands:
            return False

        base_n = len(p_items)
        chosen_indices: list[int] = []
        if len(cands) <= 18:
            best_mask = 0
            best_key = (-1, -1)
            for mask in range(1, 1 << len(cands)):
                delta_sum = 0
                tiny_cnt = 0
                sel_cnt = 0
                idx_pen = 0
                for bit, (p_idx, _cid, clen, is_tiny) in enumerate(cands):
                    if (mask >> bit) & 1:
                        delta_sum += clen - 1
                        if is_tiny:
                            tiny_cnt += 1
                        sel_cnt += 1
                        idx_pen += p_idx
                total_u = base_n + delta_sum
                if total_u > max_units:
                    continue
                score = tiny_cnt * 1000 + total_u * 10 + sel_cnt * 5
                key = (score, -idx_pen)
                if key > best_key:
                    best_key = key
                    best_mask = mask
            for bit in range(len(cands)):
                if (best_mask >> bit) & 1:
                    chosen_indices.append(bit)
        else:
            order = sorted(range(len(cands)), key=lambda b: (not cands[b][3], cands[b][2], cands[b][0]))
            cur_u = base_n
            for bit in order:
                delta = cands[bit][2] - 1
                if cur_u + delta <= max_units:
                    cur_u += delta
                    chosen_indices.append(bit)

        if not chosen_indices:
            return False

        chosen_map = {cands[b][0]: cands[b][1] for b in chosen_indices}
        new_items: list[dict[str, Any]] = []
        merged_interactions = list(screen_sec.get("interactions") or [])
        h_notes = list(screen_sec.get("_hierarchyNotes") or [])
        for p_idx, p_it in enumerate(p_items):
            cid = chosen_map.get(p_idx)
            if cid is None:
                new_items.append(p_it)
                continue
            child = sec_by_id[cid]
            child_items = [dict(x) for x in (child.get("items") or [])]
            new_items.extend(child_items)
            merged_interactions = _dedup_interactions(merged_interactions, child.get("interactions") or [])
            h_notes.append(
                f"Gộp trực tiếp '{child.get('title', cid)}' ({len(child_items)} đơn vị tĩnh) vào màn hình chính"
            )
            dissolved_ids.add(cid)

        screen_sec["items"] = new_items
        screen_sec["interactions"] = merged_interactions
        screen_sec["_hierarchyNotes"] = h_notes
        return True

    # Phase 1: Exact 0/1 Knapsack Static Inlining into each parent Screen
    sec_by_id: dict[str, dict[str, Any]] = {str(s["id"]): s for s in sections}
    dissolved_ids: set[str] = set()
    screen_secs = [s for s in sections if bool(s.get("isScreen"))]
    for scr in screen_secs:
        _run_inline_pass(scr, sec_by_id, dissolved_ids, tiny_only=False)

    if dissolved_ids:
        sections = [s for s in sections if str(s["id"]) not in dissolved_ids]
        sec_by_id = {str(s["id"]): s for s in sections}

    # Phase 2: Coalesce spatially adjacent small static siblings (< min_comp_units) that couldn't fit inline
    # Group by (resolved_source_path, captureRef)
    merged_removed_ids: set[str] = set()
    while True:
        did_merge = False
        # Find parent screen (if any) for each capture state so we respect protected barriers between siblings
        screens_by_src: dict[Path, list[dict[str, Any]]] = {}
        for s in sections:
            if bool(s.get("isScreen")):
                sp = _resolve_sec_source_path(s, default_src)
                if sp is not None:
                    screens_by_src.setdefault(sp, []).append(s)

        # Collect non-protected static sections with valid crops
        groups: dict[tuple[Path, str], list[dict[str, Any]]] = {}
        for s in sections:
            sid = str(s["id"])
            if sid in merged_removed_ids or bool(s.get("isScreen")):
                continue
            sp = _resolve_sec_source_path(s, default_src)
            if sp is None:
                continue
            parent_ref = (screens_by_src.get(sp) or [None])[0]
            if _is_protected_state_section(s, parent_ref, default_src):
                continue
            crop = s.get("crop")
            if not crop or len(crop) < 4:
                continue
            gkey = (sp, str(s.get("captureRef") or "").strip())
            groups.setdefault(gkey, []).append(s)

        for (sp, _cref), members in groups.items():
            if len(members) < 2:
                continue
            members.sort(key=lambda s: (int(s["crop"][1]), int(s["crop"][0])))
            parent_ref = (screens_by_src.get(sp) or [None])[0]

            # Collect vertical midpoints of protected boxes on parent screen (e.g. main data table)
            # so we never merge a top header with a bottom footer across a middle table
            barrier_ys: list[float] = []
            if parent_ref is not None:
                used_tmp: set[str] = set()
                for pit in parent_ref.get("items") or []:
                    mcid = _match_parent_item_to_child_id(parent_ref, pit, sec_by_id, default_src, used_tmp)
                    is_static_member = mcid is not None and any(str(m["id"]) == mcid for m in members)
                    if is_static_member:
                        used_tmp.add(mcid)
                        continue
                    pb = pit.get("bounds")
                    if pb and len(pb) >= 4:
                        barrier_ys.append((int(pb[1]) + int(pb[3])) / 2.0)

            best_pair: tuple[dict[str, Any], dict[str, Any]] | None = None
            best_pair_score = (-1, -1)
            for i in range(len(members) - 1):
                a = members[i]
                b = members[i + 1]
                la = len(a.get("items") or [])
                lb = len(b.get("items") or [])
                if la >= min_comp_units and lb >= min_comp_units:
                    continue
                if la + lb > max_units:
                    continue
                ca = [int(v) for v in a["crop"]]
                cb = [int(v) for v in b["crop"]]
                v_gap = max(0, cb[1] - ca[3])
                v_overlap = min(ca[3], cb[3]) - max(ca[1], cb[1])
                h_gap = max(0, cb[0] - ca[2]) if cb[0] >= ca[0] else max(0, ca[0] - cb[2])
                spatially_adj = (v_gap <= 220) or (v_overlap > 0 and h_gap <= 220)
                if not spatially_adj:
                    continue
                if any(ca[3] < by < cb[1] for by in barrier_ys):
                    continue
                both_tiny = 1 if (la < min_comp_units and lb < min_comp_units) else 0
                pscore = (both_tiny * 100 + (la + lb), -v_gap)
                if pscore > best_pair_score:
                    best_pair_score = pscore
                    best_pair = (a, b)

            if best_pair is not None:
                a, b = best_pair
                aid, bid = str(a["id"]), str(b["id"])
                la, lb = len(a.get("items") or []), len(b.get("items") or [])
                orig_title_a = str(a.get("title") or aid)
                orig_title_b = str(b.get("title") or bid)
                new_title = _merge_component_titles(orig_title_a, orig_title_b)
                new_crop = _union_bounds([int(v) for v in a["crop"]], [int(v) for v in b["crop"]])
                desc_parts = [d for d in (str(a.get("description") or "").strip(), str(b.get("description") or "").strip()) if d]
                a["title"] = new_title
                a["crop"] = new_crop
                a["items"] = [*(a.get("items") or []), *(b.get("items") or [])]
                a["description"] = " ".join(desc_parts)
                a["interactions"] = _dedup_interactions(a.get("interactions") or [], b.get("interactions") or [])
                a["_hierarchyNotes"] = [
                    *(a.get("_hierarchyNotes") or []),
                    *(b.get("_hierarchyNotes") or []),
                    f"Gộp khối tĩnh nhỏ '{orig_title_a}' ({la}) + '{orig_title_b}' ({lb}) -> {la + lb} đơn vị",
                ]
                merged_removed_ids.add(bid)

                # Update any parent screen that referenced A and B so its 2 Component boxes coalesce into 1!
                for scr in screens_by_src.get(sp) or []:
                    s_items = scr.get("items") or []
                    idx_a: int | None = None
                    idx_b: int | None = None
                    used_u: set[str] = set()
                    for pi, pit in enumerate(s_items):
                        mcid = _match_parent_item_to_child_id(scr, pit, sec_by_id, default_src, used_u)
                        if mcid == aid and idx_a is None:
                            idx_a = pi
                            used_u.add(aid)
                        elif mcid == bid and idx_b is None:
                            idx_b = pi
                            used_u.add(bid)
                    if idx_a is not None and idx_b is not None:
                        ia, ib = s_items[idx_a], s_items[idx_b]
                        unified = dict(ia)
                        unified["label"] = _strip_component_prefix(new_title)
                        unified["controlType"] = "Component"
                        unified["refSectionId"] = aid
                        unified["description"] = a["description"] or str(ia.get("description") or "")
                        if ia.get("bounds") and ib.get("bounds"):
                            unified["bounds"] = _union_bounds(
                                [int(v) for v in ia["bounds"]],
                                [int(v) for v in ib["bounds"]],
                            )
                        first_i = min(idx_a, idx_b)
                        scr["items"] = [it for pi, it in enumerate(s_items) if pi not in (idx_a, idx_b)]
                        scr["items"].insert(first_i, unified)

                sections = [s for s in sections if str(s["id"]) != bid]
                sec_by_id = {str(s["id"]): s for s in sections}
                did_merge = True
                break

        if not did_merge:
            break

    # Bonus Cleanup Pass: if merging siblings freed slots on a screen, inline any still-tiny static component
    post_dissolved: set[str] = set()
    for scr in [s for s in sections if bool(s.get("isScreen"))]:
        _run_inline_pass(scr, sec_by_id, post_dissolved, tiny_only=True)
    if post_dissolved:
        sections = [s for s in sections if str(s["id"]) not in post_dissolved]

    bp["sections"] = sections
    return bp


def _rects_overlap(a: tuple[int, int, int, int], b: tuple[int, int, int, int], pad: int = 2) -> bool:
    return not (
        a[2] + pad <= b[0]
        or b[2] + pad <= a[0]
        or a[3] + pad <= b[1]
        or b[3] + pad <= a[1]
    )


def _ink_darkness_score(gray_img: Image.Image, rect: tuple[int, int, int, int]) -> float:
    """Estimate fraction of dark foreground/text pixels under a candidate badge rect."""
    w, h = gray_img.size
    x1 = max(0, min(w - 1, rect[0]))
    y1 = max(0, min(h - 1, rect[1]))
    x2 = max(x1 + 1, min(w, rect[2]))
    y2 = max(y1 + 1, min(h, rect[3]))
    crop = gray_img.crop((x1, y1, x2, y2))
    pixels = list(crop.get_flattened_data()) if hasattr(crop, "get_flattened_data") else list(crop.getdata())
    if not pixels:
        return 0.0
    dark = sum(1 for p in pixels if p < 200)
    return dark / float(len(pixels))


def _map_badge_pos_to_workspace(pname: str) -> tuple[str, str, str]:
    """Map auto-generate badge position name -> (badgePosition, badgePlacement, pillCorner) for Kounter Canvas."""
    mapping = {
        "outside_top_left": ("top_left", "outside", "top_left"),
        "outside_top_center": ("top_center", "outside", "top_left"),
        "outside_top_right": ("top_right", "outside", "top_right"),
        "outside_bottom_left": ("bottom_left", "outside", "bottom_left"),
        "outside_bottom_center": ("bottom_center", "outside", "bottom_right"),
        "outside_bottom_right": ("bottom_right", "outside", "bottom_right"),
        "outside_right": ("middle_right", "outside", "top_right"),
        "outside_left": ("middle_left", "outside", "top_left"),
        "top_right": ("top_right", "inside", "top_right"),
        "top_left": ("top_left", "inside", "top_left"),
        "top_center": ("top_center", "inside", "top_left"),
        "bottom_right": ("bottom_right", "inside", "bottom_right"),
        "bottom_left": ("bottom_left", "inside", "bottom_left"),
        "middle_right": ("middle_right", "inside", "top_right"),
        "middle_left": ("middle_left", "inside", "top_left"),
    }
    return mapping.get(pname, ("top_left", "edge", "top_left"))


def render_annotated_crop(
    base_img: Image.Image,
    crop_rect: list[int],
    items: list[dict[str, Any]],
    out_path: Path,
    start_num: int = 1,
    max_width: int = 1600,
    meta_out: dict[str, Any] | None = None,
) -> Path:
    """Crop `crop_rect` from `base_img`, draw crisp #EE0033 boxes & collision-free numbered badges.
    When `meta_out` is provided, populates raw un-annotated crop image + pixel bounds & chosen badge positions
    so Kounter's interactive Annotator Canvas (`Chỉnh khung`) can load and edit every auto-generated box directly.
    """
    cx1, cy1, cx2, cy2 = [int(v) for v in crop_rect]
    iw, ih = base_img.size
    cx1 = max(0, min(iw - 1, cx1))
    cy1 = max(0, min(ih - 1, cy1))
    cx2 = max(cx1 + 1, min(iw, cx2))
    cy2 = max(cy1 + 1, min(ih, cy2))

    cropped = base_img.crop((cx1, cy1, cx2, cy2)).convert("RGB")
    cw, ch = cropped.size
    scale = 1.0
    if cw > max_width:
        scale = max_width / float(cw)
        cropped = cropped.resize((int(round(cw * scale)), int(round(ch * scale))), Image.LANCZOS)
        cw, ch = cropped.size

    raw_crop = cropped.copy() if meta_out is not None else None
    gray = cropped.convert("L")
    draw = ImageDraw.Draw(cropped)

    # Scale stroke & badge size proportionally to rendered width so all crops look uniform
    stroke_w = max(2, int(round(min(cw, ch) * 0.0032)))
    stroke_w = min(stroke_w, 4)
    font_px = max(16, min(28, int(round(cw * 0.022))))
    font = load_font(font_px)

    placed_badges: list[tuple[int, int, int, int]] = []

    # First pass: draw all red rectangles
    scaled_boxes: list[tuple[int, tuple[int, int, int, int], str | None]] = []
    for idx, it in enumerate(items):
        bx1, by1, bx2, by2 = [int(v) for v in it["bounds"]]
        rx1 = max(1, min(cw - 2, int(round((bx1 - cx1) * scale))))
        ry1 = max(1, min(ch - 2, int(round((by1 - cy1) * scale))))
        rx2 = max(rx1 + 4, min(cw - 2, int(round((bx2 - cx1) * scale))))
        ry2 = max(ry1 + 4, min(ch - 2, int(round((by2 - cy1) * scale))))
        draw.rectangle([rx1, ry1, rx2, ry2], outline=RED, width=stroke_w)
        scaled_boxes.append((start_num + idx, (rx1, ry1, rx2, ry2), it.get("badgePos")))

    # Second pass: place numbered badges avoiding badge collisions, other boxes, and dark text ink
    all_box_rects = [b for _, b, _ in scaled_boxes]
    recorded_boxes: list[dict[str, Any]] = []
    for box_idx, (num, (rx1, ry1, rx2, ry2), pref_pos) in enumerate(scaled_boxes):
        label = str(num)
        tb = draw.textbbox((0, 0), label, font=font)
        tw = tb[2] - tb[0]
        th = tb[3] - tb[1]
        pad_x = max(6, int(round(font_px * 0.34)))
        pad_y = max(3, int(round(font_px * 0.18)))
        bw = max(tw + pad_x * 2, th + pad_y * 2)
        bh = th + pad_y * 2
        inset = stroke_w
        is_small = (rx2 - rx1) < max(95, bw * 2 + 12) or (ry2 - ry1) < max(64, bh + 16)

        positions = {
            "top_right": (rx2 - bw - inset, ry1 + inset),
            "top_left": (rx1 + inset, ry1 + inset),
            "bottom_right": (rx2 - bw - inset, ry2 - bh - inset),
            "bottom_left": (rx1 + inset, ry2 - bh - inset),
            "middle_right": (rx2 - bw - inset, (ry1 + ry2 - bh) // 2),
            "middle_left": (rx1 + inset, (ry1 + ry2 - bh) // 2),
            "middle_center": ((rx1 + rx2 - bw) // 2, (ry1 + ry2 - bh) // 2),
            "top_center": ((rx1 + rx2 - bw) // 2, ry1 + inset),
            "outside_top_left": (rx1, max(1, ry1 - bh - 3)),
            "outside_top_center": ((rx1 + rx2 - bw) // 2, max(1, ry1 - bh - 3)),
            "outside_top_right": (max(1, rx2 - bw), max(1, ry1 - bh - 3)),
            "outside_bottom_left": (rx1, min(ch - bh - 1, ry2 + 3)),
            "outside_bottom_center": ((rx1 + rx2 - bw) // 2, min(ch - bh - 1, ry2 + 3)),
            "outside_bottom_right": (max(1, rx2 - bw), min(ch - bh - 1, ry2 + 3)),
            "outside_right": (min(cw - bw - 1, rx2 + 4), (ry1 + ry2 - bh) // 2),
            "outside_left": (max(1, rx1 - bw - 4), (ry1 + ry2 - bh) // 2),
        }

        if is_small:
            order = [
                "outside_top_center",
                "outside_right",
                "outside_left",
                "outside_bottom_center",
                "outside_top_right",
                "outside_top_left",
                "outside_bottom_right",
                "outside_bottom_left",
                "top_right",
                "top_left",
                "bottom_right",
                "bottom_left",
                "middle_right",
                "middle_left",
                "top_center",
                "middle_center",
            ]
        else:
            order = [
                "top_right",
                "bottom_right",
                "top_left",
                "bottom_left",
                "outside_top_center",
                "outside_right",
                "outside_left",
                "outside_top_right",
                "outside_top_left",
                "outside_bottom_center",
                "outside_bottom_right",
                "outside_bottom_left",
                "middle_right",
                "middle_left",
                "top_center",
                "middle_center",
            ]
        if pref_pos in positions:
            order = [pref_pos] + [p for p in order if p != pref_pos]

        best_rect: tuple[int, int, int, int] | None = None
        best_pname = order[0]
        best_score = 1e9
        for rank, pname in enumerate(order):
            px, py = positions[pname]
            px = max(1, min(cw - bw - 1, int(px)))
            py = max(1, min(ch - bh - 1, int(py)))
            cand = (px, py, px + bw, py + bh)
            overlap_pen = sum(12.0 for pb in placed_badges if _rects_overlap(cand, pb))
            ink_pen = _ink_darkness_score(gray, cand) * 4.5
            # Strongly respect explicit badgePos when it doesn't collide with another badge
            if pref_pos and pname == pref_pos:
                score = overlap_pen
                if overlap_pen == 0.0:
                    best_rect = cand
                    best_pname = pname
                    break
            else:
                other_box_pen = sum(
                    0.9
                    for oi, ob in enumerate(all_box_rects)
                    if oi != box_idx and _rects_overlap(cand, ob, pad=0)
                )
                pref_pen = (3.0 if pref_pos else 0.0) + rank * 0.08
                score = overlap_pen + ink_pen + other_box_pen + pref_pen
            if score < best_score:
                best_score = score
                best_rect = cand
                best_pname = pname

        assert best_rect is not None
        placed_badges.append(best_rect)
        if meta_out is not None:
            bp, bpl, pc = _map_badge_pos_to_workspace(best_pname)
            recorded_boxes.append(
                {
                    "number": str(num),
                    "bounds": {"x": rx1, "y": ry1, "w": max(4, rx2 - rx1), "h": max(4, ry2 - ry1)},
                    "badgePosition": bp,
                    "badgePlacement": bpl,
                    "pillCorner": pc,
                }
            )
        px1, py1, px2, py2 = best_rect
        rad = max(3, int(round(bh * 0.18)))
        draw.rounded_rectangle(
            [px1, py1, px2, py2],
            radius=rad,
            fill=WHITE,
            outline=RED,
            width=max(2, stroke_w - 1),
        )
        draw.text(
            ((px1 + px2) / 2.0, (py1 + py2) / 2.0),
            label,
            fill=RED,
            font=font,
            anchor="mm",
        )

    out_path.parent.mkdir(parents=True, exist_ok=True)
    cropped.save(str(out_path), format="PNG", compress_level=3)
    if meta_out is not None:
        meta_out["rawImage"] = raw_crop
        meta_out["width"] = cw
        meta_out["height"] = ch
        meta_out["cropOrigin"] = (cx1, cy1)
        meta_out["scale"] = scale
        meta_out["boxes"] = recorded_boxes
    return out_path


def resolve_blueprint_rects(blueprint: dict[str, Any], captured_rects: dict[str, Any] | None) -> dict[str, Any]:
    """Resolve declarative `captureRef`, `cropRef`, `cropPad`, and `rectRef` references
    from `captured_dom_rects.json` so blueprints never require manual pixel transcription."""
    if not captured_rects:
        return blueprint

    bp = json.loads(json.dumps(blueprint))
    for sec in bp.get("sections") or []:
        cap_id = sec.get("captureRef")
        cap = captured_rects.get(cap_id) if cap_id else None
        if cap:
            if not sec.get("sourceImage") and cap.get("image"):
                sec["sourceImage"] = cap["image"]
            rects = cap.get("rects") or {}
            if not sec.get("crop") and sec.get("cropRef"):
                base_crop = rects.get(sec["cropRef"])
                if not base_crop:
                    raise ValueError(f"Missing cropRef '{sec['cropRef']}' in capture '{cap_id}'")
                pad = sec.get("cropPad") or [0, 0, 0, 0]
                if isinstance(pad, int):
                    pad = [pad, pad, pad, pad]
                sec["crop"] = [
                    max(0, int(base_crop[0]) - int(pad[0])),
                    max(0, int(base_crop[1]) - int(pad[1])),
                    int(base_crop[2]) + int(pad[2]),
                    int(base_crop[3]) + int(pad[3]),
                ]
        for sl in sec.get("imageSlices") or []:
            sl_cap_id = sl.get("captureRef") or cap_id
            sl_cap = captured_rects.get(sl_cap_id) if sl_cap_id else None
            if sl_cap:
                if not sl.get("sourceImage") and sl_cap.get("image"):
                    sl["sourceImage"] = sl_cap["image"]
                sl_rects = sl_cap.get("rects") or {}
                if not sl.get("crop") and sl.get("cropRef"):
                    b_crop = sl_rects.get(sl["cropRef"])
                    if not b_crop:
                        raise ValueError(f"Missing slice cropRef '{sl['cropRef']}' in capture '{sl_cap_id}'")
                    pad = sl.get("cropPad") or [0, 0, 0, 0]
                    if isinstance(pad, int):
                        pad = [pad, pad, pad, pad]
                    sl["crop"] = [
                        max(0, int(b_crop[0]) - int(pad[0])),
                        max(0, int(b_crop[1]) - int(pad[1])),
                        int(b_crop[2]) + int(pad[2]),
                        int(b_crop[3]) + int(pad[3]),
                    ]
        rects = cap.get("rects") or {} if cap else {}
        for it in sec.get("items") or []:
            if not it.get("bounds") and it.get("rectRef"):
                ref_key = str(it["rectRef"])
                if "." in ref_key:
                    c_key, r_key = ref_key.split(".", 1)
                    val = (captured_rects.get(c_key) or {}).get("rects", {}).get(r_key)
                else:
                    val = rects.get(ref_key)
                if not val:
                    raise ValueError(f"Missing rectRef '{ref_key}' in capture '{cap_id}'")
                trim = it.get("rectTrim") or [0, 0, 0, 0]
                it["bounds"] = [
                    int(val[0]) + int(trim[0]),
                    int(val[1]) + int(trim[1]),
                    int(val[2]) - int(trim[2]),
                    int(val[3]) - int(trim[3]),
                ]
    return bp


def build_tlgp_outputs(
    blueprint: dict[str, Any],
    out_dir: Path,
    captured_rects: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Run unit optimization, render annotated PNGs, generate spec.json, .docx, and Markdown preview."""
    blueprint = resolve_blueprint_rects(blueprint, captured_rects)
    max_units = int(blueprint.get("maxUnits") or MAX_UNITS_PER_COMPONENT)
    min_comp_units = int(blueprint.get("minComponentUnits") or MIN_STATIC_COMPONENT_UNITS)
    blueprint = optimize_section_hierarchy(blueprint, max_units=max_units, min_comp_units=min_comp_units)
    out_dir.mkdir(parents=True, exist_ok=True)
    ann_dir = out_dir / "annotated"
    raw_dir = out_dir / "raw"
    editable_root = out_dir / "editable"
    if ann_dir.exists():
        for old_png in ann_dir.glob("*.png"):
            old_png.unlink(missing_ok=True)
    ann_dir.mkdir(parents=True, exist_ok=True)
    raw_dir.mkdir(parents=True, exist_ok=True)
    if editable_root.exists():
        shutil.rmtree(editable_root)
    editable_root.mkdir(parents=True, exist_ok=True)

    default_source_image = Path(blueprint["sourceImage"]).resolve() if blueprint.get("sourceImage") else None
    img_cache: dict[Path, Image.Image] = {}

    def resolve_source_path(path_str: str | None) -> Path:
        p = Path(path_str).resolve() if path_str else default_source_image
        if p is None:
            raise ValueError("Missing sourceImage on section and blueprint")
        return p

    def load_source_image(path_str: str | None) -> Image.Image:
        p = resolve_source_path(path_str)
        if p not in img_cache:
            img_cache[p] = Image.open(p)
        return img_cache[p]

    module_title = str(blueprint.get("moduleTitle") or "Phân hệ").strip()
    section_title = str(blueprint.get("sectionTitle") or "").strip()
    section_prefix = str(blueprint.get("sectionPrefix") or "1.4").strip()
    doc_mode = str(blueprint.get("docMode") or "full").strip().lower()
    base_ref = str(blueprint.get("baseRef") or "master").strip()

    # Process sections in Bottom-Up order (already ordered in blueprint["sections"])
    raw_sections = blueprint.get("sections") or []
    processed_sections: list[dict[str, Any]] = []
    budget_report: list[dict[str, Any]] = []
    editable_items: list[dict[str, Any]] = []
    section_records: dict[str, dict[str, Any]] = {}
    nested_section_ids: set[str] = set()

    def find_child_section_for_item(
        parent_sec_id: str,
        parent_is_screen: bool,
        item: dict[str, Any],
        slice_src_path: Path,
    ) -> dict[str, Any] | None:
        """Match a parent box to a previously rendered sub-component on the SAME source image
        so Kounter `Chỉnh khung` builds a real multi-level tree (`childrenIds`) instead of empty drill-downs."""
        ref_id = str(item.get("refSectionId") or "").strip()
        if ref_id and ref_id != parent_sec_id and ref_id not in nested_section_ids:
            cand = section_records.get(ref_id)
            if (
                cand is not None
                and not cand["isScreen"]
                and cand["sourcePath"] == slice_src_path
                and len(cand["normItems"]) > 0
            ):
                return cand

        ct_lower = str(item.get("controlType") or "").strip().lower()
        if not parent_is_screen and ct_lower != "component":
            return None
        p_raw = item.get("bounds")
        if not p_raw or len(p_raw) < 4:
            return None
        px1, py1, px2, py2 = [int(v) for v in p_raw]
        pad = 24
        ex1, ey1, ex2, ey2 = px1 - pad, py1 - pad, px2 + pad, py2 + pad

        best_rec: dict[str, Any] | None = None
        best_score: tuple[float, int] = (0.0, 0)
        for cand in section_records.values():
            if cand["secId"] == parent_sec_id or cand["secId"] in nested_section_ids:
                continue
            if cand["isScreen"] or cand["sourcePath"] != slice_src_path:
                continue
            c_items = cand["normItems"]
            if not c_items:
                continue
            inside = 0
            for cit in c_items:
                cb = cit.get("bounds")
                if not cb or len(cb) < 4:
                    continue
                cx_mid = (int(cb[0]) + int(cb[2])) / 2.0
                cy_mid = (int(cb[1]) + int(cb[3])) / 2.0
                if ex1 <= cx_mid <= ex2 and ey1 <= cy_mid <= ey2:
                    inside += 1
            ratio = inside / float(len(c_items))
            if ratio < 0.6:
                continue
            cc = cand.get("crop")
            if cc and len(cc) >= 4:
                ox = max(0, min(px2, int(cc[2])) - max(px1, int(cc[0])))
                oy = max(0, min(py2, int(cc[3])) - max(py1, int(cc[1])))
                if ox <= 0 or oy <= 0:
                    continue
            score = (ratio, len(c_items))
            if score > best_score:
                best_score = score
                best_rec = cand
        return best_rec

    for sec_idx, sec in enumerate(raw_sections):
        sec_id = str(sec.get("id") or f"sec_{sec_idx + 1}")
        sec_title = str(sec["title"]).strip()
        is_screen = bool(sec.get("isScreen"))
        sec_change_type = str(sec.get("changeType") or "").strip().lower()
        sec_change_summary = str(sec.get("changeSummary") or "").strip()
        sec_desc = str(sec.get("description") or "").strip()
        sec_interactions = sec.get("interactions") or []
        sec_apis = sec.get("apis") or []
        opt_items, opt_notes = optimize_component_items(sec.get("items") or [], max_units=max_units)

        # Normalize required/editable to explicit booleans on EVERY item
        norm_items: list[dict[str, Any]] = []
        for it in opt_items:
            ni = dict(it)
            ni["required"] = bool(ni.get("required", False))
            ni["editable"] = bool(ni.get("editable", False))
            if ni.get("maxLength") in ("", None):
                ni["maxLength"] = None
            desc_s = str(ni.get("description") or "").strip()
            if doc_mode == "upgrade":
                it_ct = str(ni.get("changeType") or "").strip().lower()
                if it_ct == "added" and not desc_s.startswith("[Thêm mới]"):
                    desc_s = f"[Thêm mới] {desc_s}" if desc_s else "[Thêm mới]"
                elif it_ct == "modified" and not desc_s.startswith("[Nâng cấp]"):
                    desc_s = f"[Nâng cấp] {desc_s}" if desc_s else "[Nâng cấp]"
            ni["description"] = desc_s
            norm_items.append(ni)

        # Support single or multiple crop slices (e.g. tall full-screen split) and per-section sourceImage
        sec_src_path = resolve_source_path(sec.get("sourceImage"))
        sec_img = load_source_image(sec.get("sourceImage"))
        img_slices = sec.get("imageSlices") or [{"crop": sec["crop"], "itemIndices": list(range(len(norm_items)))}]
        annotated_files: list[str] = []
        running_stt = 1
        for slice_idx, sl in enumerate(img_slices):
            sl_items = [norm_items[i] for i in sl["itemIndices"] if i < len(norm_items)]
            slice_slug = f"{sec_idx + 1:02d}_{sec_id}" + (f"_part{slice_idx + 1}" if len(img_slices) > 1 else "")
            fname = f"{slice_slug}.png"
            out_png = ann_dir / fname
            slice_src_path = resolve_source_path(sl.get("sourceImage")) if sl.get("sourceImage") else sec_src_path
            slice_img = load_source_image(sl.get("sourceImage")) if sl.get("sourceImage") else sec_img
            render_meta: dict[str, Any] = {}
            render_annotated_crop(
                slice_img,
                sl["crop"],
                sl_items,
                out_png,
                start_num=running_stt,
                meta_out=render_meta,
            )
            running_stt += len(sl_items)
            annotated_files.append(f"annotated/{fname}")

            # Reverse-sync: emit an interactive Kounter Annotator workspace + spec.json for this slice
            raw_crop_img = render_meta.get("rawImage")
            if raw_crop_img is not None:
                slice_dir = editable_root / slice_slug
                (slice_dir / "raw").mkdir(parents=True, exist_ok=True)
                (slice_dir / "annotated").mkdir(parents=True, exist_ok=True)
                raw_crop_img.save(str(slice_dir / "source.png"), format="PNG", compress_level=3)
                shutil.copy2(slice_dir / "source.png", slice_dir / "raw" / "root.png")
                shutil.copy2(out_png, slice_dir / "annotated" / "root_1.png")

                cw = int(render_meta.get("width") or raw_crop_img.width)
                ch = int(render_meta.get("height") or raw_crop_img.height)
                crop_ox, crop_oy = render_meta.get("cropOrigin") or (0, 0)
                crop_scale = float(render_meta.get("scale") or 1.0)
                rec_boxes = render_meta.get("boxes") or []
                slice_title = (
                    f"{sec_title} (Phần {slice_idx + 1}/{len(img_slices)})"
                    if len(img_slices) > 1
                    else sec_title
                )

                root_comp_ids: list[str] = []
                ws_components: dict[str, Any] = {}
                slice_spec_nodes: list[dict[str, Any]] = []
                for bi, it in enumerate(sl_items):
                    box_info = rec_boxes[bi] if bi < len(rec_boxes) else {}
                    cid = f"auto_{slice_slug}_{bi + 1}"
                    root_comp_ids.append(cid)
                    p_bounds = dict(box_info.get("bounds") or {"x": 0, "y": 0, "w": 40, "h": 24})
                    ws_components[cid] = {
                        "id": cid,
                        "number": str(box_info.get("number") or (bi + 1)),
                        "label": str(it.get("label") or f"Thành phần {bi + 1}"),
                        "parentId": None,
                        "childrenIds": [],
                        "bounds": p_bounds,
                        "style": {
                            "pillCorner": box_info.get("pillCorner") or "top_left",
                            "badgePosition": box_info.get("badgePosition") or "top_left",
                            "badgePlacement": box_info.get("badgePlacement") or "inside",
                        },
                    }
                    p_spec_node: dict[str, Any] = {
                        "id": cid,
                        "label": str(it.get("label") or f"Thành phần {bi + 1}"),
                        "controlType": str(it.get("controlType") or "Text"),
                        "required": bool(it.get("required", False)),
                        "maxLength": it.get("maxLength"),
                        "editable": bool(it.get("editable", False)),
                        "description": str(it.get("description") or ""),
                        "childrenIds": [],
                        "annotatedImages": [],
                        "interactions": [],
                        "apis": [],
                    }

                    # Nest child sub-component boxes directly into `childrenIds` when on the SAME source image
                    # so drilling into any component box inside `Chỉnh khung` shows all numbered child boxes!
                    child_rec = find_child_section_for_item(sec_id, is_screen, it, slice_src_path)
                    if child_rec is not None:
                        nested_section_ids.add(child_rec["secId"])
                        px = int(p_bounds["x"])
                        py = int(p_bounds["y"])
                        pw = max(4, int(p_bounds["w"]))
                        ph = max(4, int(p_bounds["h"]))
                        child_cids: list[str] = []
                        child_spec_nodes: list[dict[str, Any]] = []
                        c_boxes_meta = child_rec.get("boxesMeta") or []

                        for ci, cit in enumerate(child_rec["normItems"]):
                            c_raw = cit.get("bounds")
                            if not c_raw or len(c_raw) < 4:
                                continue
                            cbx1, cby1, cbx2, cby2 = [int(v) for v in c_raw]
                            rx1 = int(round((cbx1 - crop_ox) * crop_scale))
                            ry1 = int(round((cby1 - crop_oy) * crop_scale))
                            rx2 = int(round((cbx2 - crop_ox) * crop_scale))
                            ry2 = int(round((cby2 - crop_oy) * crop_scale))
                            cw_box = max(4, min(max(4, rx2 - rx1), pw))
                            ch_box = max(4, min(max(4, ry2 - ry1), ph))
                            cx_box = max(px, min(rx1, px + pw - cw_box))
                            cy_box = max(py, min(ry1, py + ph - ch_box))

                            cbox_info = c_boxes_meta[ci] if ci < len(c_boxes_meta) else {}
                            child_cid = f"{cid}_c{ci + 1}"
                            child_cids.append(child_cid)
                            ws_components[child_cid] = {
                                "id": child_cid,
                                "number": str(ci + 1),
                                "label": str(cit.get("label") or f"Thành phần {ci + 1}"),
                                "parentId": cid,
                                "childrenIds": [],
                                "bounds": {"x": cx_box, "y": cy_box, "w": cw_box, "h": ch_box},
                                "style": {
                                    "pillCorner": cbox_info.get("pillCorner") or "top_left",
                                    "badgePosition": cbox_info.get("badgePosition") or "top_left",
                                    "badgePlacement": cbox_info.get("badgePlacement") or "inside",
                                },
                            }
                            child_spec_nodes.append(
                                {
                                    "id": child_cid,
                                    "label": str(cit.get("label") or f"Thành phần {ci + 1}"),
                                    "controlType": str(cit.get("controlType") or "Text"),
                                    "required": bool(cit.get("required", False)),
                                    "maxLength": cit.get("maxLength"),
                                    "editable": bool(cit.get("editable", False)),
                                    "description": str(cit.get("description") or ""),
                                    "childrenIds": [],
                                    "annotatedImages": [],
                                    "interactions": [],
                                    "apis": [],
                                }
                            )

                        if child_cids:
                            ws_components[cid]["childrenIds"] = child_cids
                            comp_img_name = f"comp_{child_rec['sliceSlug']}.png"
                            if Path(child_rec["annotatedPngPath"]).is_file():
                                shutil.copy2(child_rec["annotatedPngPath"], slice_dir / "annotated" / comp_img_name)
                                p_spec_node["annotatedImages"] = [f"annotated/{comp_img_name}"]
                            if Path(child_rec["rawPngPath"]).is_file():
                                shutil.copy2(child_rec["rawPngPath"], slice_dir / "raw" / comp_img_name)
                                p_spec_node["rawImage"] = f"raw/{comp_img_name}"
                            p_spec_node["controlType"] = "Component"
                            p_spec_node["childrenIds"] = child_cids
                            if child_rec.get("description"):
                                p_spec_node["description"] = child_rec["description"]
                            p_spec_node["interactions"] = child_rec.get("interactions") or []
                            p_spec_node["apis"] = []
                            if child_rec.get("changeSummary"):
                                p_spec_node["changeSummary"] = child_rec["changeSummary"]
                            slice_spec_nodes.append(p_spec_node)
                            slice_spec_nodes.extend(child_spec_nodes)
                        else:
                            slice_spec_nodes.append(p_spec_node)
                    else:
                        slice_spec_nodes.append(p_spec_node)

                ws_obj = {
                    "version": 1,
                    "workspaceId": slice_slug,
                    "revision": 1,
                    "readOnly": False,
                    "screen": {
                        "name": slice_title,
                        "description": sec_desc,
                    },
                    "image": {
                        "filename": "source.png",
                        "width": cw,
                        "height": ch,
                    },
                    "renderStyle": {
                        "strokeWidth": 2.0,
                        "badgeSize": "sm",
                        "defaultPosition": "top_left",
                        "badgePlacement": "inside",
                    },
                    "cutLines": [],
                    "rootComponents": root_comp_ids,
                    "components": ws_components,
                }
                (slice_dir / "workspace.json").write_text(
                    json.dumps(ws_obj, ensure_ascii=False, indent=2),
                    encoding="utf-8",
                )

                root_spec_node: dict[str, Any] = {
                    "id": "root",
                    "label": slice_title,
                    "controlType": "Screen" if is_screen else "Component",
                    "required": False,
                    "maxLength": None,
                    "editable": False,
                    "description": sec_desc,
                    "screenLocation": str(sec.get("screenLocation") or ""),
                    "childrenIds": root_comp_ids,
                    "rawImage": "raw/root.png",
                    "annotatedImages": ["annotated/root_1.png"],
                    "interactions": sec_interactions if slice_idx == 0 else [],
                    "apis": [],
                }
                if sec_change_summary:
                    root_spec_node["changeSummary"] = sec_change_summary
                slice_spec_obj: dict[str, Any] = {
                    "sectionPrefix": section_prefix,
                    "sectionTitle": section_title,
                    "moduleTitle": module_title,
                    "docMode": doc_mode,
                    "rootId": "root",
                    "nodes": [root_spec_node, *slice_spec_nodes],
                }
                (slice_dir / "spec.json").write_text(
                    json.dumps(slice_spec_obj, ensure_ascii=False, indent=2),
                    encoding="utf-8",
                )
                editable_items.append(
                    {
                        "slug": slice_slug,
                        "title": slice_title,
                        "sectionId": sec_id,
                        "isScreen": is_screen,
                        "width": cw,
                        "height": ch,
                        "boxCount": len(ws_components),
                        "annotatedName": fname,
                    }
                )
                if len(img_slices) == 1 and not is_screen:
                    section_records[sec_id] = {
                        "secId": sec_id,
                        "title": sec_title,
                        "isScreen": is_screen,
                        "description": sec_desc,
                        "changeSummary": sec_change_summary,
                        "interactions": sec_interactions,
                        "apis": sec_apis,
                        "sourcePath": slice_src_path,
                        "crop": sl["crop"],
                        "normItems": norm_items,
                        "sliceSlug": slice_slug,
                        "annotatedPngPath": out_png,
                        "rawPngPath": slice_dir / "source.png",
                        "boxesMeta": rec_boxes,
                    }

        processed_sections.append(
            {
                "id": sec_id,
                "title": sec_title,
                "isScreen": is_screen,
                "changeType": sec_change_type,
                "changeSummary": sec_change_summary,
                "description": sec_desc,
                "annotatedImages": annotated_files,
                "items": norm_items,
                "interactions": sec_interactions,
                "apis": sec_apis,
            }
        )
        budget_report.append(
            {
                "title": sec_title,
                "changeType": sec_change_type or ("new" if doc_mode == "full" else "modified"),
                "units": len(norm_items),
                "maxUnits": max_units,
                "dividersIncluded": sum(1 for x in norm_items if str(x.get("controlType", "")).lower() == "divider"),
                "notes": [*(sec.get("_hierarchyNotes") or []), *opt_notes],
            }
        )

    if not processed_sections:
        raise ValueError("Blueprint không có section nào để sinh TLGP.")

    # Remove redundant flat editable directories for sub-components already nested inside their parent screen
    if nested_section_ids:
        kept_editable_items: list[dict[str, Any]] = []
        for ei in editable_items:
            if ei.get("sectionId") in nested_section_ids:
                stale_dir = editable_root / str(ei.get("slug") or "")
                if stale_dir.is_dir() and stale_dir != editable_root:
                    shutil.rmtree(stale_dir, ignore_errors=True)
            else:
                kept_editable_items.append(ei)
        editable_items = kept_editable_items

    editable_index_path = editable_root / "editable_index.json"
    editable_index_path.write_text(
        json.dumps(
            {
                "version": 1,
                "moduleTitle": module_title,
                "sectionTitle": section_title,
                "sectionPrefix": section_prefix,
                "docMode": doc_mode,
                "items": editable_items,
            },
            ensure_ascii=False,
            indent=2,
        ),
        encoding="utf-8",
    )
    # Save spec.json compatible with tlgp_gdocs_push.py (multi-section bottom-up tree)
    spec_nodes: list[dict[str, Any]] = []
    # Map component section IDs so parent nodes can reference sub-components directly
    comp_ids = {s["id"] for s in processed_sections if not s["isScreen"]}
    screen_sec = next((s for s in processed_sections if s["isScreen"]), processed_sections[-1])

    # Build flat unique nodes list matching ScreenSpec tree for tlgp_gdocs_push.py
    def register_section_node(sec: dict[str, Any], node_id: str) -> None:
        child_ids: list[str] = []
        for idx, it in enumerate(sec["items"]):
            ref_sec_id = it.get("refSectionId")
            if ref_sec_id and ref_sec_id in comp_ids:
                child_ids.append(ref_sec_id)
            else:
                leaf_id = f"{node_id}_item_{idx + 1}"
                child_ids.append(leaf_id)
                spec_nodes.append(
                    {
                        "id": leaf_id,
                        "label": it["label"],
                        "controlType": it["controlType"],
                        "required": bool(it["required"]),
                        "maxLength": it.get("maxLength"),
                        "editable": bool(it["editable"]),
                        "description": it["description"],
                        "childrenIds": [],
                        "annotatedImages": [],
                        "interactions": [],
                        "apis": [],
                    }
                )
        node_obj: dict[str, Any] = {
            "id": node_id,
            "label": sec["title"],
            "controlType": "Screen" if node_id == "root" else "Component",
            "required": False,
            "maxLength": None,
            "editable": False,
            "description": sec["description"],
            "childrenIds": child_ids,
            "annotatedImages": sec["annotatedImages"],
            "interactions": sec["interactions"],
            "apis": [],
        }
        if sec.get("changeSummary"):
            node_obj["changeSummary"] = sec["changeSummary"]
        spec_nodes.append(node_obj)

    for sec in processed_sections:
        nid = "root" if sec is screen_sec else sec["id"]
        register_section_node(sec, nid)

    spec_obj: dict[str, Any] = {
        "sectionPrefix": section_prefix,
        "moduleTitle": module_title,
        "docMode": doc_mode,
        "rootId": "root",
        "nodes": spec_nodes,
    }
    if doc_mode == "upgrade":
        spec_obj["baseRef"] = base_ref
    spec_path = out_dir / "spec.json"
    spec_path.write_text(json.dumps(spec_obj, ensure_ascii=False, indent=2), encoding="utf-8")

    # Build Word (.docx) using python-docx (Times New Roman, dynamic sectionPrefix auto-numbering)
    docx_path = out_dir / f"{blueprint.get('outputName') or 'TLGP_Output'}.docx"
    _compile_docx(module_title, processed_sections, out_dir, docx_path, section_prefix=section_prefix)

    # Build Markdown preview
    md_path = out_dir / "TLGP_preview.md"
    _compile_markdown(
        module_title,
        processed_sections,
        budget_report,
        out_dir,
        md_path,
        doc_mode=doc_mode,
        base_ref=base_ref,
    )

    # Build 1-shot Contact Sheet (`_verify_grid.png`) outside `annotated/` so Agents can inspect
    # EVERY annotated image in a single vision read instead of 10-12 sequential read_file turns!
    grid_path = out_dir / "_verify_grid.png"
    has_grid = _build_verify_contact_sheet(processed_sections, out_dir, grid_path)

    return {
        "ok": True,
        "docMode": doc_mode,
        "outDir": str(out_dir),
        "specPath": str(spec_path),
        "docxPath": str(docx_path),
        "markdownPath": str(md_path),
        "verifyGridPath": str(grid_path) if has_grid else "",
        "editableDir": str(editable_root),
        "editableCount": len(editable_items),
        "budget": budget_report,
    }


def _build_verify_contact_sheet(
    processed_sections: list[dict[str, Any]],
    out_dir: Path,
    grid_path: Path,
) -> bool:
    """Assemble all rendered annotated PNGs into a single 2-column labeled contact sheet
    so Agents visually verify every component in 1 read instead of N sequential image reads."""
    entries: list[tuple[str, Path]] = []
    for sec in processed_sections:
        sec_title = str(sec.get("title") or sec.get("id") or "")
        unit_cnt = len(sec.get("items") or [])
        for rel_img in sec.get("annotatedImages") or []:
            abs_p = out_dir / rel_img
            if abs_p.is_file():
                entries.append((f"{abs_p.name} | {sec_title} ({unit_cnt}/20)", abs_p))
    if not entries:
        return False

    cols = 1 if len(entries) == 1 else 2
    tile_w = 780
    max_tile_img_h = 560
    header_h = 32
    pad = 14
    font = load_font(15)

    rendered_tiles: list[Image.Image] = []
    for caption, img_p in entries:
        with Image.open(img_p) as im:
            rgb = im.convert("RGB")
            iw, ih = rgb.size
            scale = min(tile_w / float(max(1, iw)), max_tile_img_h / float(max(1, ih)), 1.0)
            nw = max(1, int(round(iw * scale)))
            nh = max(1, int(round(ih * scale)))
            thumb = rgb.resize((nw, nh), Image.LANCZOS) if scale < 1.0 else rgb

        tile = Image.new("RGB", (tile_w, header_h + nh + 8), (255, 255, 255))
        tdraw = ImageDraw.Draw(tile)
        tdraw.rectangle([0, 0, tile_w, header_h], fill=(30, 41, 59))
        tdraw.text((10, header_h // 2), caption[:78], fill=(248, 250, 252), font=font, anchor="lm")
        offset_x = (tile_w - nw) // 2
        tile.paste(thumb, (offset_x, header_h + 4))
        tdraw.rectangle([0, 0, tile_w - 1, tile.height - 1], outline=(148, 163, 184), width=1)
        rendered_tiles.append(tile)

    rows = (len(rendered_tiles) + cols - 1) // cols
    row_heights: list[int] = []
    for r in range(rows):
        row_slice = rendered_tiles[r * cols : (r + 1) * cols]
        row_heights.append(max(t.height for t in row_slice))

    canvas_w = cols * tile_w + (cols + 1) * pad
    canvas_h = sum(row_heights) + (rows + 1) * pad
    sheet = Image.new("RGB", (canvas_w, canvas_h), (241, 245, 249))
    y = pad
    for r in range(rows):
        x = pad
        for c in range(cols):
            idx = r * cols + c
            if idx < len(rendered_tiles):
                sheet.paste(rendered_tiles[idx], (x, y))
            x += tile_w + pad
        y += row_heights[r] + pad

    sheet.save(str(grid_path), format="PNG", compress_level=3)
    return True


def _compile_docx(
    module_title: str,
    sections: list[dict[str, Any]],
    out_dir: Path,
    docx_path: Path,
    section_prefix: str = "1.4",
) -> None:
    import docx
    from docx.enum.table import WD_ALIGN_VERTICAL, WD_TABLE_ALIGNMENT
    from docx.enum.text import WD_ALIGN_PARAGRAPH
    from docx.oxml import OxmlElement, parse_xml
    from docx.oxml.ns import nsdecls, qn
    from docx.shared import Inches, Pt, RGBColor

    doc = docx.Document()
    for sec in doc.sections:
        sec.page_width = Inches(8.27)
        sec.page_height = Inches(11.69)
        sec.top_margin = Inches(0.8)
        sec.bottom_margin = Inches(0.8)
        sec.left_margin = Inches(0.8)
        sec.right_margin = Inches(0.8)

    normal = doc.styles["Normal"]
    normal.font.name = "Times New Roman"
    normal.font.size = Pt(12)
    normal.font.color.rgb = RGBColor(0, 0, 0)
    nrpr = normal.element.get_or_add_rPr()
    nrfonts = nrpr.find(qn("w:rFonts"))
    if nrfonts is None:
        nrfonts = OxmlElement("w:rFonts")
        nrpr.insert(0, nrfonts)
    for attr in ("w:ascii", "w:hAnsi", "w:cs", "w:eastAsia"):
        nrfonts.set(qn(attr), "Times New Roman")

    # Parse dynamic sectionPrefix (e.g., "1.4" -> [1, 4, 1, 1, 1], "2.3" -> [2, 3, 1, 1, 1])
    prefix_nums = [int(x) for x in re.findall(r"\d+", str(section_prefix or "")) if int(x) > 0]
    starts = [1, 4, 1, 1, 1]
    for i_p, val_p in enumerate(prefix_nums[:3]):
        starts[i_p] = val_p

    heading_num_id = 99
    numbering_el = doc.part.numbering_part._element
    abstract_xml = (
        f'<w:abstractNum {nsdecls("w")} w:abstractNumId="{heading_num_id}">'
        '<w:multiLevelType w:val="multilevel"/>'
        f'<w:lvl w:ilvl="0"><w:start w:val="{starts[0]}"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1"/><w:lvlJc w:val="left"/>'
        '<w:pPr><w:ind w:left="432" w:hanging="432"/></w:pPr></w:lvl>'
        f'<w:lvl w:ilvl="1"><w:start w:val="{starts[1]}"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2"/><w:lvlJc w:val="left"/>'
        '<w:pPr><w:ind w:left="576" w:hanging="576"/></w:pPr></w:lvl>'
        f'<w:lvl w:ilvl="2"><w:start w:val="{starts[2]}"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2.%3"/><w:lvlJc w:val="left"/>'
        '<w:pPr><w:ind w:left="720" w:hanging="720"/></w:pPr></w:lvl>'
        '<w:lvl w:ilvl="3"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2.%3.%4"/><w:lvlJc w:val="left"/>'
        '<w:pPr><w:ind w:left="864" w:hanging="864"/></w:pPr></w:lvl>'
        '<w:lvl w:ilvl="4"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2.%3.%4.%5"/><w:lvlJc w:val="left"/>'
        '<w:pPr><w:ind w:left="0" w:firstLine="0"/></w:pPr></w:lvl>'
        "</w:abstractNum>"
    )
    num_xml = (
        f'<w:num {nsdecls("w")} w:numId="{heading_num_id}">'
        f'<w:abstractNumId w:val="{heading_num_id}"/>'
        "</w:num>"
    )
    first_num = numbering_el.find(qn("w:num"))
    if first_num is not None:
        first_num.addprevious(parse_xml(abstract_xml))
    else:
        numbering_el.append(parse_xml(abstract_xml))
    numbering_el.append(parse_xml(num_xml))

    def add_heading_clean(text: str, level: int, pt_size: float) -> None:
        p = doc.add_heading(level=level)
        p.paragraph_format.space_before = Pt(10 if level <= 4 else 6)
        p.paragraph_format.space_after = Pt(4)
        p.paragraph_format.keep_with_next = True
        ilvl = max(0, min(4, level - 1))
        num_pr = parse_xml(
            f'<w:numPr {nsdecls("w")}>'
            f'<w:ilvl w:val="{ilvl}"/>'
            f'<w:numId w:val="{heading_num_id}"/>'
            "</w:numPr>"
        )
        p._p.get_or_add_pPr().append(num_pr)
        r = p.add_run(text)
        r.font.name = "Times New Roman"
        r.font.size = Pt(pt_size)
        r.font.bold = True
        r.font.color.rgb = RGBColor(0, 0, 0)

    def style_table_borders(table: Any) -> None:
        tbl_pr = table._tbl.tblPr
        borders = parse_xml(
            f'<w:tblBorders {nsdecls("w")}>'
            '<w:top w:val="single" w:sz="4" w:space="0" w:color="7F7F7F"/>'
            '<w:left w:val="single" w:sz="4" w:space="0" w:color="7F7F7F"/>'
            '<w:bottom w:val="single" w:sz="4" w:space="0" w:color="7F7F7F"/>'
            '<w:right w:val="single" w:sz="4" w:space="0" w:color="7F7F7F"/>'
            '<w:insideH w:val="single" w:sz="4" w:space="0" w:color="7F7F7F"/>'
            '<w:insideV w:val="single" w:sz="4" w:space="0" w:color="7F7F7F"/>'
            "</w:tblBorders>"
        )
        tbl_pr.append(borders)

    def set_cell(cell: Any, text: str, bold: bool = False, center: bool = False, shade: str | None = None) -> None:
        cell.text = ""
        cell.vertical_alignment = WD_ALIGN_VERTICAL.CENTER
        p = cell.paragraphs[0]
        p.paragraph_format.space_before = Pt(2)
        p.paragraph_format.space_after = Pt(2)
        if center:
            p.alignment = WD_ALIGN_PARAGRAPH.CENTER
        r = p.add_run(text)
        r.font.name = "Times New Roman"
        r.font.size = Pt(11)
        r.font.bold = bold
        r.font.color.rgb = RGBColor(0, 0, 0)
        if shade:
            shd = parse_xml(f'<w:shd {nsdecls("w")} w:fill="{shade}"/>')
            cell._tc.get_or_add_tcPr().append(shd)

    add_heading_clean(module_title, level=3, pt_size=15)

    ui_headers = ["STT", "Tên", "Loại Control", "Bắt buộc", "Độ dài tối đa", "Chỉnh sửa", "Mô tả"]
    ui_widths = [Inches(0.45), Inches(1.35), Inches(0.85), Inches(0.65), Inches(0.75), Inches(0.65), Inches(1.97)]
    inter_headers = ["Hành động của tác nhân", "Phản ứng của hệ thống"]
    inter_widths = [Inches(2.5), Inches(4.17)]

    def add_labeled_para(label_txt: str, val_txt: str) -> None:
        p = doc.add_paragraph()
        p.paragraph_format.space_before = Pt(2)
        p.paragraph_format.space_after = Pt(4)
        rl = p.add_run(label_txt)
        rl.font.name = "Times New Roman"
        rl.font.size = Pt(12)
        rl.font.bold = True
        rv = p.add_run(val_txt)
        rv.font.name = "Times New Roman"
        rv.font.size = Pt(12)

    for sec in sections:
        add_heading_clean(sec["title"], level=4, pt_size=14)

        add_heading_clean("Thông tin chung về chức năng", level=5, pt_size=13)
        add_labeled_para("Vai trò nghiệp vụ: ", sec["description"])
        if sec.get("changeSummary"):
            add_labeled_para("Phạm vi nâng cấp: ", sec["changeSummary"])

        add_heading_clean("Mô tả các thành phần trên màn hình", level=5, pt_size=13)
        for rel_img in sec["annotatedImages"]:
            img_abs = out_dir / rel_img
            if img_abs.is_file():
                im = Image.open(img_abs)
                iw, ih = im.size
                max_w_in = 6.5
                max_h_in = 8.2
                aspect = ih / float(max(1, iw))
                target_w = min(max_w_in, max_h_in / max(0.01, aspect))
                p_img = doc.add_paragraph()
                p_img.alignment = WD_ALIGN_PARAGRAPH.CENTER
                p_img.paragraph_format.space_before = Pt(4)
                p_img.paragraph_format.space_after = Pt(6)
                p_img.add_run().add_picture(str(img_abs), width=Inches(target_w))

        items = sec["items"]
        tbl = doc.add_table(rows=1 + len(items), cols=7)
        tbl.alignment = WD_TABLE_ALIGNMENT.CENTER
        tbl.autofit = False
        style_table_borders(tbl)
        for c, h in enumerate(ui_headers):
            tbl.cell(0, c).width = ui_widths[c]
            set_cell(tbl.cell(0, c), h, bold=True, center=True, shade="F2F2F2")
        for r_idx, it in enumerate(items):
            vals = [
                str(r_idx + 1),
                str(it["label"]),
                str(it["controlType"]),
                "Có" if it["required"] else "Không",
                "" if it.get("maxLength") is None else str(it["maxLength"]),
                "Có" if it["editable"] else "Không",
                str(it["description"]),
            ]
            for c, val in enumerate(vals):
                tbl.cell(r_idx + 1, c).width = ui_widths[c]
                set_cell(tbl.cell(r_idx + 1, c), val, center=(c in (0, 3, 4, 5)))

        add_heading_clean("Xử lý luồng sự kiện tương tác", level=5, pt_size=13)
        inters = sec["interactions"]
        if inters:
            itbl = doc.add_table(rows=1 + len(inters), cols=2)
            itbl.alignment = WD_TABLE_ALIGNMENT.CENTER
            itbl.autofit = False
            style_table_borders(itbl)
            for c, h in enumerate(inter_headers):
                itbl.cell(0, c).width = inter_widths[c]
                set_cell(itbl.cell(0, c), h, bold=True, center=True, shade="F2F2F2")
            for r_idx, it in enumerate(inters):
                itbl.cell(r_idx + 1, 0).width = inter_widths[0]
                itbl.cell(r_idx + 1, 1).width = inter_widths[1]
                set_cell(itbl.cell(r_idx + 1, 0), str(it.get("action") or ""))
                set_cell(itbl.cell(r_idx + 1, 1), str(it.get("reaction") or ""))

    doc.save(str(docx_path))


def _compile_markdown(
    module_title: str,
    sections: list[dict[str, Any]],
    budget_report: list[dict[str, Any]],
    out_dir: Path,
    md_path: Path,
    doc_mode: str = "full",
    base_ref: str = "master",
) -> None:
    lines: list[str] = [f"# {module_title}", ""]
    if doc_mode == "upgrade":
        lines.append(f"> **Chế độ:** TLGP Nâng cấp (chỉ bao gồm phần thêm mới & thay đổi so với nhánh `{base_ref}` — bỏ qua toàn bộ thành phần cũ không đổi).")
        lines.append("")
    lines.append("## Tóm tắt phân bổ đơn vị (Quy tắc tối đa hóa ≤ 20 đơn vị/Component)")
    lines.append("")
    lines.append("| Component / Màn hình | Phân loại | Số đơn vị | Divider | Ghi chú tối ưu |")
    lines.append("|---|---|---:|---:|---|")
    for b in budget_report:
        note_s = "; ".join(b["notes"]) if b["notes"] else "Đạt chuẩn ≤ 20"
        ct_label = "Thêm mới" if b.get("changeType") == "new" else "Nâng cấp (Delta)"
        lines.append(
            f"| {b['title']} | {ct_label} | **{b['units']}/{b['maxUnits']}** | {b['dividersIncluded']} | {note_s} |"
        )
    lines.append("")

    for sec in sections:
        lines.append(f"## {sec['title']}")
        lines.append("### Thông tin chung về chức năng")
        lines.append(f"**Vai trò nghiệp vụ:** {sec['description']}")
        if sec.get("changeSummary"):
            lines.append(f"**Phạm vi nâng cấp:** {sec['changeSummary']}")
        lines.append("")
        lines.append("### Mô tả các thành phần trên màn hình")
        for rel_img in sec["annotatedImages"]:
            abs_img = (out_dir / rel_img).resolve()
            lines.append(f"![{sec['title']}]({abs_img})")
        lines.append("")
        lines.append("| STT | Tên | Loại Control | Bắt buộc | Độ dài tối đa | Chỉnh sửa | Mô tả |")
        lines.append("|---:|---|---|:---:|:---:|:---:|---|")
        for idx, it in enumerate(sec["items"]):
            req = "Có" if it["required"] else "Không"
            edt = "Có" if it["editable"] else "Không"
            ml = "" if it.get("maxLength") is None else str(it["maxLength"])
            desc = str(it["description"]).replace("|", "\\|")
            lines.append(f"| {idx + 1} | {it['label']} | {it['controlType']} | {req} | {ml} | {edt} | {desc} |")
        lines.append("")
        lines.append("### Xử lý luồng sự kiện tương tác")
        lines.append("| Hành động của tác nhân | Phản ứng của hệ thống |")
        lines.append("|---|---|")
        for it in sec["interactions"]:
            a = str(it.get("action") or "").replace("|", "\\|")
            r = str(it.get("reaction") or "").replace("|", "\\|")
            lines.append(f"| {a} | {r} |")
        lines.append("")

    md_path.write_text("\n".join(lines), encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(
        description="One-shot Viettel OA TLGP generator (optional live Chrome capture -> annotated PNGs + DOCX + spec.json -> optional Google Docs push)"
    )
    parser.add_argument("--blueprint", required=True, help="Path to blueprint JSON")
    parser.add_argument("--out-dir", required=True, help="Output directory")
    parser.add_argument("--capture-plan", default="", help="Optional capture_plan.json to run tlgp_live_capture.mjs first")
    parser.add_argument("--rects-file", default="", help="Optional pre-captured captured_dom_rects.json for rectRef binding")
    parser.add_argument("--git-delta-repo", default="", help="Optional git repo root to run tlgp_git_delta.py before generating")
    parser.add_argument("--git-delta-base", default="master", help="Base ref for git delta (default: master)")
    parser.add_argument("--git-delta-target", default="HEAD", help="Target branch for git delta (default: HEAD)")
    parser.add_argument("--git-delta-scope", default="", help="Optional relative feature path scope for git delta")
    parser.add_argument("--gdocs-id", default="", help="Optional Google Doc ID to push spec.json immediately after generation")
    parser.add_argument(
        "--gdocs-mode",
        default="upsert_module",
        choices=["upsert_module", "replace_section", "append_section", "append"],
    )
    parser.add_argument("--gdocs-tab", default="")
    parser.add_argument("--create-backup", action="store_true", help="Create Drive backup copy before pushing to Google Docs")
    parser.add_argument("--number-headings", default="false", help="Hardcode section numbers on pushed Google Docs headings (true|false)")
    parser.add_argument("--doc-mode", default="", help="Mode picked in Kounter (upgrade|full); overrides blueprint docMode")
    args = parser.parse_args()

    out_dir = Path(args.out_dir).resolve()
    scripts_dir = Path(__file__).resolve().parent
    captured_rects: dict[str, Any] | None = None
    delta_meta: dict[str, Any] | None = None

    if args.git_delta_repo:
        delta_script = scripts_dir / "tlgp_git_delta.py"
        delta_json = out_dir / "delta_report.json"
        delta_md = out_dir / "delta_summary.md"
        d_cmd = [
            sys.executable,
            str(delta_script),
            "--repo",
            str(Path(args.git_delta_repo).resolve()),
            "--base",
            args.git_delta_base,
            "--target",
            args.git_delta_target or "HEAD",
            "--out",
            str(delta_json),
            "--summary-md",
            str(delta_md),
        ]
        if args.git_delta_scope:
            d_cmd.extend(["--scope", args.git_delta_scope])
        subprocess.run(d_cmd, check=True, stdout=subprocess.DEVNULL)
        delta_meta = {
            "reportPath": str(delta_json),
            "summaryPath": str(delta_md),
            "summary": json.loads(delta_json.read_text(encoding="utf-8")).get("summary", {}),
        }

    if args.capture_plan:
        node_bin = shutil.which("node")
        if not node_bin:
            nvm_dir = Path.home() / ".nvm" / "versions" / "node"
            if nvm_dir.is_dir():
                vers = sorted(nvm_dir.iterdir(), reverse=True)
                for v in vers:
                    cand = v / "bin" / "node"
                    if cand.is_file():
                        node_bin = str(cand)
                        break
        if not node_bin:
            for cand in ("/opt/homebrew/bin/node", "/usr/local/bin/node"):
                if Path(cand).is_file():
                    node_bin = cand
                    break
        if not node_bin:
            raise RuntimeError("Không tìm thấy `node` trong PATH/nvm/homebrew để chạy tlgp_live_capture.mjs.")
        cap_script = scripts_dir / "tlgp_live_capture.mjs"
        raw_dir = out_dir / "raw"
        subprocess.run(
            [node_bin, str(cap_script), "--plan", str(Path(args.capture_plan).resolve()), "--out-dir", str(raw_dir)],
            check=True,
        )
        rects_path = raw_dir / "captured_dom_rects.json"
        if rects_path.is_file():
            captured_rects = json.loads(rects_path.read_text(encoding="utf-8"))
    elif args.rects_file:
        captured_rects = json.loads(Path(args.rects_file).resolve().read_text(encoding="utf-8"))

    bp = json.loads(Path(args.blueprint).read_text(encoding="utf-8"))
    # User-selected mode wins over the AI-written blueprint; a git-delta run is always an upgrade.
    forced_mode = (args.doc_mode or "").strip().lower()
    if forced_mode in ("upgrade", "full"):
        bp["docMode"] = forced_mode
    elif args.git_delta_repo:
        bp["docMode"] = "upgrade"
    res = build_tlgp_outputs(bp, out_dir, captured_rects=captured_rects)
    if delta_meta:
        res["gitDelta"] = delta_meta

    if args.gdocs_id:
        push_script = scripts_dir / "tlgp_gdocs_push.py"
        cmd = [
            sys.executable,
            str(push_script),
            "--doc-id",
            args.gdocs_id,
            "--mode",
            args.gdocs_mode,
            "--section-prefix",
            str(bp.get("sectionPrefix") or "1.4"),
            "--section-title",
            str(bp.get("sectionTitle") or ""),
            "--module-title",
            str(bp.get("moduleTitle") or ""),
            "--specs",
            res["specPath"],
        ]
        if args.gdocs_tab:
            cmd.extend(["--tab", args.gdocs_tab])
        if args.create_backup:
            cmd.append("--create-backup")
        num_h = str(args.number_headings or "false").strip().lower() == "true"
        cmd.extend(["--number-headings", "true" if num_h else "false"])
        push_proc = subprocess.run(cmd, capture_output=True, text=True, check=True)
        res["gdocsPush"] = json.loads(push_proc.stdout)

    print(json.dumps(res, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
