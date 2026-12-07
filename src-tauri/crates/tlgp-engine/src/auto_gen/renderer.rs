//! Native Rust Auto-Generate Red-Box (`#EE0033`) Crop Renderer + Contact Sheet Builder.
//!
//! 1:1 port of `render_annotated_crop` and `_build_verify_contact_sheet` from `tlgp_auto_generate.py`:
//! - Resizes wide crops down to `max_width` (1600px) with `Lanczos3`
//! - Evaluates 16 candidate badge positions with grayscale ink-darkness scoring,
//!   other-box overlap penalty, badge collision avoidance, and explicit `badgePos` support
//! - Returns `RenderCropMeta` (raw crop image, dimensions, origin, scale, placed boxes)
//!   so Kounter's `Chỉnh khung` canvas stays 100% in sync!

use super::optimizer::bounds_arr;
use anyhow::Result;
use image::imageops::{self, FilterType};
use image::{Rgb, RgbImage};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const RED: [u8; 3] = [238, 0, 51];
const WHITE: [u8; 3] = [255, 255, 255];
const HEADER_BG: [u8; 3] = [30, 41, 59];
const HEADER_FG: [u8; 3] = [248, 250, 252];
const SHEET_BG: [u8; 3] = [241, 245, 249];
const TILE_BORDER: [u8; 3] = [148, 163, 184];

#[derive(Debug, Clone)]
pub struct RenderCropMeta {
    pub raw_image: RgbImage,
    pub width: u32,
    pub height: u32,
    pub crop_origin: (i64, i64),
    pub scale: f64,
    pub boxes: Vec<Value>,
}

fn rects_overlap(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32), pad: i32) -> bool {
    !(a.2 + pad <= b.0 || b.2 + pad <= a.0 || a.3 + pad <= b.1 || b.3 + pad <= a.1)
}

fn ink_darkness_score(img: &RgbImage, rect: (i32, i32, i32, i32)) -> f64 {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let x1 = rect.0.clamp(0, (w - 1).max(0));
    let y1 = rect.1.clamp(0, (h - 1).max(0));
    let x2 = rect.2.clamp(x1 + 1, w);
    let y2 = rect.3.clamp(y1 + 1, h);
    let mut total = 0usize;
    let mut dark = 0usize;
    for y in y1..y2 {
        for x in x1..x2 {
            let p = img.get_pixel(x as u32, y as u32);
            let lum = 0.299 * (p[0] as f64) + 0.587 * (p[1] as f64) + 0.114 * (p[2] as f64);
            if lum < 200.0 {
                dark += 1;
            }
            total += 1;
        }
    }
    if total == 0 {
        0.0
    } else {
        dark as f64 / total as f64
    }
}

pub fn map_badge_pos_to_workspace(pname: &str) -> (&'static str, &'static str, &'static str) {
    match pname {
        "outside_top_left" => ("top_left", "outside", "top_left"),
        "outside_top_center" => ("top_center", "outside", "top_left"),
        "outside_top_right" => ("top_right", "outside", "top_right"),
        "outside_bottom_left" => ("bottom_left", "outside", "bottom_left"),
        "outside_bottom_center" => ("bottom_center", "outside", "bottom_right"),
        "outside_bottom_right" => ("bottom_right", "outside", "bottom_right"),
        "outside_right" => ("middle_right", "outside", "top_right"),
        "outside_left" => ("middle_left", "outside", "top_left"),
        "top_right" => ("top_right", "inside", "top_right"),
        "top_left" => ("top_left", "inside", "top_left"),
        "top_center" => ("top_center", "inside", "top_left"),
        "bottom_right" => ("bottom_right", "inside", "bottom_right"),
        "bottom_left" => ("bottom_left", "inside", "bottom_left"),
        "middle_right" => ("middle_right", "inside", "top_right"),
        "middle_left" => ("middle_left", "inside", "top_left"),
        _ => ("top_left", "edge", "top_left"),
    }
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

fn draw_rect_outline(img: &mut RgbImage, x1: i32, y1: i32, x2: i32, y2: i32, color: [u8; 3], width: i32) {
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
        for x in x1..=x2 {
            set(img, x, y1 + t);
            set(img, x, y2 - t);
        }
        for y in y1..=y2 {
            set(img, x1 + t, y);
            set(img, x2 - t, y);
        }
    }
}

fn fill_rect(img: &mut RgbImage, x1: i32, y1: i32, x2: i32, y2: i32, color: [u8; 3]) {
    let min_x = x1.max(0);
    let min_y = y1.max(0);
    let max_x = x2.min(img.width() as i32);
    let max_y = y2.min(img.height() as i32);
    let px = Rgb(color);
    for y in min_y..max_y {
        for x in min_x..max_x {
            img.put_pixel(x as u32, y as u32, px);
        }
    }
}

fn sd_rounded_box(px: f64, py: f64, cx: f64, cy: f64, hx: f64, hy: f64, r: f64) -> f64 {
    let qx = (px - cx).abs() - (hx - r).max(0.0);
    let qy = (py - cy).abs() - (hy - r).max(0.0);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

fn draw_rounded_badge(
    img: &mut RgbImage,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    radius: f64,
    outline_w: f64,
) {
    let cx = (x1 + x2) as f64 * 0.5;
    let cy = (y1 + y2) as f64 * 0.5;
    let hx = ((x2 - x1) as f64 * 0.5).max(1.0);
    let hy = ((y2 - y1) as f64 * 0.5).max(1.0);
    let r = radius.min(hx).min(hy).max(1.0);

    let min_x = (x1 - 1).max(0);
    let min_y = (y1 - 1).max(0);
    let max_x = (x2 + 1).min(img.width() as i32 - 1);
    let max_y = (y2 + 1).min(img.height() as i32 - 1);

    const SUB: usize = 4;
    let inv_sub = 1.0 / SUB as f64;
    let inv_total = 1.0 / (SUB * SUB) as f64;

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
                blend_pixel(img, px, py, WHITE, total_hits as f64 * inv_total);
            }
            if border_hits > 0 {
                blend_pixel(img, px, py, RED, border_hits as f64 * inv_total);
            }
        }
    }
}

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

fn digit_segments(ch: char) -> &'static [((f64, f64), (f64, f64))] {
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
        _ => &[((0.2, 0.5), (0.8, 0.5))],
    }
}

fn measure_num(label: &str, font_px: f64) -> (i32, i32) {
    let char_h = (font_px * 0.74).max(8.0);
    let char_w = (font_px * 0.52).max(5.0);
    let gap = (font_px * 0.13).max(2.0);
    let n = label.chars().count().max(1) as f64;
    let tw = (n * char_w + (n - 1.0) * gap).round() as i32;
    let th = char_h.round() as i32;
    (tw, th)
}

fn draw_centered_num(img: &mut RgbImage, cx: f64, cy: f64, label: &str, font_px: f64) {
    let (tw_i, th_i) = measure_num(label, font_px);
    let total_w = tw_i as f64;
    let char_h = th_i as f64;
    let char_w = (font_px * 0.52).max(5.0);
    let gap = (font_px * 0.13).max(2.0);
    let stroke_r = (font_px * 0.09).max(1.0);

    let mut cur_x = cx - total_w * 0.5;
    let top_y = cy - char_h * 0.5;

    const SUB: usize = 3;
    let inv_sub = 1.0 / SUB as f64;
    let inv_total = 1.0 / (SUB * SUB) as f64;

    for ch in label.chars() {
        let segs = digit_segments(ch);
        let min_x = ((cur_x - stroke_r - 1.0).floor() as i32).max(0);
        let max_x = ((cur_x + char_w + stroke_r + 1.0).ceil() as i32).min(img.width() as i32 - 1);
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
                                cur_x + ax * char_w,
                                top_y + ay * char_h,
                                cur_x + bx * char_w,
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
                    blend_pixel(img, px, py, RED, hits as f64 * inv_total);
                }
            }
        }
        cur_x += char_w + gap;
    }
}

/// Crop `crop_rect` from `base_img`, draw crisp `#EE0033` boxes & collision-free numbered badges.
pub fn render_annotated_crop(
    base_img: &RgbImage,
    crop_rect: [i64; 4],
    items: &[Value],
    out_path: &Path,
    start_num: usize,
    max_width: u32,
    collect_meta: bool,
) -> Result<Option<RenderCropMeta>> {
    let iw = base_img.width() as i64;
    let ih = base_img.height() as i64;
    let cx1 = crop_rect[0].clamp(0, (iw - 1).max(0));
    let cy1 = crop_rect[1].clamp(0, (ih - 1).max(0));
    let cx2 = crop_rect[2].clamp(cx1 + 1, iw);
    let cy2 = crop_rect[3].clamp(cy1 + 1, ih);

    let mut cropped = imageops::crop_imm(
        base_img,
        cx1 as u32,
        cy1 as u32,
        (cx2 - cx1) as u32,
        (cy2 - cy1) as u32,
    )
    .to_image();

    let mut cw = cropped.width();
    let mut ch = cropped.height();
    let mut scale = 1.0_f64;
    if cw > max_width {
        scale = (max_width as f64) / (cw as f64);
        let nw = ((cw as f64) * scale).round().max(1.0) as u32;
        let nh = ((ch as f64) * scale).round().max(1.0) as u32;
        cropped = imageops::resize(&cropped, nw, nh, FilterType::Lanczos3);
        cw = cropped.width();
        ch = cropped.height();
    }

    let raw_crop = cropped.clone();
    let cwi = cw as i32;
    let chi = ch as i32;

    let stroke_w = ((cwi.min(chi) as f64 * 0.0032).round() as i32).clamp(2, 4);
    let font_px = (cwi as f64 * 0.022).round().clamp(16.0, 28.0);

    // First pass: draw all red rectangles
    let mut scaled_boxes: Vec<(usize, (i32, i32, i32, i32), Option<String>)> =
        Vec::with_capacity(items.len());
    for (idx, it) in items.iter().enumerate() {
        let Some([bx1, by1, bx2, by2]) = bounds_arr(it.get("bounds")) else {
            continue;
        };
        let rx1 = (((bx1 - cx1) as f64 * scale).round() as i32).clamp(1, (cwi - 2).max(1));
        let ry1 = (((by1 - cy1) as f64 * scale).round() as i32).clamp(1, (chi - 2).max(1));
        let rx2 = (((bx2 - cx1) as f64 * scale).round() as i32)
            .max(rx1 + 4)
            .min((cwi - 2).max(rx1 + 4));
        let ry2 = (((by2 - cy1) as f64 * scale).round() as i32)
            .max(ry1 + 4)
            .min((chi - 2).max(ry1 + 4));
        draw_rect_outline(&mut cropped, rx1, ry1, rx2, ry2, RED, stroke_w);
        let pref = it
            .get("badgePos")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        scaled_boxes.push((start_num + idx, (rx1, ry1, rx2, ry2), pref));
    }

    // Second pass: place numbered badges avoiding badge collisions, other boxes, and dark text ink
    let all_box_rects: Vec<(i32, i32, i32, i32)> = scaled_boxes.iter().map(|x| x.1).collect();
    let mut placed_badges: Vec<(i32, i32, i32, i32)> = Vec::with_capacity(scaled_boxes.len());
    let mut recorded_boxes: Vec<Value> = Vec::with_capacity(scaled_boxes.len());

    const SMALL_ORDER: [&str; 16] = [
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
    ];
    const LARGE_ORDER: [&str; 16] = [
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
    ];

    for (box_idx, (num, (rx1, ry1, rx2, ry2), pref_pos)) in scaled_boxes.iter().enumerate() {
        let label = num.to_string();
        let (tw, th) = measure_num(&label, font_px);
        let pad_x = ((font_px * 0.34).round() as i32).max(6);
        let pad_y = ((font_px * 0.18).round() as i32).max(3);
        let bh = th + pad_y * 2;
        let bw = (tw + pad_x * 2).max(bh);
        let inset = stroke_w;
        let is_small = (rx2 - rx1) < (bw * 2 + 12).max(95) || (ry2 - ry1) < (bh + 16).max(64);

        let pos_xy = |name: &str| -> (i32, i32) {
            match name {
                "top_right" => (rx2 - bw - inset, ry1 + inset),
                "top_left" => (rx1 + inset, ry1 + inset),
                "bottom_right" => (rx2 - bw - inset, ry2 - bh - inset),
                "bottom_left" => (rx1 + inset, ry2 - bh - inset),
                "middle_right" => (rx2 - bw - inset, (ry1 + ry2 - bh) / 2),
                "middle_left" => (rx1 + inset, (ry1 + ry2 - bh) / 2),
                "middle_center" => ((rx1 + rx2 - bw) / 2, (ry1 + ry2 - bh) / 2),
                "top_center" => ((rx1 + rx2 - bw) / 2, ry1 + inset),
                "outside_top_left" => (*rx1, (ry1 - bh - 3).max(1)),
                "outside_top_center" => ((rx1 + rx2 - bw) / 2, (ry1 - bh - 3).max(1)),
                "outside_top_right" => ((rx2 - bw).max(1), (ry1 - bh - 3).max(1)),
                "outside_bottom_left" => (*rx1, (ry2 + 3).min((chi - bh - 1).max(1))),
                "outside_bottom_center" => ((rx1 + rx2 - bw) / 2, (ry2 + 3).min((chi - bh - 1).max(1))),
                "outside_bottom_right" => ((rx2 - bw).max(1), (ry2 + 3).min((chi - bh - 1).max(1))),
                "outside_right" => ((rx2 + 4).min((cwi - bw - 1).max(1)), (ry1 + ry2 - bh) / 2),
                "outside_left" => ((rx1 - bw - 4).max(1), (ry1 + ry2 - bh) / 2),
                _ => (rx1 + inset, ry1 + inset),
            }
        };

        let base_order: &[&str] = if is_small { &SMALL_ORDER } else { &LARGE_ORDER };
        let mut order: Vec<&str> = Vec::with_capacity(17);
        if let Some(pref) = pref_pos.as_deref() {
            if base_order.contains(&pref) {
                order.push(pref);
            }
        }
        for &p in base_order {
            if !order.contains(&p) {
                order.push(p);
            }
        }

        let mut best_rect = (1, 1, 1 + bw, 1 + bh);
        let mut best_pname = order[0];
        let mut best_score = 1e9_f64;

        for (rank, &pname) in order.iter().enumerate() {
            let (px_raw, py_raw) = pos_xy(pname);
            let px = px_raw.clamp(1, (cwi - bw - 1).max(1));
            let py = py_raw.clamp(1, (chi - bh - 1).max(1));
            let cand = (px, py, px + bw, py + bh);
            let overlap_pen: f64 = placed_badges
                .iter()
                .filter(|&&pb| rects_overlap(cand, pb, 2))
                .count() as f64
                * 12.0;
            let ink_pen = ink_darkness_score(&raw_crop, cand) * 4.5;
            let score = if pref_pos.as_deref() == Some(pname) {
                if overlap_pen == 0.0 {
                    best_rect = cand;
                    best_pname = pname;
                    break;
                }
                overlap_pen
            } else {
                let other_box_pen: f64 = all_box_rects
                    .iter()
                    .enumerate()
                    .filter(|&(oi, &ob)| oi != box_idx && rects_overlap(cand, ob, 0))
                    .count() as f64
                    * 0.9;
                let pref_pen = (if pref_pos.is_some() { 3.0 } else { 0.0 }) + (rank as f64) * 0.08;
                overlap_pen + ink_pen + other_box_pen + pref_pen
            };
            if score < best_score {
                best_score = score;
                best_rect = cand;
                best_pname = pname;
            }
        }

        placed_badges.push(best_rect);
        if collect_meta {
            let (bp, bpl, pc) = map_badge_pos_to_workspace(best_pname);
            recorded_boxes.push(json!({
                "number": num.to_string(),
                "bounds": { "x": rx1, "y": ry1, "w": (rx2 - rx1).max(4), "h": (ry2 - ry1).max(4) },
                "badgePosition": bp,
                "badgePlacement": bpl,
                "pillCorner": pc,
            }));
        }

        let (px1, py1, px2, py2) = best_rect;
        let rad = ((bh as f64) * 0.18).round().max(3.0);
        let outline_w = (stroke_w - 1).max(2) as f64;
        draw_rounded_badge(&mut cropped, px1, py1, px2, py2, rad, outline_w);
        draw_centered_num(
            &mut cropped,
            (px1 + px2) as f64 * 0.5,
            (py1 + py2) as f64 * 0.5,
            &label,
            font_px,
        );
    }

    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    cropped.save_with_format(out_path, image::ImageFormat::Png)?;

    if collect_meta {
        Ok(Some(RenderCropMeta {
            raw_image: raw_crop,
            width: cw,
            height: ch,
            crop_origin: (cx1, cy1),
            scale,
            boxes: recorded_boxes,
        }))
    } else {
        Ok(None)
    }
}

/// Minimal 5x7 ASCII bitmap font for readable caption banners on `_verify_grid.png`.
fn ascii_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        '_' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '/' => [0b00001, 0b00010, 0b00100, 0b00100, 0b01000, 0b10000, 0b00000],
        '|' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        '(' => [0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010],
        ')' => [0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000],
        ':' => [0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000],
        '&' => [0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101],
        _ => [0b00000; 7],
    }
}

fn fold_vi_ascii(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ắ' | 'ằ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ấ' | 'ầ'
            | 'ẩ' | 'ẫ' | 'ậ' => 'a',
            'Á' | 'À' | 'Ả' | 'Ã' | 'Ạ' | 'Ă' | 'Ắ' | 'Ằ' | 'Ẳ' | 'Ẵ' | 'Ặ' | 'Â' | 'Ấ' | 'Ầ'
            | 'Ẩ' | 'Ẫ' | 'Ậ' => 'A',
            'đ' => 'd',
            'Đ' => 'D',
            'é' | 'è' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ế' | 'ề' | 'ể' | 'ễ' | 'ệ' => 'e',
            'É' | 'È' | 'Ẻ' | 'Ẽ' | 'Ẹ' | 'Ê' | 'Ế' | 'Ề' | 'Ể' | 'Ễ' | 'Ệ' => 'E',
            'í' | 'ì' | 'ỉ' | 'ĩ' | 'ị' => 'i',
            'Í' | 'Ì' | 'Ỉ' | 'Ĩ' | 'Ị' => 'I',
            'ó' | 'ò' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ố' | 'ồ' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ớ' | 'ờ'
            | 'ở' | 'ỡ' | 'ợ' => 'o',
            'Ó' | 'Ò' | 'Ỏ' | 'Õ' | 'Ọ' | 'Ô' | 'Ố' | 'Ồ' | 'Ổ' | 'Ỗ' | 'Ộ' | 'Ơ' | 'Ớ' | 'Ờ'
            | 'Ở' | 'Ỡ' | 'Ợ' => 'O',
            'ú' | 'ù' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ứ' | 'ừ' | 'ử' | 'ữ' | 'ự' => 'u',
            'Ú' | 'Ù' | 'Ủ' | 'Ũ' | 'Ụ' | 'Ư' | 'Ứ' | 'Ừ' | 'Ử' | 'Ữ' | 'Ự' => 'U',
            'ý' | 'ỳ' | 'ỷ' | 'ỹ' | 'ỵ' => 'y',
            'Ý' | 'Ỳ' | 'Ỷ' | 'Ỹ' | 'Ỵ' => 'Y',
            other => other,
        })
        .collect()
}

fn draw_banner_text(img: &mut RgbImage, x0: i32, y0: i32, text: &str, scale: i32, color: [u8; 3]) {
    let ascii = fold_vi_ascii(text);
    let mut cx = x0;
    let max_x = img.width() as i32 - 8;
    for ch in ascii.chars().take(78) {
        if cx + 6 * scale > max_x {
            break;
        }
        let rows = ascii_5x7(ch);
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits >> (4 - rx)) & 1 != 0 {
                    fill_rect(
                        img,
                        cx + rx * scale,
                        y0 + (ry as i32) * scale,
                        cx + (rx + 1) * scale,
                        y0 + (ry as i32 + 1) * scale,
                        color,
                    );
                }
            }
        }
        cx += 6 * scale;
    }
}

/// Assemble all rendered annotated PNGs into a single 2-column labeled contact sheet (`_verify_grid.png`).
pub fn build_verify_contact_sheet(
    processed_sections: &[Value],
    out_dir: &Path,
    grid_path: &Path,
) -> Result<bool> {
    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    for sec in processed_sections {
        let sec_title = sec
            .get("title")
            .or_else(|| sec.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let unit_cnt = sec
            .get("items")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0);
        if let Some(imgs) = sec.get("annotatedImages").and_then(Value::as_array) {
            for rel_v in imgs {
                let Some(rel_img) = rel_v.as_str() else { continue };
                let abs_p = out_dir.join(rel_img);
                if abs_p.is_file() {
                    let fname = abs_p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(rel_img);
                    entries.push((format!("{fname} | {sec_title} ({unit_cnt}/20)"), abs_p));
                }
            }
        }
    }
    if entries.is_empty() {
        return Ok(false);
    }

    let cols: u32 = if entries.len() == 1 { 1 } else { 2 };
    let tile_w: u32 = 780;
    let max_tile_img_h: u32 = 560;
    let header_h: u32 = 32;
    let pad: u32 = 14;

    let render_tile = |(caption, img_p): &(String, PathBuf)| -> Result<RgbImage> {
        let rgb = image::open(img_p)?.to_rgb8();
        let iw = rgb.width().max(1);
        let ih = rgb.height().max(1);
        let scale = (tile_w as f64 / iw as f64)
            .min(max_tile_img_h as f64 / ih as f64)
            .min(1.0);
        let nw = ((iw as f64) * scale).round().max(1.0) as u32;
        let nh = ((ih as f64) * scale).round().max(1.0) as u32;
        let thumb = if scale < 1.0 {
            imageops::resize(&rgb, nw, nh, FilterType::Lanczos3)
        } else {
            rgb
        };

        let tile_h = header_h + nh + 8;
        let mut tile = RgbImage::from_pixel(tile_w, tile_h, Rgb(WHITE));
        fill_rect(&mut tile, 0, 0, tile_w as i32, header_h as i32, HEADER_BG);
        draw_banner_text(&mut tile, 10, 9, caption, 2, HEADER_FG);
        let offset_x = (tile_w.saturating_sub(nw)) / 2;
        imageops::overlay(&mut tile, &thumb, offset_x as i64, (header_h + 4) as i64);
        draw_rect_outline(
            &mut tile,
            0,
            0,
            tile_w as i32 - 1,
            tile_h as i32 - 1,
            TILE_BORDER,
            1,
        );
        Ok(tile)
    };

    let rendered_tiles: Vec<RgbImage> = if entries.len() <= 1 {
        entries.iter().map(render_tile).collect::<Result<Vec<_>>>()?
    } else {
        let max_workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .min(entries.len())
            .max(1);
        let chunk_size = (entries.len() + max_workers - 1) / max_workers;
        std::thread::scope(|s| -> Result<Vec<RgbImage>> {
            let mut handles = Vec::new();
            for chunk in entries.chunks(chunk_size) {
                let render_ref = &render_tile;
                handles.push(s.spawn(move || -> Result<Vec<RgbImage>> {
                    let mut local = Vec::with_capacity(chunk.len());
                    for ent in chunk {
                        local.push(render_ref(ent)?);
                    }
                    Ok(local)
                }));
            }
            let mut out = Vec::with_capacity(entries.len());
            for h in handles {
                let batch = h
                    .join()
                    .map_err(|_| anyhow::anyhow!("Contact sheet tile worker panicked"))??;
                out.extend(batch);
            }
            Ok(out)
        })?
    };

    let rows = (rendered_tiles.len() as u32 + cols - 1) / cols;
    let mut row_heights: Vec<u32> = Vec::with_capacity(rows as usize);
    for r in 0..rows {
        let start = (r * cols) as usize;
        let end = (((r + 1) * cols) as usize).min(rendered_tiles.len());
        let max_h = rendered_tiles[start..end]
            .iter()
            .map(|t| t.height())
            .max()
            .unwrap_or(0);
        row_heights.push(max_h);
    }

    let canvas_w = cols * tile_w + (cols + 1) * pad;
    let canvas_h = row_heights.iter().sum::<u32>() + (rows + 1) * pad;
    let mut sheet = RgbImage::from_pixel(canvas_w, canvas_h, Rgb(SHEET_BG));

    let mut y = pad;
    for r in 0..rows {
        let mut x = pad;
        for c in 0..cols {
            let idx = (r * cols + c) as usize;
            if idx < rendered_tiles.len() {
                imageops::overlay(&mut sheet, &rendered_tiles[idx], x as i64, y as i64);
            }
            x += tile_w + pad;
        }
        y += row_heights[r as usize] + pad;
    }

    sheet.save_with_format(grid_path, image::ImageFormat::Png)?;
    Ok(true)
}
