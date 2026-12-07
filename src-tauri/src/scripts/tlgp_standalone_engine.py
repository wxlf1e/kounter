#!/usr/bin/env python3
"""Standalone TLGP Engine (Zero external ~/tlgp-tools dependency).

Requires ONLY standard third-party packages:
  - Pillow (`PIL`) for `scaffold` (red-box + pill-badge rendering, cropping, spec scaffolding)
  - python-docx (`docx`) + Pillow for `compile` (Viettel OA TLGP 2 `.docx` generation)

Subcommands:
  scaffold <ws_path> <img_path> <export_dir> <section_prefix> <section_title> <module_title> <screen_location>
  compile  <out_docx_path> <spec1.json> [spec2.json ...]
"""

from __future__ import annotations

import json
import os
import re
import shutil
import sys
from pathlib import Path
from typing import Any

MAX_UNITS_WARN = 20

# ==============================================================================
# 1. Reading-Order XY-Cut Tree Recalculation (1:1 port of src/lib/tlgpOrdering.ts)
# ==============================================================================


def _get_max_gap(objs: list[dict[str, Any]], axis: str) -> tuple[float, float] | None:
    if len(objs) <= 1:
        return None
    intervals: list[tuple[float, float, dict[str, Any]]] = []
    for o in objs:
        b = o["bounds"]
        if axis == "x":
            left, right = float(b["x"]), float(b["x"] + b["w"])
            tol = min(2.0, float(int((right - left) // 4)))
            intervals.append((left + tol, right - tol, o))
        else:
            top, bottom = float(b["y"]), float(b["y"] + b["h"])
            tol = min(2.0, float(int((bottom - top) // 4)))
            intervals.append((top + tol, bottom - tol, o))
    intervals.sort(key=lambda it: it[0])

    merged: list[list[Any]] = []
    for start, end, obj in intervals:
        if not merged:
            merged.append([start, end, [obj]])
        else:
            prev = merged[-1]
            if start <= prev[1]:
                prev[1] = max(prev[1], end)
                prev[2].append(obj)
            else:
                merged.append([start, end, [obj]])

    if len(merged) <= 1:
        return None

    max_gap_width = -1.0
    cut_coord = 0.0
    for i in range(len(merged) - 1):
        gw = merged[i + 1][0] - merged[i][1]
        if gw > max_gap_width:
            max_gap_width = gw
            cut_coord = (merged[i][1] + merged[i + 1][0]) / 2.0
    return (max_gap_width, cut_coord)


def _compare_fallback_key(objs: list[dict[str, Any]]) -> list[dict[str, Any]]:
    from functools import cmp_to_key

    def cmp(a: dict[str, Any], b: dict[str, Any]) -> int:
        ba, bb = a["bounds"], b["bounds"]
        al, ar, at, ab = ba["x"], ba["x"] + ba["w"], ba["y"], ba["y"] + ba["h"]
        bl, br, bt, bbot = bb["x"], bb["x"] + bb["w"], bb["y"], bb["y"] + bb["h"]
        a_contains_b = al <= bl and ar >= br and at <= bt and ab >= bbot
        b_contains_a = bl <= al and br >= ar and bt <= at and bbot >= ab
        if a_contains_b and not b_contains_a:
            return -1
        if b_contains_a and not a_contains_b:
            return 1
        cy_a = (at + ab) / 2.0
        cy_b = (bt + bbot) / 2.0
        h_limit = min(10.0, ba["h"] / 4.0, bb["h"] / 4.0)
        if abs(cy_a - cy_b) < h_limit:
            cx_a = (al + ar) / 2.0
            cx_b = (bl + br) / 2.0
            if cx_a < cx_b:
                return -1
            if cx_a > cx_b:
                return 1
            return 0
        if cy_a < cy_b:
            return -1
        if cy_a > cy_b:
            return 1
        return 0

    return sorted(objs, key=cmp_to_key(cmp))


def sort_components_reading_order(components: list[dict[str, Any]]) -> list[dict[str, Any]]:
    if len(components) <= 1:
        return list(components)
    x_gap = _get_max_gap(components, "x")
    y_gap = _get_max_gap(components, "y")
    x_w = x_gap[0] if x_gap else -1.0
    y_w = y_gap[0] if y_gap else -1.0

    if x_w <= 0 and y_w <= 0:
        return _compare_fallback_key(components)

    if x_w > y_w and x_gap is not None:
        cut = x_gap[1]
        left_g = [o for o in components if o["bounds"]["x"] + o["bounds"]["w"] / 2.0 < cut]
        right_g = [o for o in components if o["bounds"]["x"] + o["bounds"]["w"] / 2.0 >= cut]
        if not left_g or not right_g:
            return _compare_fallback_key(components)
        return sort_components_reading_order(left_g) + sort_components_reading_order(right_g)

    if y_gap is not None:
        cut = y_gap[1]
        top_g = [o for o in components if o["bounds"]["y"] + o["bounds"]["h"] / 2.0 < cut]
        bot_g = [o for o in components if o["bounds"]["y"] + o["bounds"]["h"] / 2.0 >= cut]
        if not top_g or not bot_g:
            return _compare_fallback_key(components)
        return sort_components_reading_order(top_g) + sort_components_reading_order(bot_g)

    return _compare_fallback_key(components)


def recalculate_workspace_tree(ws: dict[str, Any]) -> None:
    comps: dict[str, dict[str, Any]] = ws.get("components") or {}

    def sort_children(parent_id: str) -> None:
        parent = comps.get(parent_id)
        if not parent:
            return
        kids = [comps[cid] for cid in (parent.get("childrenIds") or []) if cid in comps]
        ordered = sort_components_reading_order(kids)
        parent["childrenIds"] = [c["id"] for c in ordered]
        for idx, c in enumerate(ordered):
            c["number"] = str(idx + 1)
            c["parentId"] = parent_id
            sort_children(c["id"])

    roots = [comps[rid] for rid in (ws.get("rootComponents") or []) if rid in comps]
    ordered_roots = sort_components_reading_order(roots)
    ws["rootComponents"] = [r["id"] for r in ordered_roots]
    for idx, r in enumerate(ordered_roots):
        r["number"] = str(idx + 1)
        r["parentId"] = None
        sort_children(r["id"])


# ==============================================================================
# 2. Standalone Red-Box + Pill-Badge Renderer (Pillow only)
# ==============================================================================


def _load_bold_font(size_px: int):
    from PIL import ImageFont

    candidates = [
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
        "/Library/Fonts/Arial Bold.ttf",
        "/System/Library/Fonts/SFNS.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
    ]
    for fp in candidates:
        if os.path.isfile(fp):
            try:
                return ImageFont.truetype(fp, size=max(9, int(size_px)))
            except Exception:
                continue
    try:
        return ImageFont.load_default(size=max(9, int(size_px)))
    except TypeError:
        return ImageFont.load_default()


def _compute_badge_xy(
    bx1: float,
    by1: float,
    bx2: float,
    by2: float,
    pw: float,
    ph: float,
    pos: str,
    place: str,
    max_w: float,
    max_h: float,
) -> tuple[float, float]:
    bw = bx2 - bx1
    bh = by2 - by1
    gap = 2.0

    if pos in ("top_center", "bottom_center"):
        px = bx1 + (bw - pw) / 2.0
    elif pos in ("top_right", "middle_right", "bottom_right"):
        if place == "outside":
            px = bx2 + gap if pos == "middle_right" else bx2 - pw
        elif place == "inside":
            px = bx2 - pw - 1.0
        else:
            px = bx2 - pw / 2.0
    else:
        if place == "outside":
            px = bx1 - pw - gap if pos == "middle_left" else bx1
        elif place == "inside":
            px = bx1 + 1.0
        else:
            px = bx1 - pw / 2.0

    if pos in ("middle_left", "middle_right"):
        py = by1 + (bh - ph) / 2.0
    elif pos in ("bottom_left", "bottom_center", "bottom_right"):
        if place == "outside":
            py = by2 + gap
        elif place == "inside":
            py = by2 - ph - 1.0
        else:
            py = by2 - ph / 2.0
    else:
        if place == "outside":
            py = by1 - ph - gap
        elif place == "inside":
            py = by1 + 1.0
        else:
            py = by1 - ph / 2.0

    px = max(1.0, min(px, max(1.0, max_w - pw - 1.0)))
    py = max(1.0, min(py, max(1.0, max_h - ph - 1.0)))
    return px, py


def _rects_overlap(a: tuple[float, float, float, float], b: tuple[float, float, float, float], pad: float = 1.0) -> bool:
    return not (a[2] + pad <= b[0] or b[2] + pad <= a[0] or a[3] + pad <= b[1] or b[3] + pad <= a[1])


def _paint_annotations(
    base_img: Any,
    children: list[dict[str, Any]],
    offset_x: int,
    offset_y: int,
    full_img_width: int,
    render_style: dict[str, Any],
    custom_styles: dict[str, dict[str, Any]],
) -> Any:
    from PIL import ImageDraw

    img = base_img.convert("RGB").copy()
    if not children:
        return img

    draw = ImageDraw.Draw(img)
    size_font_map = {"xs": 10, "sm": 12, "md": 15}
    base_font_px = size_font_map.get(str(render_style.get("badgeSize") or "sm"), 12)
    stroke_setting = max(0.75, min(4.0, float(render_style.get("strokeWidth") or 1.0)))
    default_pos = str(render_style.get("defaultPosition") or "top_left")
    default_place = str(render_style.get("badgePlacement") or "edge")

    eff_scale = max(0.85, min(2.2, max(img.width, full_img_width * 0.5) / 1100.0))
    font_size = max(9, round(base_font_px * eff_scale))
    font = _load_bold_font(font_size)
    box_border_w = max(1, round(stroke_setting * eff_scale))
    pill_outline_w = max(1, round(1.0 * eff_scale))

    # Pass 1: Draw ALL red bounding boxes first so pill badges are never obscured by neighbor borders.
    box_coords: list[tuple[dict[str, Any], float, float, float, float]] = []
    for comp in children:
        b = comp["bounds"]
        bx1 = max(0.0, float(b["x"] - offset_x))
        by1 = max(0.0, float(b["y"] - offset_y))
        bx2 = min(float(img.width - 1), float(b["x"] + b["w"] - offset_x))
        by2 = min(float(img.height - 1), float(b["y"] + b["h"] - offset_y))
        if bx2 <= bx1:
            bx2 = min(float(img.width - 1), bx1 + 2.0)
        if by2 <= by1:
            by2 = min(float(img.height - 1), by1 + 2.0)
        draw.rectangle([bx1, by1, bx2, by2], outline=(239, 68, 68), width=box_border_w)
        box_coords.append((comp, bx1, by1, bx2, by2))

    # Pass 2: Draw numbered pill badges with gentle collision avoidance.
    placed_badges: list[tuple[float, float, float, float]] = []
    fallback_positions = [
        "top_left",
        "top_right",
        "bottom_left",
        "bottom_right",
        "top_center",
        "bottom_center",
        "middle_left",
        "middle_right",
    ]
    for comp, bx1, by1, bx2, by2 in box_coords:
        cid = str(comp["id"])
        cst = custom_styles.get(cid) or {}
        raw_bp = cst.get("badgePosition")
        raw_pc = cst.get("pillCorner")
        if raw_bp:
            pref_pos = str(raw_bp)
        elif raw_pc and raw_pc != "top_left":
            pref_pos = str(raw_pc)
        else:
            pref_pos = default_pos
        pref_place = str(cst.get("badgePlacement") or default_place)

        num_str = str(comp.get("number") or "1")
        tb = draw.textbbox((0, 0), num_str, font=font)
        tw = max(4, tb[2] - tb[0])
        th = max(6, tb[3] - tb[1])
        pad_x = max(4, round(font_size * 0.42))
        pad_y = max(3, round(font_size * 0.28))
        pill_h = max(12, th + pad_y * 2)
        pill_w = max(pill_h, tw + pad_x * 2)

        px1, py1 = _compute_badge_xy(bx1, by1, bx2, by2, pill_w, pill_h, pref_pos, pref_place, img.width, img.height)
        chosen = (px1, py1, px1 + pill_w, py1 + pill_h)
        if any(_rects_overlap(chosen, pb) for pb in placed_badges):
            for alt_pos in fallback_positions:
                if alt_pos == pref_pos:
                    continue
                ax, ay = _compute_badge_xy(bx1, by1, bx2, by2, pill_w, pill_h, alt_pos, pref_place, img.width, img.height)
                cand = (ax, ay, ax + pill_w, ay + pill_h)
                if not any(_rects_overlap(cand, pb) for pb in placed_badges):
                    chosen = cand
                    break

        placed_badges.append(chosen)
        px1, py1, px2, py2 = chosen
        radius = max(3, int(round(pill_h / 2.0)))
        draw.rounded_rectangle(
            [px1, py1, px2, py2],
            radius=radius,
            fill=(255, 255, 255),
            outline=(220, 38, 38),
            width=pill_outline_w,
        )
        draw.text(
            (px1 + pill_w / 2.0, py1 + pill_h / 2.0),
            num_str,
            fill=(220, 38, 38),
            font=font,
            anchor="mm",
        )

    return img


def _slugify(text: str, fallback: str = "comp") -> str:
    s = re.sub(r"[^a-zA-Z0-9]+", "_", (text or "").strip().lower()).strip("_")
    return s[:36] if s else fallback


def cmd_scaffold(argv: list[str]) -> int:
    from PIL import Image

    if len(argv) < 7:
        print("Usage: scaffold <ws_path> <img_path> <export_dir> <section_prefix> <section_title> <module_title> <screen_location>", file=sys.stderr)
        return 2

    ws_path = Path(argv[0])
    img_path = Path(argv[1])
    export_dir = Path(argv[2])
    section_prefix = (argv[3] or "1.4").strip() or "1.4"
    section_title = (argv[4] or "").strip()
    module_title = (argv[5] or "").strip()
    screen_location = (argv[6] or "").strip()

    raw_ws = json.loads(ws_path.read_text(encoding="utf-8"))
    render_style = raw_ws.get("renderStyle") or {
        "strokeWidth": 1.0,
        "badgeSize": "sm",
        "defaultPosition": "top_left",
        "badgePlacement": "edge",
    }

    src_im = Image.open(img_path).convert("RGB")
    img_w, img_h = src_im.size
    raw_ws.setdefault("image", {})
    raw_ws["image"]["width"] = img_w
    raw_ws["image"]["height"] = img_h

    comps: dict[str, dict[str, Any]] = raw_ws.get("components") or {}
    valid_corners = {"top_left", "top_right", "bottom_left", "bottom_right"}
    custom_styles: dict[str, dict[str, Any]] = {}
    for cid, c in comps.items():
        st = dict(c.get("style") or {})
        custom_styles[cid] = st
        pc = st.get("pillCorner") or "top_left"
        if pc not in valid_corners:
            pc = "top_left"
        st["pillCorner"] = pc
        c["style"] = st

    def clamp_box(b: dict[str, Any], px: int, py: int, pw: int, ph: int) -> dict[str, int]:
        eff_pw = max(4, pw)
        eff_ph = max(4, ph)
        w = max(4, min(int(round(float(b.get("w", 24)))), eff_pw))
        h = max(4, min(int(round(float(b.get("h", 24)))), eff_ph))
        x = max(px, min(int(round(float(b.get("x", px)))), px + eff_pw - w))
        y = max(py, min(int(round(float(b.get("y", py)))), py + eff_ph - h))
        return {"x": x, "y": y, "w": w, "h": h}

    def clamp_subtree(cid: str, px: int, py: int, pw: int, ph: int, seen: set[str]) -> None:
        if cid in seen or cid not in comps:
            return
        seen.add(cid)
        c = comps[cid]
        c["id"] = cid
        cb = clamp_box(c.get("bounds") or {}, px, py, pw, ph)
        c["bounds"] = cb
        valid_kids = [k for k in (c.get("childrenIds") or []) if k in comps and k not in seen]
        c["childrenIds"] = valid_kids
        for kid in valid_kids:
            comps[kid]["parentId"] = cid
            clamp_subtree(kid, cb["x"], cb["y"], cb["w"], cb["h"], seen)

    seen_ids: set[str] = set()
    valid_roots = [r for r in (raw_ws.get("rootComponents") or []) if r in comps]
    raw_ws["rootComponents"] = valid_roots
    for rid in valid_roots:
        comps[rid]["parentId"] = None
        clamp_subtree(rid, 0, 0, img_w, img_h, seen_ids)

    for orphan in list(comps.keys()):
        if orphan not in seen_ids:
            del comps[orphan]

    raw_ws["cutLines"] = sorted(
        {
            max(1, min(int(round(float(y))), img_h - 1))
            for y in (raw_ws.get("cutLines") or [])
            if 1 <= int(round(float(y))) < img_h
        }
    )

    recalculate_workspace_tree(raw_ws)
    raw_ws["renderStyle"] = render_style
    ws_path.write_text(json.dumps(raw_ws, indent=2, ensure_ascii=False), encoding="utf-8")

    # Clean & recreate annotated/ and raw/
    ann_dir = export_dir / "annotated"
    raw_dir = export_dir / "raw"
    for d in (ann_dir, raw_dir):
        if d.exists():
            shutil.rmtree(d)
        d.mkdir(parents=True, exist_ok=True)

    root_objs = [comps[rid] for rid in raw_ws["rootComponents"] if rid in comps]
    cut_lines: list[int] = raw_ws["cutLines"]

    # Export raw root
    src_im.save(str(raw_dir / "root.png"), format="PNG", optimize=True)

    # Export annotated root (full or sliced along cutLines without dropping any box)
    root_annotated_rels: list[str] = []
    if not cut_lines:
        ann_im = _paint_annotations(src_im, root_objs, 0, 0, img_w, render_style, custom_styles)
        ann_im.save(str(ann_dir / "root_1.png"), format="PNG", optimize=True)
        root_annotated_rels.append("annotated/root_1.png")
    else:
        ys = [0, *cut_lines, img_h]
        # Assign each root box to the strip containing its vertical midpoint (never dropped)
        strip_boxes: list[list[dict[str, Any]]] = [[] for _ in range(len(ys) - 1)]
        for obj in root_objs:
            b = obj["bounds"]
            cy = b["y"] + b["h"] / 2.0
            assigned = len(strip_boxes) - 1
            for si in range(len(ys) - 1):
                if ys[si] <= cy < ys[si + 1]:
                    assigned = si
                    break
            strip_boxes[assigned].append(obj)

        for si in range(len(ys) - 1):
            y1, y2 = ys[si], ys[si + 1]
            if y2 <= y1:
                continue
            slice_im = src_im.crop((0, y1, img_w, y2))
            fname = f"root_{si + 1}.png"
            ann_slice = _paint_annotations(slice_im, strip_boxes[si], 0, y1, img_w, render_style, custom_styles)
            ann_slice.save(str(ann_dir / fname), format="PNG", optimize=True)
            root_annotated_rels.append(f"annotated/{fname}")

    # Export every component that has children (sub-components)
    comp_raw_map: dict[str, str] = {}
    comp_ann_map: dict[str, list[str]] = {}
    pad = 12
    for cid, c in comps.items():
        kids = [comps[k] for k in (c.get("childrenIds") or []) if k in comps]
        if not kids:
            continue
        b = c["bounds"]
        cx1 = max(0, int(b["x"]) - pad)
        cy1 = max(0, int(b["y"]) - pad)
        cx2 = min(img_w, int(b["x"] + b["w"]) + pad)
        cy2 = min(img_h, int(b["y"] + b["h"]) + pad)
        if cx2 <= cx1 or cy2 <= cy1:
            continue
        crop_im = src_im.crop((cx1, cy1, cx2, cy2))
        slug = _slugify(str(c.get("label") or ""), "comp")
        short_id = re.sub(r"[^a-zA-Z0-9]", "", cid)[:6] or "node"
        fname = f"comp_{slug}_{short_id}.png"
        crop_im.save(str(raw_dir / fname), format="PNG", optimize=True)
        ann_crop = _paint_annotations(crop_im, kids, cx1, cy1, img_w, render_style, custom_styles)
        ann_crop.save(str(ann_dir / fname), format="PNG", optimize=True)
        comp_raw_map[cid] = f"raw/{fname}"
        comp_ann_map[cid] = [f"annotated/{fname}"]

    # Preserve existing spec.json metadata & standalone modal/drawer nodes if present
    spec_path = export_dir / "spec.json"
    prev_spec: dict[str, Any] = {}
    prev_nodes_by_id: dict[str, dict[str, Any]] = {}
    if spec_path.is_file():
        try:
            prev_spec = json.loads(spec_path.read_text(encoding="utf-8"))
            for n in prev_spec.get("nodes") or []:
                if isinstance(n, dict) and n.get("id"):
                    prev_nodes_by_id[str(n["id"])] = n
        except Exception:
            prev_spec = {}

    screen_name = str((raw_ws.get("screen") or {}).get("name") or "Màn hình").strip() or "Màn hình"
    nodes: list[dict[str, Any]] = []

    def _is_generic_label(val: Any) -> bool:
        s = str(val or "").strip()
        if not s or "TODO" in s:
            return True
        return bool(re.match(r"^(?:Thành phần|Khối|Component|Màn hình|Screen)\s*\d*$", s, flags=re.IGNORECASE))

    def merge_prev(nid: str, base_node: dict[str, Any]) -> dict[str, Any]:
        prev = prev_nodes_by_id.get(nid)
        if not prev:
            return base_node
        for k in (
            "label",
            "controlType",
            "description",
            "changeSummary",
            "screenLocation",
            "required",
            "editable",
            "maxLength",
            "interactions",
            "apis",
        ):
            if k not in prev:
                continue
            pv = prev[k]
            if pv is None:
                continue
            if isinstance(pv, str) and ("TODO" in pv or not pv.strip()):
                continue
            if isinstance(pv, list) and len(pv) == 0:
                continue
            if k == "label" and not _is_generic_label(base_node.get("label")):
                continue
            base_node[k] = pv
        return base_node

    root_node: dict[str, Any] = {
        "id": "root",
        "label": screen_name,
        "controlType": "Screen",
        "required": False,
        "maxLength": None,
        "editable": False,
        "description": str((raw_ws.get("screen") or {}).get("description") or "").strip(),
        "screenLocation": screen_location,
        "childrenIds": list(raw_ws["rootComponents"]),
        "rawImage": "raw/root.png",
        "annotatedImages": root_annotated_rels,
        "interactions": [],
        "apis": [],
    }
    nodes.append(merge_prev("root", root_node))

    # Traverse workspace tree in deterministic order
    ws_emitted: set[str] = {"root"}

    def emit_node(cid: str) -> None:
        if cid in ws_emitted or cid not in comps:
            return
        ws_emitted.add(cid)
        c = comps[cid]
        kids = list(c.get("childrenIds") or [])
        has_kids = len(kids) > 0
        lbl = str(c.get("label") or "").strip() or f"Thành phần {c.get('number') or ''}".strip()
        node: dict[str, Any] = {
            "id": cid,
            "label": lbl,
            "controlType": "Component" if has_kids else "[TODO: Widget Type (e.g. Button, Text, TextField, Select, Table, Icon, Tabbar)]",
            "required": False,
            "maxLength": None,
            "editable": False,
            "description": "",
            "childrenIds": kids,
            "rawImage": comp_raw_map.get(cid, ""),
            "annotatedImages": comp_ann_map.get(cid, []),
            "interactions": [],
            "apis": [],
        }
        node = merge_prev(cid, node)
        # Re-enforce structural invariants after merge
        if has_kids:
            node["controlType"] = "Component"
            node["childrenIds"] = kids
            node["rawImage"] = comp_raw_map.get(cid, "")
            node["annotatedImages"] = comp_ann_map.get(cid, [])
        else:
            node["childrenIds"] = []
            node["interactions"] = []
            node["apis"] = []
            if node.get("controlType") in ("Screen", "Component"):
                node["controlType"] = "[TODO: Widget Type (e.g. Button, Text, TextField, Select, Table, Icon, Tabbar)]"
        nodes.append(node)
        for k in kids:
            emit_node(k)

    for rid in raw_ws["rootComponents"]:
        emit_node(rid)

    # Preserve standalone modal/drawer subtrees previously added to spec.json (not in workspace boxes)
    for prev_n in prev_spec.get("nodes") or []:
        if not isinstance(prev_n, dict):
            continue
        pid = str(prev_n.get("id") or "")
        if pid and pid not in ws_emitted:
            if len(prev_n.get("childrenIds") or []) > 0 or any(
                pid in (other.get("childrenIds") or [])
                for other in (prev_spec.get("nodes") or [])
                if isinstance(other, dict) and str(other.get("id") or "") not in ws_emitted
            ):
                nodes.append(prev_n)
                ws_emitted.add(pid)

    spec_obj: dict[str, Any] = {
        "sectionPrefix": section_prefix,
        "rootId": "root",
        "nodes": nodes,
    }
    if section_title:
        spec_obj["sectionTitle"] = section_title
    elif prev_spec.get("sectionTitle"):
        spec_obj["sectionTitle"] = prev_spec["sectionTitle"]
    if module_title:
        spec_obj["moduleTitle"] = module_title
    elif prev_spec.get("moduleTitle"):
        spec_obj["moduleTitle"] = prev_spec["moduleTitle"]
    if screen_location:
        spec_obj["screenLocation"] = screen_location
    if prev_spec.get("docMode"):
        spec_obj["docMode"] = prev_spec["docMode"]
    if prev_spec.get("baseRef"):
        spec_obj["baseRef"] = prev_spec["baseRef"]

    spec_path.write_text(json.dumps(spec_obj, indent=2, ensure_ascii=False), encoding="utf-8")

    mapping = {
        "screen": screen_name,
        "rootAnnotatedImages": root_annotated_rels,
        "components": {
            cid: {
                "number": c.get("number"),
                "label": c.get("label"),
                "rawImage": comp_raw_map.get(cid, ""),
                "annotatedImages": comp_ann_map.get(cid, []),
            }
            for cid, c in comps.items()
        },
    }
    (export_dir / "mapping.json").write_text(json.dumps(mapping, indent=2, ensure_ascii=False), encoding="utf-8")
    print("OK")
    return 0


# ==============================================================================
# 3. Standalone TLGP 2 Word (.docx) Compiler (python-docx + Pillow only)
# ==============================================================================


def _strip_leading_numbering(text: str) -> str:
    return re.sub(r"^\s*\d+(?:\.\d+)*\.?\s+", "", str(text or "").strip())


def _format_prefixed_title(label: str, prefix: str) -> str:
    clean = _strip_leading_numbering(label)
    if clean.lower().startswith(f"{prefix.lower()} "):
        return clean
    return f"{prefix} {clean}" if clean else prefix


def _parse_bool(v: Any) -> bool:
    if isinstance(v, bool):
        return v
    if isinstance(v, (int, float)):
        return v != 0
    if isinstance(v, str):
        return v.strip().lower() in ("true", "1", "yes", "có", "co", "y")
    return False


def _collect_dfs_sections(spec: dict[str, Any]) -> tuple[list[dict[str, Any]], dict[str, Any] | None, dict[str, dict[str, Any]]]:
    nodes = spec.get("nodes") or []
    nodes_map: dict[str, dict[str, Any]] = {
        str(n["id"]): n for n in nodes if isinstance(n, dict) and n.get("id") is not None
    }
    root_id = str(spec.get("rootId") or "root")
    dfs_order: list[str] = []
    visited: set[str] = set()

    def dfs(nid: str) -> None:
        if nid in visited:
            return
        visited.add(nid)
        node = nodes_map.get(nid)
        if not node:
            return
        for cid in node.get("childrenIds") or []:
            child_id = str(cid)
            child = nodes_map.get(child_id)
            if child and len(child.get("childrenIds") or []) > 0:
                dfs(child_id)
        if nid != root_id:
            dfs_order.append(nid)

    dfs(root_id)
    for n in nodes:
        if not isinstance(n, dict) or n.get("id") is None:
            continue
        nid = str(n["id"])
        if nid != root_id and nid not in visited and len(n.get("childrenIds") or []) > 0:
            dfs(nid)

    sub_components = [nodes_map[cid] for cid in dfs_order if cid in nodes_map]
    return sub_components, nodes_map.get(root_id), nodes_map


def _validate_spec(spec: dict[str, Any]) -> tuple[list[str], list[str]]:
    errors: list[str] = []
    warnings: list[str] = []
    nodes = spec.get("nodes") or []
    if not isinstance(nodes, list) or not nodes:
        errors.append("spec.json không có danh sách nodes.")
        return errors, warnings

    root_id = str(spec.get("rootId") or "root")
    nodes_map = {str(n.get("id")): n for n in nodes if isinstance(n, dict) and n.get("id") is not None}
    root = nodes_map.get(root_id)
    if not root:
        errors.append(f"Thiếu node gốc '{root_id}'.")
        return errors, warnings

    screen_lbl = str(root.get("label") or root_id)
    for n in nodes:
        if not isinstance(n, dict):
            continue
        nid = str(n.get("id") or "")
        lbl = str(n.get("label") or "")
        ct = str(n.get("controlType") or "")
        desc = str(n.get("description") or "")
        kids = n.get("childrenIds") or []
        if "[TODO:" in lbl:
            errors.append(f"[{screen_lbl}] Node '{nid}' còn placeholder TODO ở Tên.")
        if "[TODO:" in ct:
            errors.append(f"[{screen_lbl}] Node '{lbl or nid}' còn placeholder TODO ở Loại Control.")
        if "[TODO:" in desc:
            errors.append(f"[{screen_lbl}] Node '{lbl or nid}' còn placeholder TODO ở Mô tả.")
        if len(kids) > MAX_UNITS_WARN:
            warnings.append(
                f"[{screen_lbl}] '{lbl or nid}' có {len(kids)} đơn vị (> {MAX_UNITS_WARN}) — nên cân nhắc tách thành Component con."
            )
    return errors, warnings


def _set_run_font_times(run: Any, size_pt: float, bold: bool = False, italic: bool = False, rgb: tuple[int, int, int] = (0, 0, 0)) -> None:
    from docx.oxml import OxmlElement
    from docx.oxml.ns import qn
    from docx.shared import Pt, RGBColor

    run.font.name = "Times New Roman"
    run.font.size = Pt(size_pt)
    run.font.bold = bold
    run.font.italic = italic
    run.font.color.rgb = RGBColor(*rgb)
    rpr = run._r.get_or_add_rPr()
    rfonts = rpr.find(qn("w:rFonts"))
    if rfonts is None:
        rfonts = OxmlElement("w:rFonts")
        rpr.insert(0, rfonts)
    for attr in ("w:ascii", "w:hAnsi", "w:cs", "w:eastAsia"):
        rfonts.set(qn(attr), "Times New Roman")


def _parse_section_prefix_starts(prefix: str) -> list[int]:
    nums = [int(x) for x in re.findall(r"\d+", str(prefix or "")) if int(x) > 0]
    starts = [1, 4, 1, 1, 1]
    if len(nums) >= 1:
        starts[0] = nums[0]
    if len(nums) >= 2:
        starts[1] = nums[1]
    if len(nums) >= 3:
        starts[2] = nums[2]
    return starts


def cmd_compile(argv: list[str]) -> int:
    import docx
    from docx.enum.table import WD_ALIGN_VERTICAL, WD_TABLE_ALIGNMENT
    from docx.enum.text import WD_ALIGN_PARAGRAPH
    from docx.oxml import OxmlElement, parse_xml
    from docx.oxml.ns import nsdecls, qn
    from docx.shared import Inches, Pt, RGBColor
    from PIL import Image

    if len(argv) < 2:
        print(json.dumps({"valid": False, "errors": ["Usage: compile <out_docx> <spec1.json> ..."], "warnings": []}))
        return 1

    out_path = Path(argv[0]).resolve()
    spec_files = [Path(p).resolve() for p in argv[1:]]

    loaded: list[tuple[Path, dict[str, Any]]] = []
    all_errors: list[str] = []
    all_warnings: list[str] = []

    for sp in spec_files:
        raw = json.loads(sp.read_text(encoding="utf-8"))
        errs, warns = _validate_spec(raw)
        all_errors.extend(errs)
        all_warnings.extend(warns)
        loaded.append((sp.parent, raw))

    if all_errors:
        print(json.dumps({"valid": False, "errors": all_errors, "warnings": all_warnings}, ensure_ascii=False))
        return 1

    doc = docx.Document()
    for sec in doc.sections:
        sec.page_width = Inches(8.27)
        sec.page_height = Inches(11.69)
        sec.top_margin = Inches(0.8)
        sec.bottom_margin = Inches(0.8)
        sec.left_margin = Inches(0.82)
        sec.right_margin = Inches(0.82)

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

    first_spec = loaded[0][1]
    starts = _parse_section_prefix_starts(str(first_spec.get("sectionPrefix") or "1.4"))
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
        r = p.add_run(_strip_leading_numbering(text))
        _set_run_font_times(r, pt_size, bold=True)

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

    def set_cell(cell: Any, text: str, bold: bool = False, center: bool = False, shade: str | None = None, size_pt: float = 11.0) -> None:
        cell.text = ""
        cell.vertical_alignment = WD_ALIGN_VERTICAL.CENTER
        p = cell.paragraphs[0]
        p.paragraph_format.space_before = Pt(2)
        p.paragraph_format.space_after = Pt(2)
        if center:
            p.alignment = WD_ALIGN_PARAGRAPH.CENTER
        r = p.add_run(text)
        _set_run_font_times(r, size_pt, bold=bold)
        if shade:
            shd = parse_xml(f'<w:shd {nsdecls("w")} w:fill="{shade}"/>')
            cell._tc.get_or_add_tcPr().append(shd)

    def add_labeled_para(label_txt: str, val_txt: str) -> None:
        p = doc.add_paragraph()
        p.paragraph_format.space_before = Pt(2)
        p.paragraph_format.space_after = Pt(4)
        rl = p.add_run(label_txt)
        _set_run_font_times(rl, 12.0, bold=True)
        rv = p.add_run(val_txt)
        _set_run_font_times(rv, 12.0, bold=False)

    def add_plain_line(txt: str, size_pt: float = 11.0, italic: bool = False, rgb: tuple[int, int, int] = (0, 0, 0)) -> None:
        p = doc.add_paragraph()
        p.paragraph_format.space_before = Pt(1)
        p.paragraph_format.space_after = Pt(3)
        r = p.add_run(txt)
        _set_run_font_times(r, size_pt, bold=False, italic=italic, rgb=rgb)

    ui_headers = ["STT", "Tên", "Loại Control", "Bắt buộc", "Độ dài tối đa", "Chỉnh sửa", "Mô tả"]
    ui_widths = [Inches(0.45), Inches(1.35), Inches(0.85), Inches(0.65), Inches(0.75), Inches(0.65), Inches(1.93)]
    inter_headers = ["Hành động của tác nhân", "Phản ứng của hệ thống"]
    inter_widths = [Inches(2.5), Inches(4.13)]

    # Top-level sectionTitle (H2) & moduleTitle (H3)
    sec_title = str(first_spec.get("sectionTitle") or "").strip()
    mod_title = str(first_spec.get("moduleTitle") or "").strip()
    if sec_title:
        add_heading_clean(sec_title, level=2, pt_size=16.0)
    if mod_title:
        add_heading_clean(mod_title, level=3, pt_size=15.0)

    def render_section(node: dict[str, Any], title: str, spec_dir: Path, spec_raw: dict[str, Any], nodes_map: dict[str, dict[str, Any]], is_screen: bool) -> None:
        add_heading_clean(title, level=4, pt_size=14.0)
        add_heading_clean("Thông tin chung về chức năng", level=5, pt_size=13.0)
        add_labeled_para("Vai trò nghiệp vụ: ", str(node.get("description") or "").strip())
        change_summary = str(node.get("changeSummary") or "").strip()
        if change_summary:
            add_labeled_para("Phạm vi nâng cấp: ", change_summary)
        explicit_loc = str(node.get("screenLocation") or (spec_raw.get("screenLocation") if is_screen else "") or "").strip()
        if explicit_loc and explicit_loc != title:
            add_labeled_para("Vị trí màn hình: ", explicit_loc)

        add_heading_clean("Mô tả các thành phần trên màn hình", level=5, pt_size=13.0)
        inserted_img = False
        for rel_img in node.get("annotatedImages") or []:
            rel_s = str(rel_img or "").strip()
            if not rel_s:
                continue
            img_abs = Path(rel_s) if os.path.isabs(rel_s) else (spec_dir / rel_s)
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
                inserted_img = True
        if not inserted_img:
            add_plain_line("[Placeholder: Input ảnh minh họa màn hình tại đây]", italic=True, rgb=(102, 102, 102))

        child_ids = node.get("childrenIds") or []
        if child_ids:
            tbl = doc.add_table(rows=1 + len(child_ids), cols=7)
            tbl.alignment = WD_TABLE_ALIGNMENT.CENTER
            tbl.autofit = False
            style_table_borders(tbl)
            for c, h in enumerate(ui_headers):
                tbl.cell(0, c).width = ui_widths[c]
                set_cell(tbl.cell(0, c), h, bold=True, center=True, shade="F2F2F2")
            for r_idx, cid in enumerate(child_ids):
                ch = nodes_map.get(str(cid)) or {}
                ct = "Component" if len(ch.get("childrenIds") or []) > 0 else str(ch.get("controlType") or "")
                ml = ch.get("maxLength")
                vals = [
                    str(r_idx + 1),
                    str(ch.get("label") or f"Node {cid}"),
                    ct,
                    "Có" if _parse_bool(ch.get("required")) else "Không",
                    "" if ml is None else str(ml),
                    "Có" if _parse_bool(ch.get("editable")) else "Không",
                    str(ch.get("description") or ""),
                ]
                for c, val in enumerate(vals):
                    tbl.cell(r_idx + 1, c).width = ui_widths[c]
                    set_cell(tbl.cell(r_idx + 1, c), val, center=(c in (0, 3, 4, 5)))

        add_heading_clean("Xử lý luồng sự kiện tương tác", level=5, pt_size=13.0)
        raw_inters = node.get("interactions") or []
        inters = [
            it
            for it in raw_inters
            if isinstance(it, dict) and (str(it.get("action") or "").strip() or str(it.get("reaction") or "").strip())
        ]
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
        else:
            add_plain_line("(Không có luồng sự kiện tương tác)", italic=True, rgb=(102, 102, 102))

    for spec_dir, spec_raw in loaded:
        sub_components, screen_node, nodes_map = _collect_dfs_sections(spec_raw)
        for comp in sub_components:
            render_section(
                comp,
                _format_prefixed_title(str(comp.get("label") or ""), "Component"),
                spec_dir,
                spec_raw,
                nodes_map,
                is_screen=False,
            )
        if screen_node is not None:
            render_section(
                screen_node,
                _format_prefixed_title(str(screen_node.get("label") or ""), "Màn hình"),
                spec_dir,
                spec_raw,
                nodes_map,
                is_screen=True,
            )

    out_path.parent.mkdir(parents=True, exist_ok=True)
    doc.save(str(out_path))
    print(
        json.dumps(
            {
                "valid": True,
                "output_path": str(out_path),
                "screens": len(loaded),
                "tables": len(doc.tables),
                "warnings": all_warnings,
            },
            ensure_ascii=False,
        )
    )
    return 0


def main() -> int:
    if len(sys.argv) < 2:
        print("Usage: tlgp_standalone_engine.py <scaffold|compile> ...", file=sys.stderr)
        return 2
    sub = sys.argv[1]
    if sub == "scaffold":
        return cmd_scaffold(sys.argv[2:])
    if sub == "compile":
        return cmd_compile(sys.argv[2:])
    print(f"Unknown subcommand: {sub}", file=sys.stderr)
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
