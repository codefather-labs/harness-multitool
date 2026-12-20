//! Pure-Rust PNG screenshot processor & annotation engine (CON-250).
//!
//! Downscales raw physical PNG captures into deterministic `LogicalSpace`, optionally crops to
//! a `region`, and draws:
//! - subtle x/y coordinate grid lines + edge ruler ticks with crisp 5×7 pixel-font coordinate labels,
//! - Set-of-Mark (`[u1]..[uN]`) bounding boxes + high-contrast numbered pill badges,
//! - last-click red crosshair marker so the model immediately sees where its previous click landed.

use std::io::Cursor;

use image::{DynamicImage, ImageFormat, Rgba, RgbaImage, imageops::FilterType};

use crate::types::{AnnotateOptions, LogicalSpace, Rect};

/// Output of `render_annotated_png`.
pub struct RenderedScreenshot {
    pub png_bytes: Vec<u8>,
    pub space: LogicalSpace,
    pub output_width: u32,
    pub output_height: u32,
    pub crop_origin: (i32, i32),
}

/// Decodes raw physical PNG bytes, maps to `LogicalSpace`, optionally crops & annotates, and
/// re-encodes as PNG.
pub fn render_annotated_png(
    raw_png: &[u8],
    origin_x: i32,
    origin_y: i32,
    opts: &AnnotateOptions,
) -> Result<RenderedScreenshot, String> {
    let decoded = image::load_from_memory(raw_png).map_err(|e| format!("decode screenshot png: {e}"))?;
    let pw = decoded.width().max(1);
    let ph = decoded.height().max(1);
    let space = LogicalSpace::from_physical(origin_x, origin_y, pw, ph, opts.logical_width);

    let mut img: RgbaImage = if pw != space.logical_width || ph != space.logical_height {
        decoded.resize_exact(space.logical_width, space.logical_height, FilterType::Triangle).to_rgba8()
    } else {
        decoded.to_rgba8()
    };

    // Optional crop in logical coordinates (for zooming in on small UI elements / text).
    let crop_origin = if let Some(r) = opts.region {
        let cx = r.x.clamp(0, (space.logical_width as i32 - 1).max(0)) as u32;
        let cy = r.y.clamp(0, (space.logical_height as i32 - 1).max(0)) as u32;
        let cw = r.w.clamp(16, space.logical_width.saturating_sub(cx).max(1));
        let ch = r.h.clamp(16, space.logical_height.saturating_sub(cy).max(1));
        img = DynamicImage::ImageRgba8(img).crop_imm(cx, cy, cw, ch).to_rgba8();
        (cx as i32, cy as i32)
    } else {
        (0, 0)
    };

    if opts.grid {
        let step = if opts.grid_step == 0 { 100 } else { opts.grid_step.clamp(25, 400) };
        draw_coordinate_grid(&mut img, step, crop_origin);
    }

    if !opts.som_nodes.is_empty() {
        draw_set_of_mark(&mut img, &opts.som_nodes, crop_origin);
    }

    if let Some((lx, ly)) = opts.last_click {
        let x = lx - crop_origin.0;
        let y = ly - crop_origin.1;
        draw_crosshair(&mut img, x, y);
    }

    let output_width = img.width();
    let output_height = img.height();
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|e| format!("encode annotated png: {e}"))?;

    Ok(RenderedScreenshot {
        png_bytes: out.into_inner(),
        space,
        output_width,
        output_height,
        crop_origin,
    })
}

fn blend_pixel(img: &mut RgbaImage, x: i32, y: i32, color: Rgba<u8>) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
        return;
    }
    let dst = img.get_pixel(x as u32, y as u32);
    let a = color[3] as f32 / 255.0;
    let inv = 1.0 - a;
    let r = (color[0] as f32 * a + dst[0] as f32 * inv).round() as u8;
    let g = (color[1] as f32 * a + dst[1] as f32 * inv).round() as u8;
    let b = (color[2] as f32 * a + dst[2] as f32 * inv).round() as u8;
    img.put_pixel(x as u32, y as u32, Rgba([r, g, b, 255]));
}

fn fill_rect(img: &mut RgbaImage, x: i32, y: i32, w: i32, h: i32, color: Rgba<u8>) {
    for dy in 0..h {
        for dx in 0..w {
            blend_pixel(img, x + dx, y + dy, color);
        }
    }
}

fn stroke_rect(img: &mut RgbaImage, x: i32, y: i32, w: i32, h: i32, color: Rgba<u8>) {
    for dx in 0..w {
        blend_pixel(img, x + dx, y, color);
        blend_pixel(img, x + dx, y + h - 1, color);
    }
    for dy in 0..h {
        blend_pixel(img, x, y + dy, color);
        blend_pixel(img, x + w - 1, y + dy, color);
    }
}

/// Draws a subtle engineering coordinate grid + edge ruler coordinate labels in logical space.
fn draw_coordinate_grid(img: &mut RgbaImage, step: u32, crop_origin: (i32, i32)) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let line_col = Rgba([99, 102, 241, 78]); // cool indigo hairline
    let badge_bg = Rgba([13, 15, 18, 210]);
    let text_col = Rgba([236, 238, 242, 255]);

    let first_x = ((crop_origin.0 as f64 / step as f64).ceil() as i32) * step as i32;
    let mut gx = first_x;
    while gx < crop_origin.0 + w {
        let px = gx - crop_origin.0;
        if px > 0 {
            for y in (0..h).step_by(2) {
                blend_pixel(img, px, y, line_col);
            }
            let label = gx.to_string();
            let lw = (label.len() as i32) * 6 + 4;
            fill_rect(img, px - lw / 2, 2, lw, 11, badge_bg);
            draw_text(img, px - lw / 2 + 2, 4, &label, text_col);
        }
        gx += step as i32;
    }

    let first_y = ((crop_origin.1 as f64 / step as f64).ceil() as i32) * step as i32;
    let mut gy = first_y;
    while gy < crop_origin.1 + h {
        let py = gy - crop_origin.1;
        if py > 0 {
            for x in (0..w).step_by(2) {
                blend_pixel(img, x, py, line_col);
            }
            let label = gy.to_string();
            let lw = (label.len() as i32) * 6 + 4;
            fill_rect(img, 2, py - 5, lw, 11, badge_bg);
            draw_text(img, 4, py - 3, &label, text_col);
        }
        gy += step as i32;
    }
}

/// Draws Set-of-Mark (`[u1]..[uN]`) boxes & high-contrast pills over accessibility elements.
fn draw_set_of_mark(img: &mut RgbaImage, nodes: &[crate::types::A11yNode], crop_origin: (i32, i32)) {
    let box_col = Rgba([52, 211, 153, 220]); // emerald outline
    let pill_bg = Rgba([16, 185, 129, 235]);
    let pill_fg = Rgba([13, 15, 18, 255]);

    for node in nodes.iter().take(64) {
        let x = node.bounds.x - crop_origin.0;
        let y = node.bounds.y - crop_origin.1;
        let w = node.bounds.w as i32;
        let h = node.bounds.h as i32;
        if x + w < 0 || y + h < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
            continue;
        }
        stroke_rect(img, x, y, w.max(2), h.max(2), box_col);
        let tag = &node.r#ref;
        let tw = (tag.len() as i32) * 6 + 4;
        let py = if y >= 12 { y - 12 } else { y + 1 };
        fill_rect(img, x.max(0), py.max(0), tw, 11, pill_bg);
        draw_text(img, x.max(0) + 2, py.max(0) + 2, tag, pill_fg);
    }
}

/// Draws a bright crimson crosshair at the last click location.
fn draw_crosshair(img: &mut RgbaImage, x: i32, y: i32) {
    let red = Rgba([248, 113, 113, 245]);
    let ring = Rgba([255, 255, 255, 220]);
    for d in -10..=10 {
        blend_pixel(img, x + d, y, red);
        blend_pixel(img, x, y + d, red);
    }
    stroke_rect(img, x - 4, y - 4, 9, 9, ring);
}

/// Minimal crisp 5×7 bitmap pixel font for digits and `u` (labels like `200`, `u14`).
fn draw_text(img: &mut RgbaImage, mut x: i32, y: i32, text: &str, color: Rgba<u8>) {
    for ch in text.chars() {
        if let Some(glyph) = glyph_5x7(ch) {
            for (row, bits) in glyph.iter().enumerate() {
                for col in 0..5 {
                    if (bits >> (4 - col)) & 1 == 1 {
                        blend_pixel(img, x + col, y + row as i32, color);
                    }
                }
            }
        }
        x += 6;
    }
}

fn glyph_5x7(ch: char) -> Option<[u8; 7]> {
    Some(match ch {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        'u' | 'U' => [0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b10011, 0b01101],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        _ => return None,
    })
}

/// Generates a tiny solid-color PNG (used by `MockComputerBackend` and tests).
pub fn solid_png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let img = RgbaImage::from_pixel(width.max(1), height.max(1), Rgba(rgba));
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut out, ImageFormat::Png)
        .expect("encode solid png");
    out.into_inner()
}

/// Helper to clamp a `Rect` inside a parent `Rect`.
pub fn rect_intersects(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w as i32 && a.x + a.w as i32 > b.x && a.y < b.y + b.h as i32 && a.y + a.h as i32 > b.y
}
