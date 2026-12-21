use std::sync::OnceLock;

use ab_glyph::{Font, FontArc, PxScale, ScaleFont, point};
use image::{ImageEncoder, Rgba, RgbaImage};

pub fn font() -> &'static FontArc {
    static FONT: OnceLock<FontArc> = OnceLock::new();
    FONT.get_or_init(|| {
        FontArc::try_from_slice(super::assets::FONT)
            .unwrap_or_else(|_| FontArc::try_from_slice(super::assets::FONT).expect("font"))
    })
}

pub fn rgba(hex: u32, alpha: u8) -> Rgba<u8> {
    Rgba([
        ((hex >> 16) & 0xFF) as u8,
        ((hex >> 8) & 0xFF) as u8,
        (hex & 0xFF) as u8,
        alpha,
    ])
}

pub fn canvas(width: u32, height: u32, top: u32, bottom: u32) -> RgbaImage {
    let mut img = RgbaImage::new(width, height);
    let top = rgba(top, 255);
    let bottom = rgba(bottom, 255);
    for (x, y, pixel) in img.enumerate_pixels_mut() {
        let t = y as f32 / (height.max(1) - 1) as f32;
        let dx = (x as f32 / width as f32 - 0.5).abs() * 0.15;
        let blend = |a: u8, b: u8| (a as f32 * (1.0 - t) + b as f32 * t) as u8;
        *pixel = Rgba([
            blend(top[0], bottom[0]).saturating_add((dx * 40.0) as u8),
            blend(top[1], bottom[1]),
            blend(top[2], bottom[2]).saturating_add((dx * 80.0) as u8),
            255,
        ]);
    }
    img
}

pub fn fill_rounded(
    img: &mut RgbaImage,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    radius: u32,
    color: Rgba<u8>,
) {
    let radius = radius.min(w / 2).min(h / 2);
    for py in 0..h {
        for px in 0..w {
            let ix = px as i32;
            let iy = py as i32;
            let cx = if ix < radius as i32 {
                radius as i32
            } else if ix >= w as i32 - radius as i32 {
                w as i32 - radius as i32 - 1
            } else {
                ix
            };
            let cy = if iy < radius as i32 {
                radius as i32
            } else if iy >= h as i32 - radius as i32 {
                h as i32 - radius as i32 - 1
            } else {
                iy
            };
            let dx = ix as f32 - cx as f32;
            let dy = iy as f32 - cy as f32;
            if dx * dx + dy * dy <= (radius as f32 + 0.5).powi(2) {
                composite_pixel(img, x + ix, y + iy, color, 1.0);
            }
        }
    }
}

pub fn blend_pixel(img: &mut RgbaImage, x: i32, y: i32, color: Rgba<u8>) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
        return;
    }
    let px = img.get_pixel_mut(x as u32, y as u32);
    let alpha = color[3] as f32 / 255.0;
    for i in 0..3 {
        px[i] = (px[i] as f32 * (1.0 - alpha) + color[i] as f32 * alpha) as u8;
    }
    px[3] = 255;
}

pub fn draw_text(img: &mut RgbaImage, x: i32, y: i32, size: f32, color: Rgba<u8>, text: &str) {
    if text.is_empty() {
        return;
    }
    let scale = PxScale::from(size);
    imageproc::drawing::draw_text_mut(img, color, x, y, scale, font(), text);
}

pub fn text_width(size: f32, text: &str) -> u32 {
    let scale = PxScale::from(size);
    imageproc::drawing::text_size(scale, font(), text).0
}

#[allow(clippy::too_many_arguments)]
pub fn draw_wrapped(
    img: &mut RgbaImage,
    x: i32,
    y: i32,
    max_width: u32,
    size: f32,
    color: Rgba<u8>,
    text: &str,
    max_lines: usize,
) -> i32 {
    let mut line_y = y;
    let mut lines = 0;
    for paragraph in text.lines() {
        let mut current = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if text_width(size, &candidate) > max_width && !current.is_empty() {
                draw_text(img, x, line_y, size, color, &current);
                line_y += (size * 1.35) as i32;
                lines += 1;
                if lines >= max_lines {
                    return line_y;
                }
                current = word.to_string();
            } else {
                current = candidate;
            }
        }
        if !current.is_empty() && lines < max_lines {
            draw_text(img, x, line_y, size, color, &current);
            line_y += (size * 1.35) as i32;
            lines += 1;
        }
        if lines >= max_lines {
            break;
        }
    }
    line_y
}

pub fn draw_avatar(
    img: &mut RgbaImage,
    avatar: &RgbaImage,
    center_x: i32,
    center_y: i32,
    diameter: u32,
    ring: Option<Rgba<u8>>,
) {
    let resized = image::imageops::resize(
        avatar,
        diameter,
        diameter,
        image::imageops::FilterType::Triangle,
    );
    let r = diameter as f32 / 2.0;
    for py in 0..diameter {
        for px in 0..diameter {
            let dx = px as f32 + 0.5 - r;
            let dy = py as f32 + 0.5 - r;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= r {
                let src = resized.get_pixel(px, py);
                let target = img.get_pixel_mut(
                    (center_x - diameter as i32 / 2 + px as i32).clamp(0, img.width() as i32 - 1)
                        as u32,
                    (center_y - diameter as i32 / 2 + py as i32).clamp(0, img.height() as i32 - 1)
                        as u32,
                );
                *target = *src;
            } else if let Some(ring) = ring
                && dist <= r + 5.0
            {
                blend_pixel(
                    img,
                    center_x - diameter as i32 / 2 + px as i32,
                    center_y - diameter as i32 / 2 + py as i32,
                    ring,
                );
            }
        }
    }
}

pub fn draw_card_background(width: u32, height: u32, accent: u32) -> RgbaImage {
    let mut img = canvas(width, height, 0x15121F, 0x0E0C16);
    fill_rounded(
        &mut img,
        18,
        18,
        width - 36,
        height - 36,
        26,
        Rgba([30, 26, 46, 235]),
    );
    fill_rounded(&mut img, 18, 18, 8, height - 36, 4, rgba(accent, 255));
    fill_rounded(
        &mut img,
        width as i32 - 190,
        34,
        150,
        34,
        17,
        rgba(accent, 65),
    );
    img
}

pub fn encode_png(img: &RgbaImage) -> Vec<u8> {
    let mut out = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new_with_quality(
        &mut out,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Adaptive,
    );
    let _ = encoder.write_image(
        img.as_raw(),
        img.width(),
        img.height(),
        image::ExtendedColorType::Rgba8,
    );
    out
}

pub fn accent() -> u32 {
    crate::ui::colors().brand
}

pub fn composite_pixel(img: &mut RgbaImage, x: i32, y: i32, color: Rgba<u8>, coverage: f32) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
        return;
    }
    let src_a = (color[3] as f32 / 255.0) * coverage.clamp(0.0, 1.0);
    if src_a <= 0.0 {
        return;
    }
    let px = img.get_pixel_mut(x as u32, y as u32);
    let dst_a = px[3] as f32 / 255.0;
    let out_a = src_a + dst_a * (1.0 - src_a);
    if out_a <= 0.0 {
        return;
    }
    for i in 0..3 {
        let src = color[i] as f32;
        let dst = px[i] as f32;
        px[i] = ((src * src_a + dst * dst_a * (1.0 - src_a)) / out_a).round() as u8;
    }
    px[3] = (out_a * 255.0).round() as u8;
}

pub fn text_width_baseline(size: f32, text: &str, bold: bool) -> u32 {
    if text.is_empty() {
        return 0;
    }
    let scale = PxScale::from(size);
    let scaled = font().as_scaled(scale);
    let mut width = 0.0f32;
    let mut last: Option<ab_glyph::GlyphId> = None;
    for ch in text.chars() {
        let id = scaled.glyph_id(ch);
        if let Some(prev) = last {
            width += scaled.kern(prev, id);
        }
        last = Some(id);
        width += scaled.h_advance(id);
    }
    width.ceil() as u32 + u32::from(bold)
}

pub fn draw_text_baseline(
    img: &mut RgbaImage,
    x: i32,
    baseline_y: i32,
    size: f32,
    color: Rgba<u8>,
    text: &str,
    bold: bool,
) {
    if text.is_empty() {
        return;
    }
    let face = font();
    let scale = PxScale::from(size);
    let scaled = face.as_scaled(scale);
    let mut cursor = x as f32;
    let mut last: Option<ab_glyph::GlyphId> = None;
    for ch in text.chars() {
        let id = scaled.glyph_id(ch);
        if let Some(prev) = last {
            cursor += scaled.kern(prev, id);
        }
        last = Some(id);
        let glyph = id.with_scale_and_position(scale, point(cursor, baseline_y as f32));
        if let Some(outlined) = scaled.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, coverage| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                composite_pixel(img, px, py, color, coverage);
            });
        }
        cursor += scaled.h_advance(id);
    }
    if bold {
        draw_text_baseline(img, x + 1, baseline_y, size, color, text, false);
    }
}

fn inside_rounded(ix: i32, iy: i32, w: i32, h: i32, radius: i32) -> bool {
    if ix < 0 || iy < 0 || ix >= w || iy >= h {
        return false;
    }
    let r = radius.min(w / 2).min(h / 2);
    let cx = if ix < r {
        r
    } else if ix >= w - r {
        w - r - 1
    } else {
        ix
    };
    let cy = if iy < r {
        r
    } else if iy >= h - r {
        h - r - 1
    } else {
        iy
    };
    let dx = (ix - cx) as f32;
    let dy = (iy - cy) as f32;
    dx * dx + dy * dy <= (r as f32 + 0.5).powi(2)
}

#[allow(clippy::too_many_arguments)]
pub fn fill_rounded_gradient(
    img: &mut RgbaImage,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    radius: u32,
    start: Rgba<u8>,
    end: Rgba<u8>,
) {
    let width = w as i32;
    let height = h as i32;
    let radius = radius as i32;
    for py in 0..height {
        for px in 0..width {
            if !inside_rounded(px, py, width, height, radius) {
                continue;
            }
            let t = if width <= 1 {
                0.0
            } else {
                px as f32 / (width - 1) as f32
            };
            let color = Rgba([
                (start[0] as f32 + (end[0] as f32 - start[0] as f32) * t).round() as u8,
                (start[1] as f32 + (end[1] as f32 - start[1] as f32) * t).round() as u8,
                (start[2] as f32 + (end[2] as f32 - start[2] as f32) * t).round() as u8,
                (start[3] as f32 + (end[3] as f32 - start[3] as f32) * t).round() as u8,
            ]);
            composite_pixel(img, x + px, y + py, color, 1.0);
        }
    }
}

pub fn fill_rounded_card(
    img: &mut RgbaImage,
    width: u32,
    height: u32,
    radius: u32,
    top_left: u32,
    bottom_right: u32,
    border: Rgba<u8>,
) {
    let w = width as i32;
    let h = height as i32;
    let r = radius as i32;
    let start = rgba(top_left, 255);
    let end = rgba(bottom_right, 255);
    let denom = (w as f32 - 1.0).powi(2) + (h as f32 - 1.0).powi(2);
    for y in 0..h {
        for x in 0..w {
            if !inside_rounded(x, y, w, h, r) {
                continue;
            }
            let t = if denom <= 0.0 {
                0.0
            } else {
                ((x as f32) * (w as f32 - 1.0) + (y as f32) * (h as f32 - 1.0)) / denom
            }
            .clamp(0.0, 1.0);
            let color = Rgba([
                (start[0] as f32 + (end[0] as f32 - start[0] as f32) * t).round() as u8,
                (start[1] as f32 + (end[1] as f32 - start[1] as f32) * t).round() as u8,
                (start[2] as f32 + (end[2] as f32 - start[2] as f32) * t).round() as u8,
                255,
            ]);
            img.put_pixel(x as u32, y as u32, color);
        }
    }
    stroke_rounded_rect(
        img,
        1,
        1,
        width - 2,
        height - 2,
        radius.saturating_sub(1),
        2,
        border,
    );
}

pub fn fill_ellipse_blend(
    img: &mut RgbaImage,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    color: Rgba<u8>,
) {
    if rx <= 0.0 || ry <= 0.0 {
        return;
    }
    let min_x = (cx - rx - 1.0).floor() as i32;
    let max_x = (cx + rx + 1.0).ceil() as i32;
    let min_y = (cy - ry - 1.0).floor() as i32;
    let max_y = (cy + ry + 1.0).ceil() as i32;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let nx = (x as f32 + 0.5 - cx) / rx;
            let ny = (y as f32 + 0.5 - cy) / ry;
            let dist = (nx * nx + ny * ny).sqrt();
            if dist <= 1.02 {
                let edge = ((1.02 - dist) * rx.min(ry).max(1.0)).clamp(0.0, 1.0);
                composite_pixel(img, x, y, color, edge);
            }
        }
    }
}

pub fn stroke_circle(
    img: &mut RgbaImage,
    cx: f32,
    cy: f32,
    radius: f32,
    thickness: f32,
    color: Rgba<u8>,
) {
    let outer = radius + thickness / 2.0;
    let inner = (radius - thickness / 2.0).max(0.0);
    let min_x = (cx - outer - 1.0).floor() as i32;
    let max_x = (cx + outer + 1.0).ceil() as i32;
    let min_y = (cy - outer - 1.0).floor() as i32;
    let max_y = (cy + outer + 1.0).ceil() as i32;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let cov = (outer - dist + 0.5).clamp(0.0, 1.0) * (dist - inner + 0.5).clamp(0.0, 1.0);
            if cov > 0.0 {
                composite_pixel(img, x, y, color, cov);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn stroke_rounded_rect(
    img: &mut RgbaImage,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    radius: u32,
    thickness: u32,
    color: Rgba<u8>,
) {
    let width = w as i32;
    let height = h as i32;
    let outer_r = radius as i32;
    let inner_r = (radius as i32 - thickness as i32).max(0);
    for py in 0..=height {
        for px in 0..=width {
            let outer = inside_rounded(px, py, width, height, outer_r);
            let inner = inside_rounded(
                px - thickness as i32,
                py - thickness as i32,
                width - 2 * thickness as i32,
                height - 2 * thickness as i32,
                inner_r,
            );
            if outer && !inner {
                composite_pixel(img, x + px, y + py, color, 1.0);
            }
        }
    }
}

pub fn draw_avatar_masked(
    img: &mut RgbaImage,
    avatar: &RgbaImage,
    left: i32,
    top: i32,
    diameter: u32,
) {
    let resized = image::imageops::resize(
        avatar,
        diameter,
        diameter,
        image::imageops::FilterType::Triangle,
    );
    let r = diameter as f32 / 2.0;
    for py in 0..diameter {
        for px in 0..diameter {
            let dx = px as f32 + 0.5 - r;
            let dy = py as f32 + 0.5 - r;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= r {
                let cov = (r - dist + 0.5).clamp(0.0, 1.0);
                let src = resized.get_pixel(px, py);
                let alpha = (src[3] as f32 / 255.0) * cov;
                let color = Rgba([src[0], src[1], src[2], 255]);
                composite_pixel(img, left + px as i32, top + py as i32, color, alpha);
            }
        }
    }
}
