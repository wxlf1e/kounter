//! Native Rust Red-Box + Anti-Aliased Rounded Pill-Badge PNG Renderer.
//!
//! Zero Pillow / FreeType dependency: uses 4x4 supersampled signed-distance geometry
//! for crisp rounded pills and bold geometric sans-serif digits (`0-9`, `.`, `-`, `A-Z`).

use image::{Rgb, RgbImage};
use serde_json::Value;
use std::collections::HashMap;

const BOX_RED: [u8; 3] = [239, 68, 68];
const PILL_RED: [u8; 3] = [220, 38, 38];
const WHITE: [u8; 3] = [255, 255, 255];

const FALLBACK_POSITIONS: [&str; 8] = [
    "top_left",
    "top_right",
    "bottom_left",
    "bottom_right",
    "top_center",
    "bottom_center",
    "middle_left",
    "middle_right",
];

fn num_f64(v: Option<&Value>, default: f64) -> f64 {
    v.and_then(|x| x.as_f64().or_else(|| x.as_i64().map(|i| i as f64)))
        .unwrap_or(default)
}

pub fn compute_badge_xy(
    bx1: f64,
    by1: f64,
    bx2: f64,
    by2: f64,
    pw: f64,
    ph: f64,
    pos: &str,
    place: &str,
    max_w: f64,
    max_h: f64,
) -> (f64, f64) {
    let bw = bx2 - bx1;
    let bh = by2 - by1;
    let gap = 2.0;

    let mut px = if matches!(pos, "top_center" | "bottom_center") {
        bx1 + (bw - pw) / 2.0
    } else if matches!(pos, "top_right" | "middle_right" | "bottom_right") {
        match place {
            "outside" => {
                if pos == "middle_right" {
                    bx2 + gap
                } else {
                    bx2 - pw
                }
            }
            "inside" => bx2 - pw - 1.0,
            _ => bx2 - pw / 2.0,
        }
    } else {
        match place {
            "outside" => {
                if pos == "middle_left" {
                    bx1 - pw - gap
                } else {
                    bx1
                }
            }
            "inside" => bx1 + 1.0,
            _ => bx1 - pw / 2.0,
        }
    };

    let mut py = if matches!(pos, "middle_left" | "middle_right") {
        by1 + (bh - ph) / 2.0
    } else if matches!(pos, "bottom_left" | "bottom_center" | "bottom_right") {
        match place {
            "outside" => by2 + gap,
            "inside" => by2 - ph - 1.0,
            _ => by2 - ph / 2.0,
        }
    } else {
        match place {
            "outside" => by1 - ph - gap,
            "inside" => by1 + 1.0,
            _ => by1 - ph / 2.0,
        }
    };

    px = px.min((max_w - pw - 1.0).max(1.0)).max(1.0);
    py = py.min((max_h - ph - 1.0).max(1.0)).max(1.0);
    (px, py)
}

fn rects_overlap(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64), pad: f64) -> bool {
    !(a.2 + pad <= b.0 || b.2 + pad <= a.0 || a.3 + pad <= b.1 || b.3 + pad <= a.1)
}

fn blend_pixel(img: &mut RgbImage, x: i32, y: i32, color: [u8; 3], alpha: f64) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 || alpha <= 0.001 {
        return;
    }
    let a = alpha.clamp(0.0, 1.0);
    let p = img.get_pixel_mut(x as u32, y as u32);
    let inv = 1.0 - a;
    p[0] = (p[0] as f64 * inv + color[0] as f64 * a).round().clamp(0.0, 255.0) as u8;
    p[1] = (p[1] as f64 * inv + color[1] as f64 * a).round().clamp(0.0, 255.0) as u8;
    p[2] = (p[2] as f64 * inv + color[2] as f64 * a).round().clamp(0.0, 255.0) as u8;
}

/// Draw an axis-aligned rectangle outline of thickness `width` (inward like Pillow `draw.rectangle`).
fn draw_rect_outline(img: &mut RgbImage, x1: f64, y1: f64, x2: f64, y2: f64, color: [u8; 3], width: i32) {
    let ix1 = x1.round() as i32;
    let iy1 = y1.round() as i32;
    let ix2 = x2.round() as i32;
    let iy2 = y2.round() as i32;
    let w = width.max(1);
    let img_w = img.width() as i32;
    let img_h = img.height() as i32;
    let px = Rgb(color);

    let set = |im: &mut RgbImage, x: i32, y: i32| {
        if x >= 0 && y >= 0 && x < img_w && y < img_h {
            im.put_pixel(x as u32, y as u32, px);
        }
    };

    for t in 0..w {
        let top = iy1 + t;
        let bot = iy2 - t;
        for x in ix1..=ix2 {
            set(img, x, top);
            set(img, x, bot);
        }
        let left = ix1 + t;
        let right = ix2 - t;
        for y in iy1..=iy2 {
            set(img, left, y);
            set(img, right, y);
        }
    }
}

/// Signed distance to a rounded rectangle centered at `(cx, cy)` with half-extents `(hx, hy)` and corner radius `r`.
fn sd_rounded_box(px: f64, py: f64, cx: f64, cy: f64, hx: f64, hy: f64, r: f64) -> f64 {
    let qx = (px - cx).abs() - (hx - r).max(0.0);
    let qy = (py - cy).abs() - (hy - r).max(0.0);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

/// Draw a crisp 4x4 supersampled rounded pill badge with white fill and red border.
fn draw_rounded_pill(
    img: &mut RgbImage,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    radius: f64,
    outline_w: f64,
) {
    let cx = (x1 + x2) * 0.5;
    let cy = (y1 + y2) * 0.5;
    let hx = ((x2 - x1) * 0.5).max(1.0);
    let hy = ((y2 - y1) * 0.5).max(1.0);
    let r = radius.min(hx).min(hy).max(1.0);

    let min_x = (x1.floor() as i32 - 1).max(0);
    let min_y = (y1.floor() as i32 - 1).max(0);
    let max_x = (x2.ceil() as i32 + 1).min(img.width() as i32 - 1);
    let max_y = (y2.ceil() as i32 + 1).min(img.height() as i32 - 1);

    const SUB: usize = 4;
    let inv_sub = 1.0 / (SUB as f64);
    let inv_total = 1.0 / ((SUB * SUB) as f64);

    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let mut fill_hits = 0usize;
            let mut border_hits = 0usize;
            for sy in 0..SUB {
                let fy = py as f64 + (sy as f64 + 0.5) * inv_sub;
                for sx in 0..SUB {
                    let fx = px as f64 + (sx as f64 + 0.5) * inv_sub;
                    let d = sd_rounded_box(fx, fy, cx, cy, hx, hy, r);
                    if d <= 0.0 {
                        if d >= -outline_w {
                            border_hits += 1;
                        } else {
                            fill_hits += 1;
                        }
                    }
                }
            }
            let total_hits = fill_hits + border_hits;
            if total_hits == 0 {
                continue;
            }
            if fill_hits > 0 {
                blend_pixel(img, px, py, WHITE, (total_hits as f64) * inv_total);
            }
            if border_hits > 0 {
                blend_pixel(img, px, py, PILL_RED, (border_hits as f64) * inv_total);
            }
        }
    }
}

/// Distance from point `(px, py)` to line segment `(ax, ay)-(bx, by)`.
fn dist_segment(px: f64, py: f64, ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let abx = bx - ax;
    let aby = by - ay;
    let denom = abx * abx + aby * aby;
    let t = if denom <= 1e-9 {
        0.0
    } else {
        (((px - ax) * abx + (py - ay) * aby) / denom).clamp(0.0, 1.0)
    };
    let dx = px - (ax + t * abx);
    let dy = py - (ay + t * aby);
    (dx * dx + dy * dy).sqrt()
}

/// Geometric vector polylines for crisp bold sans-serif numerals/punctuation on a [0..1]x[0..1] cell.
fn glyph_segments(ch: char) -> &'static [((f64, f64), (f64, f64))] {
    match ch {
        '0' => &[
            ((0.22, 0.08), (0.78, 0.08)),
            ((0.78, 0.08), (0.90, 0.24)),
            ((0.90, 0.24), (0.90, 0.76)),
            ((0.90, 0.76), (0.78, 0.92)),
            ((0.78, 0.92), (0.22, 0.92)),
            ((0.22, 0.92), (0.10, 0.76)),
            ((0.10, 0.76), (0.10, 0.24)),
            ((0.10, 0.24), (0.22, 0.08)),
        ],
        '1' => &[
            ((0.22, 0.25), (0.55, 0.08)),
            ((0.55, 0.08), (0.55, 0.92)),
            ((0.22, 0.92), (0.86, 0.92)),
        ],
        '2' => &[
            ((0.14, 0.26), (0.28, 0.10)),
            ((0.28, 0.10), (0.72, 0.10)),
            ((0.72, 0.10), (0.88, 0.24)),
            ((0.88, 0.24), (0.88, 0.38)),
            ((0.88, 0.38), (0.12, 0.92)),
            ((0.12, 0.92), (0.90, 0.92)),
        ],
        '3' => &[
            ((0.14, 0.18), (0.30, 0.08)),
            ((0.30, 0.08), (0.74, 0.08)),
            ((0.74, 0.08), (0.88, 0.22)),
            ((0.88, 0.22), (0.86, 0.38)),
            ((0.86, 0.38), (0.68, 0.48)),
            ((0.40, 0.48), (0.68, 0.48)),
            ((0.68, 0.48), (0.88, 0.60)),
            ((0.88, 0.60), (0.88, 0.78)),
            ((0.88, 0.78), (0.74, 0.92)),
            ((0.74, 0.92), (0.28, 0.92)),
            ((0.28, 0.92), (0.12, 0.80)),
        ],
        '4' => &[
            ((0.70, 0.92), (0.70, 0.08)),
            ((0.70, 0.08), (0.10, 0.66)),
            ((0.10, 0.66), (0.92, 0.66)),
        ],
        '5' => &[
            ((0.86, 0.08), (0.20, 0.08)),
            ((0.20, 0.08), (0.16, 0.46)),
            ((0.16, 0.46), (0.70, 0.44)),
            ((0.70, 0.44), (0.88, 0.56)),
            ((0.88, 0.56), (0.88, 0.78)),
            ((0.88, 0.78), (0.72, 0.92)),
            ((0.72, 0.92), (0.26, 0.92)),
            ((0.26, 0.92), (0.12, 0.80)),
        ],
        '6' => &[
            ((0.80, 0.14), (0.64, 0.08)),
            ((0.64, 0.08), (0.30, 0.08)),
            ((0.30, 0.08), (0.12, 0.28)),
            ((0.12, 0.28), (0.12, 0.76)),
            ((0.12, 0.76), (0.28, 0.92)),
            ((0.28, 0.92), (0.72, 0.92)),
            ((0.72, 0.92), (0.88, 0.76)),
            ((0.88, 0.76), (0.88, 0.56)),
            ((0.88, 0.56), (0.72, 0.44)),
            ((0.72, 0.44), (0.28, 0.44)),
            ((0.28, 0.44), (0.12, 0.56)),
        ],
        '7' => &[
            ((0.12, 0.08), (0.90, 0.08)),
            ((0.90, 0.08), (0.40, 0.92)),
        ],
        '8' => &[
            ((0.28, 0.08), (0.72, 0.08)),
            ((0.72, 0.08), (0.86, 0.22)),
            ((0.86, 0.22), (0.86, 0.36)),
            ((0.86, 0.36), (0.70, 0.48)),
            ((0.70, 0.48), (0.30, 0.48)),
            ((0.30, 0.48), (0.14, 0.36)),
            ((0.14, 0.36), (0.14, 0.22)),
            ((0.14, 0.22), (0.28, 0.08)),
            ((0.30, 0.48), (0.12, 0.60)),
            ((0.12, 0.60), (0.12, 0.78)),
            ((0.12, 0.78), (0.28, 0.92)),
            ((0.28, 0.92), (0.72, 0.92)),
            ((0.72, 0.92), (0.88, 0.78)),
            ((0.88, 0.78), (0.88, 0.60)),
            ((0.88, 0.60), (0.70, 0.48)),
        ],
        '9' => &[
            ((0.88, 0.44), (0.72, 0.56)),
            ((0.72, 0.56), (0.28, 0.56)),
            ((0.28, 0.56), (0.12, 0.44)),
            ((0.12, 0.44), (0.12, 0.24)),
            ((0.12, 0.24), (0.28, 0.08)),
            ((0.28, 0.08), (0.72, 0.08)),
            ((0.72, 0.08), (0.88, 0.24)),
            ((0.88, 0.24), (0.88, 0.72)),
            ((0.88, 0.72), (0.70, 0.92)),
            ((0.70, 0.92), (0.26, 0.92)),
            ((0.26, 0.92), (0.16, 0.84)),
        ],
        '.' => &[((0.46, 0.86), (0.54, 0.86))],
        '-' => &[((0.18, 0.50), (0.82, 0.50))],
        _ => &[
            ((0.20, 0.12), (0.80, 0.12)),
            ((0.80, 0.12), (0.80, 0.88)),
            ((0.80, 0.88), (0.20, 0.88)),
            ((0.20, 0.88), (0.20, 0.12)),
        ],
    }
}

fn measure_label(text: &str, font_size: f64) -> (f64, f64) {
    let char_h = (font_size * 0.74).max(6.0);
    let char_w = (font_size * 0.52).max(4.0);
    let dot_w = (font_size * 0.24).max(2.5);
    let gap = (font_size * 0.13).max(1.5);

    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return (4.0, char_h);
    }
    let mut total_w = 0.0;
    for (i, ch) in chars.iter().enumerate() {
        if i > 0 {
            total_w += gap;
        }
        total_w += if *ch == '.' { dot_w } else { char_w };
    }
    (total_w.max(4.0), char_h)
}

fn draw_centered_label(img: &mut RgbImage, cx: f64, cy: f64, text: &str, font_size: f64) {
    let (total_w, char_h) = measure_label(text, font_size);
    let char_w = (font_size * 0.52).max(4.0);
    let dot_w = (font_size * 0.24).max(2.5);
    let gap = (font_size * 0.13).max(1.5);
    let stroke_r = (font_size * 0.088).max(0.82);

    let mut cur_x = cx - total_w * 0.5;
    let top_y = cy - char_h * 0.5;

    const SUB: usize = 3;
    let inv_sub = 1.0 / (SUB as f64);
    let inv_total = 1.0 / ((SUB * SUB) as f64);

    for ch in text.chars() {
        let w = if ch == '.' { dot_w } else { char_w };
        let segs = glyph_segments(ch);

        let min_x = ((cur_x - stroke_r - 1.0).floor() as i32).max(0);
        let max_x = ((cur_x + w + stroke_r + 1.0).ceil() as i32).min(img.width() as i32 - 1);
        let min_y = ((top_y - stroke_r - 1.0).floor() as i32).max(0);
        let max_y = ((top_y + char_h + stroke_r + 1.0).ceil() as i32).min(img.height() as i32 - 1);

        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let mut hits = 0usize;
                for sy in 0..SUB {
                    let fy = py as f64 + (sy as f64 + 0.5) * inv_sub;
                    for sx in 0..SUB {
                        let fx = px as f64 + (sx as f64 + 0.5) * inv_sub;
                        let mut min_d = f64::INFINITY;
                        for &((ax, ay), (bx, by)) in segs {
                            let d = dist_segment(
                                fx,
                                fy,
                                cur_x + ax * w,
                                top_y + ay * char_h,
                                cur_x + bx * w,
                                top_y + by * char_h,
                            );
                            if d < min_d {
                                min_d = d;
                            }
                        }
                        if min_d <= stroke_r {
                            hits += 1;
                        }
                    }
                }
                if hits > 0 {
                    blend_pixel(img, px, py, PILL_RED, (hits as f64) * inv_total);
                }
            }
        }
        cur_x += w + gap;
    }
}

/// Paint red bounding boxes and numbered rounded pill badges onto a copy of `base_img`.
pub fn paint_annotations(
    base_img: &RgbImage,
    children: &[Value],
    offset_x: i32,
    offset_y: i32,
    full_img_width: u32,
    render_style: &Value,
    custom_styles: &HashMap<String, Value>,
) -> RgbImage {
    let mut img = base_img.clone();
    if children.is_empty() {
        return img;
    }

    let badge_size = render_style
        .get("badgeSize")
        .and_then(Value::as_str)
        .unwrap_or("sm");
    let base_font_px: f64 = match badge_size {
        "xs" => 10.0,
        "md" => 15.0,
        _ => 12.0,
    };
    let stroke_setting = num_f64(render_style.get("strokeWidth"), 1.0).clamp(0.75, 4.0);
    let default_pos = render_style
        .get("defaultPosition")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("top_left");
    let default_place = render_style
        .get("badgePlacement")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("edge");

    let ref_w = (img.width() as f64).max((full_img_width as f64) * 0.5);
    let eff_scale = (ref_w / 1100.0).clamp(0.85, 2.2);
    let font_size = (base_font_px * eff_scale).round().max(9.0);
    let box_border_w = (stroke_setting * eff_scale).round().max(1.0) as i32;
    let pill_outline_w = (1.0 * eff_scale).round().max(1.0);

    let max_x = (img.width().saturating_sub(1)) as f64;
    let max_y = (img.height().saturating_sub(1)) as f64;

    // Pass 1: draw all red bounding boxes first
    let mut box_coords: Vec<(&Value, f64, f64, f64, f64)> = Vec::with_capacity(children.len());
    for comp in children {
        let Some(b) = comp.get("bounds") else {
            continue;
        };
        let x = num_f64(b.get("x"), 0.0);
        let y = num_f64(b.get("y"), 0.0);
        let w = num_f64(b.get("w"), 0.0);
        let h = num_f64(b.get("h"), 0.0);
        let bx1 = (x - offset_x as f64).max(0.0);
        let by1 = (y - offset_y as f64).max(0.0);
        let mut bx2 = (x + w - offset_x as f64).min(max_x);
        let mut by2 = (y + h - offset_y as f64).min(max_y);
        if bx2 <= bx1 {
            bx2 = (bx1 + 2.0).min(max_x);
        }
        if by2 <= by1 {
            by2 = (by1 + 2.0).min(max_y);
        }
        draw_rect_outline(&mut img, bx1, by1, bx2, by2, BOX_RED, box_border_w);
        box_coords.push((comp, bx1, by1, bx2, by2));
    }

    // Pass 2: draw numbered pill badges with collision avoidance
    let mut placed_badges: Vec<(f64, f64, f64, f64)> = Vec::with_capacity(box_coords.len());
    let img_wf = img.width() as f64;
    let img_hf = img.height() as f64;

    for (comp, bx1, by1, bx2, by2) in box_coords {
        let cid = comp.get("id").and_then(Value::as_str).unwrap_or("");
        let cst = custom_styles.get(cid);
        let raw_bp = cst
            .and_then(|v| v.get("badgePosition"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        let raw_pc = cst
            .and_then(|v| v.get("pillCorner"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        let pref_pos = if let Some(bp) = raw_bp {
            bp
        } else if let Some(pc) = raw_pc.filter(|&p| p != "top_left") {
            pc
        } else {
            default_pos
        };
        let pref_place = cst
            .and_then(|v| v.get("badgePlacement"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(default_place);

        let num_str = comp
            .get("number")
            .map(|v| match v {
                Value::String(s) if !s.is_empty() => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => "1".to_string(),
            })
            .unwrap_or_else(|| "1".to_string());

        let (tw, th) = measure_label(&num_str, font_size);
        let pad_x = (font_size * 0.42).round().max(4.0);
        let pad_y = (font_size * 0.28).round().max(3.0);
        let pill_h = (th + pad_y * 2.0).max(12.0);
        let pill_w = (tw + pad_x * 2.0).max(pill_h);

        let (px1, py1) = compute_badge_xy(
            bx1, by1, bx2, by2, pill_w, pill_h, pref_pos, pref_place, img_wf, img_hf,
        );
        let mut chosen = (px1, py1, px1 + pill_w, py1 + pill_h);
        if placed_badges.iter().any(|&pb| rects_overlap(chosen, pb, 1.0)) {
            for alt_pos in FALLBACK_POSITIONS {
                if alt_pos == pref_pos {
                    continue;
                }
                let (ax, ay) = compute_badge_xy(
                    bx1, by1, bx2, by2, pill_w, pill_h, alt_pos, pref_place, img_wf, img_hf,
                );
                let cand = (ax, ay, ax + pill_w, ay + pill_h);
                if !placed_badges.iter().any(|&pb| rects_overlap(cand, pb, 1.0)) {
                    chosen = cand;
                    break;
                }
            }
        }

        placed_badges.push(chosen);
        let (cx1, cy1, cx2, cy2) = chosen;
        let radius = (pill_h * 0.5).round().max(3.0);
        draw_rounded_pill(&mut img, cx1, cy1, cx2, cy2, radius, pill_outline_w);
        draw_centered_label(
            &mut img,
            cx1 + pill_w * 0.5,
            cy1 + pill_h * 0.5,
            &num_str,
            font_size,
        );
    }

    img
}
