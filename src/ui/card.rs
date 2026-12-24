use std::sync::Arc;

use image::{Rgba, RgbaImage};

use super::render::{
    accent, composite_pixel, draw_avatar_masked, draw_card_background, draw_text,
    draw_text_baseline, encode_png, fill_ellipse_blend, fill_rounded, fill_rounded_card,
    fill_rounded_gradient, rgba, stroke_circle, stroke_rounded_rect, text_width_baseline,
};

fn centered_baseline(y: i32, h: i32, size: f32) -> i32 {
    y + h / 2 + (size * 0.34).round() as i32
}

#[allow(clippy::too_many_arguments)]
fn draw_centered_text(
    img: &mut RgbaImage,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    size: f32,
    color: Rgba<u8>,
    text: &str,
    bold: bool,
) {
    let width = text_width_baseline(size, text, bold) as i32;
    draw_text_baseline(
        img,
        x + (w - width) / 2,
        centered_baseline(y, h, size),
        size,
        color,
        text,
        bold,
    );
}

fn draw_right_text(
    img: &mut RgbaImage,
    right_x: i32,
    baseline_y: i32,
    size: f32,
    color: Rgba<u8>,
    text: &str,
    bold: bool,
) {
    let width = text_width_baseline(size, text, bold) as i32;
    draw_text_baseline(img, right_x - width, baseline_y, size, color, text, bold);
}

fn heart_points(cx: f32, cy: f32, s: f32) -> Vec<(f32, f32)> {
    fn cubic(
        p0: (f32, f32),
        p1: (f32, f32),
        p2: (f32, f32),
        p3: (f32, f32),
        steps: usize,
        out: &mut Vec<(f32, f32)>,
    ) {
        for index in 1..=steps {
            let t = index as f32 / steps as f32;
            let mt = 1.0 - t;
            let x = mt * mt * mt * p0.0
                + 3.0 * mt * mt * t * p1.0
                + 3.0 * mt * t * t * p2.0
                + t * t * t * p3.0;
            let y = mt * mt * mt * p0.1
                + 3.0 * mt * mt * t * p1.1
                + 3.0 * mt * t * t * p2.1
                + t * t * t * p3.1;
            out.push((x, y));
        }
    }
    let p0 = (cx, cy + s * 0.42);
    let p3 = (cx, cy - s * 0.32);
    let end = (cx, cy + s * 0.42);
    let mut points = Vec::with_capacity(100);
    points.push(p0);
    cubic(
        p0,
        (cx - s * 1.05, cy - s * 0.25),
        (cx - s * 0.45, cy - s * 0.90),
        p3,
        40,
        &mut points,
    );
    cubic(
        p3,
        (cx + s * 0.45, cy - s * 0.90),
        (cx + s * 1.05, cy - s * 0.25),
        end,
        40,
        &mut points,
    );
    points
}

fn point_in_polygon(points: &[(f32, f32)], px: f32, py: f32) -> bool {
    let mut inside = false;
    let mut j = points.len().saturating_sub(1);
    for i in 0..points.len() {
        let (xi, yi) = points[i];
        let (xj, yj) = points[j];
        if ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

type PolygonGradient = ((f32, f32), (f32, f32), Rgba<u8>, Rgba<u8>);

fn fill_polygon(
    img: &mut RgbaImage,
    points: &[(f32, f32)],
    solid: Option<Rgba<u8>>,
    gradient: Option<PolygonGradient>,
) {
    if points.is_empty() {
        return;
    }
    let min_x = points
        .iter()
        .map(|p| p.0)
        .fold(f32::INFINITY, f32::min)
        .floor() as i32
        - 1;
    let max_x = points
        .iter()
        .map(|p| p.0)
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil() as i32
        + 1;
    let min_y = points
        .iter()
        .map(|p| p.1)
        .fold(f32::INFINITY, f32::min)
        .floor() as i32
        - 1;
    let max_y = points
        .iter()
        .map(|p| p.1)
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil() as i32
        + 1;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let mut hits = 0;
            for sy in 0..3 {
                for sx in 0..3 {
                    let px = x as f32 + (sx as f32 + 0.5) / 3.0;
                    let py = y as f32 + (sy as f32 + 0.5) / 3.0;
                    if point_in_polygon(points, px, py) {
                        hits += 1;
                    }
                }
            }
            if hits == 0 {
                continue;
            }
            let coverage = hits as f32 / 9.0;
            let color = if let Some(color) = solid {
                color
            } else if let Some(((x0, y0), (x1, y1), c0, c1)) = gradient {
                let dx = x1 - x0;
                let dy = y1 - y0;
                let denom = dx * dx + dy * dy;
                let t = if denom <= 0.0 {
                    0.0
                } else {
                    (((x as f32 + 0.5) - x0) * dx + ((y as f32 + 0.5) - y0) * dy) / denom
                }
                .clamp(0.0, 1.0);
                Rgba([
                    (c0[0] as f32 + (c1[0] as f32 - c0[0] as f32) * t).round() as u8,
                    (c0[1] as f32 + (c1[1] as f32 - c0[1] as f32) * t).round() as u8,
                    (c0[2] as f32 + (c1[2] as f32 - c0[2] as f32) * t).round() as u8,
                    (c0[3] as f32 + (c1[3] as f32 - c0[3] as f32) * t).round() as u8,
                ])
            } else {
                continue;
            };
            composite_pixel(img, x, y, color, coverage);
        }
    }
}

fn fill_heart_solid(img: &mut RgbaImage, cx: f32, cy: f32, size: f32, color: Rgba<u8>) {
    let points = heart_points(cx, cy, size);
    fill_polygon(img, &points, Some(color), None);
}

fn fill_ship_avatar(
    img: &mut RgbaImage,
    x: i32,
    y: i32,
    size: u32,
    name: &str,
    avatar: Option<&Arc<RgbaImage>>,
) {
    let glow = rgba(0xEE266F, 60);
    let center_x = x as f32 + size as f32 / 2.0;
    let center_y = y as f32 + size as f32 / 2.0;
    let glow_radius = (size as f32 + 26.0) / 2.0;
    fill_ellipse_blend(img, center_x, center_y, glow_radius, glow_radius, glow);
    let inset = 8u32;
    let inner_size = size - inset * 2;
    let ix = x + inset as i32;
    let iy = y + inset as i32;
    match avatar {
        Some(avatar) => draw_avatar_masked(img, avatar, ix, iy, inner_size),
        None => {
            fill_ellipse_blend(
                img,
                ix as f32 + inner_size as f32 / 2.0,
                iy as f32 + inner_size as f32 / 2.0,
                inner_size as f32 / 2.0,
                inner_size as f32 / 2.0,
                rgba(0x1E1F22, 255),
            );
            let letter = name
                .chars()
                .next()
                .map(|ch| ch.to_uppercase().to_string())
                .unwrap_or_else(|| "?".to_string());
            draw_centered_text(
                img,
                ix,
                iy,
                inner_size as i32,
                inner_size as i32,
                88.0,
                rgba(0xC9CCD3, 255),
                &letter,
                true,
            );
        }
    }
    let pink = accent();
    stroke_circle(
        img,
        center_x,
        center_y,
        size as f32 / 2.0,
        8.0,
        rgba(pink, 255),
    );
}

pub fn render_ship(
    name_a: &str,
    name_b: &str,
    percent: i32,
    avatar_a: Option<&Arc<RgbaImage>>,
    avatar_b: Option<&Arc<RgbaImage>>,
) -> Vec<u8> {
    const W: u32 = 1000;
    const H: u32 = 440;
    let pink = accent();
    let sub = rgba(0xC9CCD3, 255);
    let white = Rgba([255, 255, 255, 255]);

    let mut img = RgbaImage::from_pixel(W, H, Rgba([0, 0, 0, 0]));
    fill_rounded_card(&mut img, W, H, 18, 0x3A2230, 0x24252A, rgba(0xEE266F, 70));

    let decor = rgba(0xFF5C96, 26);
    fill_heart_solid(&mut img, 150.0, 52.0, 16.0, decor);
    fill_heart_solid(&mut img, 858.0, 62.0, 13.0, decor);
    fill_heart_solid(&mut img, 185.0, 392.0, 12.0, decor);
    fill_heart_solid(&mut img, 826.0, 386.0, 17.0, decor);

    draw_centered_text(
        &mut img,
        0,
        26,
        W as i32,
        30,
        22.0,
        rgba(pink, 255),
        "D O P A S O W A N I E",
        true,
    );

    let size = 210u32;
    let y = 105;
    fill_ship_avatar(&mut img, 90, y, size, name_a, avatar_a);
    fill_ship_avatar(
        &mut img,
        W as i32 - 90 - size as i32,
        y,
        size,
        name_b,
        avatar_b,
    );

    let half = W as f32 / 2.0;
    fill_heart_solid(&mut img, half, 196.0, 130.0, rgba(0xEE266F, 60));
    let heart = heart_points(half, 196.0, 92.0);
    fill_polygon(
        &mut img,
        &heart,
        None,
        Some((
            (half - 60.0, 150.0),
            (half + 60.0, 260.0),
            rgba(pink, 255),
            rgba(0xFF5C96, 255),
        )),
    );

    let percent_text = format!("{percent}%");
    let mut percent_size = 76.0f32;
    while text_width_baseline(percent_size, &percent_text, true) > 360 && percent_size > 40.0 {
        percent_size -= 4.0;
    }
    let font_height = (percent_size * 1.16).round() as i32;
    draw_centered_text(
        &mut img,
        0,
        302,
        W as i32,
        font_height,
        percent_size,
        Rgba([0, 0, 0, 100]),
        &percent_text,
        true,
    );
    draw_centered_text(
        &mut img,
        0,
        300,
        W as i32,
        font_height,
        percent_size,
        white,
        &percent_text,
        true,
    );

    let mut ship_name = crate::utils::ship::ship_name(name_a, name_b);
    while text_width_baseline(30.0, &ship_name, true) > 560 && ship_name.chars().count() > 1 {
        ship_name.pop();
    }
    let pill_width = text_width_baseline(30.0, &ship_name, true) as i32 + 56;
    let pill_x = (W as i32 - pill_width) / 2;
    fill_rounded(
        &mut img,
        pill_x,
        384,
        pill_width as u32,
        40,
        20,
        rgba(pink, 34),
    );
    draw_centered_text(
        &mut img, pill_x, 384, pill_width, 40, 30.0, sub, &ship_name, true,
    );
    encode_png(&img)
}

fn trim_baseline(size: f32, text: &str, max_width: u32, bold: bool) -> String {
    if text_width_baseline(size, text, bold) <= max_width {
        return text.to_string();
    }
    let mut value: String = text.chars().collect();
    while value.chars().count() > 1 {
        value.pop();
        let candidate = format!("{value}…");
        if text_width_baseline(size, &candidate, bold) <= max_width {
            return candidate;
        }
    }
    "…".to_string()
}

fn draw_paw_alpha(img: &mut RgbaImage, x: f32, y: f32, size: f32, color: Rgba<u8>) {
    fill_ellipse_blend(img, x, y + size * 0.31, size * 0.40, size * 0.31, color);
    for offset in [-0.52f32, -0.18, 0.18, 0.52] {
        fill_ellipse_blend(
            img,
            x + offset * size,
            y - size * 0.26,
            size * 0.13,
            size * 0.16,
            color,
        );
    }
}

fn draw_paw(img: &mut RgbaImage, x: f32, y: f32, size: f32) {
    draw_paw_alpha(img, x, y, size, rgba(0xFFFFFF, 13));
}

fn font_supports(text: &str) -> bool {
    use ab_glyph::Font;
    let face = super::render::font();
    text.chars()
        .all(|ch| ch.is_whitespace() || face.glyph_id(ch).0 != 0)
}

fn format_count(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

fn rounded_contains(px: i32, py: i32, w: i32, h: i32, r: i32) -> bool {
    if px < 0 || py < 0 || px >= w || py >= h {
        return false;
    }
    let r = r.min(w / 2).min(h / 2);
    let cx = if px < r {
        r
    } else if px >= w - r {
        w - r - 1
    } else {
        px
    };
    let cy = if py < r {
        r
    } else if py >= h - r {
        h - r - 1
    } else {
        py
    };
    let dx = (px - cx) as f32;
    let dy = (py - cy) as f32;
    dx * dx + dy * dy <= (r as f32 + 0.5).powi(2)
}

fn draw_rounded_cover(
    img: &mut RgbaImage,
    source: &RgbaImage,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    radius: u32,
) {
    if source.width() == 0 || source.height() == 0 || w == 0 || h == 0 {
        return;
    }
    let scale = (w as f32 / source.width() as f32).max(h as f32 / source.height() as f32);
    let rw = ((source.width() as f32 * scale).ceil() as u32).max(w);
    let rh = ((source.height() as f32 * scale).ceil() as u32).max(h);
    let resized = image::imageops::resize(source, rw, rh, image::imageops::FilterType::Triangle);
    let offset_x = (rw - w) / 2;
    let offset_y = (rh - h) / 2;
    for py in 0..h {
        for px in 0..w {
            if !rounded_contains(px as i32, py as i32, w as i32, h as i32, radius as i32) {
                continue;
            }
            let src = resized.get_pixel(offset_x + px, offset_y + py);
            let alpha = src[3] as f32 / 255.0;
            if alpha > 0.0 {
                composite_pixel(
                    img,
                    x + px as i32,
                    y + py as i32,
                    Rgba([src[0], src[1], src[2], 255]),
                    alpha,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_collection_card(
    name: &str,
    native_name: &str,
    series: &str,
    rarity: &str,
    stars: u8,
    favourites: u64,
    value: i64,
    character_id: u64,
    status: &str,
    owner_name: Option<&str>,
    owner_avatar: Option<&RgbaImage>,
    image: Option<&Arc<RgbaImage>>,
) -> Vec<u8> {
    render_collection_card_framed(
        name,
        native_name,
        series,
        rarity,
        stars,
        favourites,
        value,
        character_id,
        status,
        owner_name,
        owner_avatar,
        image,
        None,
    )
}

fn parse_card_hex(value: &str, fallback: u32) -> u32 {
    let trimmed = value.trim().trim_start_matches('#');
    if trimmed.len() == 6 {
        u32::from_str_radix(trimmed, 16).unwrap_or(fallback)
    } else {
        fallback
    }
}

fn card_contrast_text(background: u32) -> Rgba<u8> {
    let r = ((background >> 16) & 0xFF) as f32 / 255.0;
    let g = ((background >> 8) & 0xFF) as f32 / 255.0;
    let b = (background & 0xFF) as f32 / 255.0;
    let linear = |c: f32| {
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
    if luminance > 0.42 {
        Rgba([16, 17, 25, 255])
    } else {
        Rgba([255, 255, 255, 255])
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_collection_card_framed(
    name: &str,
    native_name: &str,
    series: &str,
    rarity: &str,
    stars: u8,
    favourites: u64,
    value: i64,
    character_id: u64,
    status: &str,
    owner_name: Option<&str>,
    owner_avatar: Option<&RgbaImage>,
    image: Option<&Arc<RgbaImage>>,
    frame: Option<[u8; 3]>,
) -> Vec<u8> {
    let brand = super::brand_name();
    render_collection_card_styled(
        name,
        native_name,
        series,
        rarity,
        stars,
        favourites,
        value,
        character_id,
        status,
        owner_name,
        owner_avatar,
        image,
        frame,
        &crate::storage::collection::CardStyle::default(),
        &brand,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_collection_card_styled(
    name: &str,
    native_name: &str,
    series: &str,
    rarity: &str,
    stars: u8,
    favourites: u64,
    value: i64,
    character_id: u64,
    status: &str,
    owner_name: Option<&str>,
    owner_avatar: Option<&RgbaImage>,
    image: Option<&Arc<RgbaImage>>,
    frame: Option<[u8; 3]>,
    style: &crate::storage::collection::CardStyle,
    brand: &str,
) -> Vec<u8> {
    let style = style.sanitized();
    let W = style.width.clamp(640, 2000);
    let H = style.height.clamp(360, 1400);
    let sx = W as f32 / 1000.0;
    let sy = H as f32 / 600.0;
    let s = sx.min(sy);
    let xs = |v: f32| -> i32 { (v * sx).round() as i32 };
    let ys = |v: f32| -> i32 { (v * sy).round() as i32 };
    let fs = |v: f32| -> f32 { v * s * style.font_scale as f32 };
    let u = |v: f32| -> u32 { (v * s).round().max(1.0) as u32 };

    let default_accent = super::super::storage::collection::rarity_color(rarity);
    let rarity_style = style.rarity(rarity);
    let accent_hex = if !style.accent_color.trim().is_empty() {
        parse_card_hex(&style.accent_color, default_accent)
    } else {
        parse_card_hex(&rarity_style.accent, default_accent)
    };
    let border_hex = if !rarity_style.border.trim().is_empty() {
        parse_card_hex(&rarity_style.border, accent_hex)
    } else if !style.border_color.trim().is_empty() {
        parse_card_hex(&style.border_color, accent_hex)
    } else {
        accent_hex
    };
    let bg_default_top = 0x241A2B;
    let bg_default_bottom = 0x16141D;
    let bg_top = if !rarity_style.background_top.trim().is_empty() {
        parse_card_hex(&rarity_style.background_top, bg_default_top)
    } else {
        parse_card_hex(&style.background_top, bg_default_top)
    };
    let bg_bottom = if !rarity_style.background_bottom.trim().is_empty() {
        parse_card_hex(&rarity_style.background_bottom, bg_default_bottom)
    } else {
        parse_card_hex(&style.background_bottom, bg_default_bottom)
    };
    let surface_hex = parse_card_hex(&style.surface_color, 0x1E1F22);
    let text_hex = parse_card_hex(&style.text_color, 0xFFFFFF);
    let muted_hex = parse_card_hex(&style.muted_color, 0xC9CCD3);

    let rarity_name = super::super::storage::collection::rarity_label(rarity);
    let accent_color = rgba(accent_hex, 255);
    let border_color = rgba(border_hex, 255);
    let pink = parse_card_hex(&style.accent_color, accent());
    let sub = rgba(muted_hex, 255);
    let white = rgba(text_hex, 255);
    let track = rgba(surface_hex, 255);
    let radius = u(style.corner_radius as f32);

    let mut img = RgbaImage::from_pixel(W, H, Rgba([0, 0, 0, 0]));
    fill_rounded_card(
        &mut img,
        W,
        H,
        radius,
        bg_top,
        bg_bottom,
        rgba(border_hex, 135),
    );
    if let Some([r, g, b]) = frame {
        let frame_color = Rgba([r, g, b, 255]);
        let inset = u(7.0) as i32;
        let inner_radius = radius.saturating_sub(u(6.0));
        for y in 0..H as i32 {
            for x in 0..W as i32 {
                if rounded_contains(x, y, W as i32, H as i32, radius as i32)
                    && !rounded_contains(
                        x + inset,
                        y + inset,
                        W as i32 - inset * 2,
                        H as i32 - inset * 2,
                        inner_radius as i32,
                    )
                    && let Some(pixel) = img.get_pixel_mut_checked(x as u32, y as u32)
                {
                    *pixel = frame_color;
                }
            }
        }
    }
    if style.show_branding {
        draw_paw(&mut img, xs(930.0) as f32, ys(528.0) as f32, 44.0 * s);
        draw_paw(&mut img, xs(966.0) as f32, ys(92.0) as f32, 28.0 * s);
        let brand_text = clean_card_text(brand);
        if !brand_text.is_empty() {
            draw_text_baseline(
                &mut img,
                xs(46.0),
                ys(52.0),
                fs(15.0),
                rgba(muted_hex, 190),
                &trim_baseline(fs(15.0), &brand_text.to_uppercase(), u(300.0), true),
                true,
            );
        }
    }

    // Dynamiczny layout: lewy lub prawy portret, konfigurowalna proporcja i wysokość.
    let mut portrait_w = ((W as f32) * style.portrait_ratio as f32).round() as u32;
    portrait_w = portrait_w.clamp(u(190.0), W.saturating_sub(u(360.0)).max(u(190.0)));
    let mut portrait_h = ((portrait_w as f32) * 452.0 / 336.0).round() as u32;
    let max_portrait_h = H.saturating_sub(u(130.0)).max(u(180.0));
    if portrait_h > max_portrait_h {
        let ratio = max_portrait_h as f32 / portrait_h as f32;
        portrait_h = max_portrait_h;
        portrait_w = ((portrait_w as f32) * ratio).round().max(u(140.0) as f32) as u32;
    }
    let portrait_left = style.layout != "portrait_right";
    let portrait_x = if portrait_left {
        xs(44.0)
    } else {
        (W as i32 - xs(44.0) - portrait_w as i32).max(xs(20.0))
    };
    let portrait_y = ys(74.0);
    let (right_x, right_w) = if portrait_left {
        let rx = portrait_x + portrait_w as i32 + xs(40.0);
        (rx, (W as i32 - xs(44.0) - rx).max(u(230.0) as i32))
    } else {
        let rx = xs(44.0);
        (rx, (portrait_x - xs(40.0) - rx).max(u(230.0) as i32))
    };
    let right_w_u = right_w as u32;

    fill_rounded(
        &mut img,
        portrait_x - xs(9.0),
        portrait_y - ys(9.0),
        portrait_w + u(18.0),
        portrait_h + u(18.0),
        u(30.0),
        rgba(accent_hex, 48),
    );
    fill_rounded(
        &mut img,
        portrait_x,
        portrait_y,
        portrait_w,
        portrait_h,
        u(24.0),
        track,
    );
    if let Some(image) = image {
        draw_rounded_cover(
            &mut img,
            image,
            portrait_x,
            portrait_y,
            portrait_w,
            portrait_h,
            u(24.0),
        );
    } else {
        let letter = name
            .chars()
            .next()
            .map(|ch| ch.to_uppercase().to_string())
            .unwrap_or_else(|| "?".to_string());
        let letter_size = fs(132.0) * (portrait_w as f32 / u(336.0) as f32).min(1.4);
        let width = text_width_baseline(letter_size, &letter, true) as i32;
        draw_text_baseline(
            &mut img,
            portrait_x + (portrait_w as i32 - width) / 2,
            portrait_y + (portrait_h as f32 * 0.58) as i32,
            letter_size,
            sub,
            &letter,
            true,
        );
    }
    stroke_rounded_rect(
        &mut img,
        portrait_x - xs(4.0),
        portrait_y - ys(4.0),
        portrait_w + u(8.0),
        portrait_h + u(8.0),
        u(28.0),
        u(7.0),
        border_color,
    );

    let header_shown = style.show_rarity || style.show_stars;
    let header_y = ys(76.0);
    if style.show_rarity {
        let rarity_pill_w = u(154.0);
        fill_rounded(
            &mut img,
            right_x,
            header_y,
            rarity_pill_w,
            u(36.0),
            u(18.0),
            accent_color,
        );
        draw_centered_text(
            &mut img,
            right_x,
            header_y,
            rarity_pill_w as i32,
            u(36.0) as i32,
            fs(17.0),
            card_contrast_text(accent_hex),
            &rarity_name.to_uppercase(),
            true,
        );
    }
    if style.show_stars {
        let star_text = if font_supports("★") {
            "★".repeat(stars as usize)
        } else {
            "*".repeat(stars as usize)
        };
        let star_x = if style.show_rarity {
            right_x + u(154.0) as i32 + xs(14.0)
        } else {
            right_x
        };
        draw_text_baseline(
            &mut img,
            star_x,
            ys(102.0),
            fs(24.0),
            accent_color,
            &star_text,
            true,
        );
    }

    let name_base = if header_shown { ys(190.0) } else { ys(150.0) };
    let name_size = fs(56.0) * style.title_scale as f32;
    let name_text = trim_baseline(name_size, name, right_w_u, true);
    draw_text_baseline(
        &mut img, right_x, name_base, name_size, white, &name_text, true,
    );
    let native_trimmed = native_name.trim();
    let subtitle =
        if style.show_native_name && !native_trimmed.is_empty() && font_supports(native_trimmed) {
            native_trimmed
        } else if style.show_series {
            series
        } else {
            ""
        };
    let subtitle_base = name_base + ys(40.0);
    if !subtitle.is_empty() {
        let subtitle_size = fs(25.0) * style.body_scale as f32;
        let subtitle_text = trim_baseline(subtitle_size, subtitle, right_w_u, false);
        draw_text_baseline(
            &mut img,
            right_x,
            subtitle_base,
            subtitle_size,
            sub,
            &subtitle_text,
            false,
        );
    }

    let line_y = subtitle_base + ys(30.0);
    for x in right_x..(right_x + right_w) {
        composite_pixel(&mut img, x, line_y, rgba(0xFFFFFF, 40), 1.0);
    }

    if style.show_series {
        draw_text_baseline(
            &mut img,
            right_x,
            line_y + ys(44.0),
            fs(18.0),
            rgba(pink, 255),
            "SERIA",
            true,
        );
        let series_text = trim_baseline(fs(32.0), series, right_w_u, true);
        draw_text_baseline(
            &mut img,
            right_x,
            line_y + ys(84.0),
            fs(32.0),
            white,
            &series_text,
            true,
        );
    }

    let mut baseline_y = if style.show_series {
        line_y + ys(144.0)
    } else {
        line_y + ys(44.0)
    };
    let body_size = fs(22.0) * style.body_scale as f32;
    if style.show_favourites {
        draw_text_baseline(
            &mut img,
            right_x,
            baseline_y,
            body_size,
            sub,
            &format!("{} ulubionych na AniList", format_count(favourites)),
            false,
        );
        baseline_y += ys(36.0);
    }
    if style.show_value {
        draw_text_baseline(
            &mut img,
            right_x,
            baseline_y,
            body_size,
            sub,
            &format!(
                "Wartość kolekcjonerska: {} kryształów",
                format_count(value.max(0) as u64)
            ),
            false,
        );
        baseline_y += ys(26.0);
    }

    let chip_y = baseline_y;
    let mut chip_x = right_x;
    if style.show_id {
        let chip_w = u(150.0);
        fill_rounded(
            &mut img,
            chip_x,
            chip_y,
            chip_w,
            u(32.0),
            u(16.0),
            rgba(accent_hex, 42),
        );
        draw_centered_text(
            &mut img,
            chip_x,
            chip_y,
            chip_w as i32,
            u(32.0) as i32,
            fs(16.0),
            sub,
            &format!("#{character_id}"),
            true,
        );
        chip_x += chip_w as i32 + xs(12.0);
    }
    if style.show_status {
        let status_w = u(210.0).min((right_x + right_w - chip_x).max(u(120.0) as i32) as u32);
        fill_rounded(
            &mut img,
            chip_x,
            chip_y,
            status_w,
            u(32.0),
            u(16.0),
            rgba(0xFFFFFF, 18),
        );
        draw_centered_text(
            &mut img,
            chip_x,
            chip_y,
            status_w as i32,
            u(32.0) as i32,
            fs(15.0),
            sub,
            &trim_baseline(fs(15.0), status, status_w.saturating_sub(u(20.0)), true),
            true,
        );
    }

    if style.show_owner {
        let owner_top = (chip_y + u(32.0) as i32 + ys(12.0))
            .max(ys(500.0))
            .min((H as i32 - u(72.0) as i32).max(0));
        if let Some(owner) = owner_name {
            fill_rounded(
                &mut img,
                right_x,
                owner_top,
                right_w_u,
                u(50.0),
                u(16.0),
                rgba(bg_bottom, 175),
            );
            let mut text_x = right_x + xs(16.0);
            if let Some(avatar) = owner_avatar {
                let diameter = u(32.0);
                draw_avatar_masked(
                    &mut img,
                    avatar,
                    right_x + xs(10.0),
                    owner_top + u(9.0) as i32,
                    diameter,
                );
                text_x = right_x + xs(52.0);
            }
            draw_text_baseline(
                &mut img,
                text_x,
                owner_top + u(32.0) as i32,
                fs(19.0) * style.body_scale as f32,
                sub,
                &trim_baseline(
                    fs(19.0) * style.body_scale as f32,
                    &format!("Właściciel: {}", clean_card_text(owner)),
                    right_w_u.saturating_sub(u(60.0)),
                    true,
                ),
                true,
            );
        } else {
            draw_text_baseline(
                &mut img,
                right_x,
                owner_top + u(30.0) as i32,
                fs(18.0) * style.body_scale as f32,
                rgba(muted_hex, 175),
                "Postać dostępna do przejęcia",
                false,
            );
        }
    }
    encode_png(&img)
}

fn clean_card_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn render_postac_card(
    name: &str,
    native_name: &str,
    anime: &str,
    favourites: u64,
    character_id: u64,
    image: Option<&Arc<RgbaImage>>,
) -> Vec<u8> {
    const W: u32 = 1000;
    const H: u32 = 620;
    const PORTRAIT_X: i32 = 48;
    const PORTRAIT_Y: i32 = 78;
    const PORTRAIT_W: u32 = 300;
    const PORTRAIT_H: u32 = 464;
    const RIGHT_X: i32 = 392;
    const RIGHT_W: u32 = 544;

    let pink = accent();
    let sub = rgba(0xC9CCD3, 255);
    let white = Rgba([255, 255, 255, 255]);
    let track = rgba(0x1E1F22, 255);

    let mut img = RgbaImage::from_pixel(W, H, Rgba([0, 0, 0, 0]));
    fill_rounded_card(&mut img, W, H, 22, 0x3A2230, 0x191622, rgba(pink, 90));
    draw_paw(&mut img, 934.0, 548.0, 46.0);
    draw_paw(&mut img, 978.0, 92.0, 30.0);
    draw_paw(&mut img, 676.0, 558.0, 24.0);
    fill_heart_solid(&mut img, 906.0, 164.0, 22.0, rgba(pink, 210));
    fill_heart_solid(&mut img, 946.0, 128.0, 11.0, rgba(0xFF5C96, 175));

    fill_rounded(
        &mut img,
        PORTRAIT_X - 10,
        PORTRAIT_Y - 10,
        PORTRAIT_W + 20,
        PORTRAIT_H + 20,
        30,
        rgba(pink, 42),
    );
    fill_rounded(
        &mut img, PORTRAIT_X, PORTRAIT_Y, PORTRAIT_W, PORTRAIT_H, 24, track,
    );
    if let Some(image) = image {
        draw_rounded_cover(
            &mut img, image, PORTRAIT_X, PORTRAIT_Y, PORTRAIT_W, PORTRAIT_H, 24,
        );
    } else {
        let letter = name
            .chars()
            .next()
            .map(|ch| ch.to_uppercase().to_string())
            .unwrap_or_else(|| "?".to_string());
        let width = text_width_baseline(128.0, &letter, true) as i32;
        draw_text_baseline(
            &mut img,
            PORTRAIT_X + (PORTRAIT_W as i32 - width) / 2,
            PORTRAIT_Y + 268,
            128.0,
            sub,
            &letter,
            true,
        );
    }
    stroke_rounded_rect(
        &mut img,
        PORTRAIT_X - 4,
        PORTRAIT_Y - 4,
        PORTRAIT_W + 8,
        PORTRAIT_H + 8,
        28,
        7,
        rgba(pink, 255),
    );

    fill_rounded(&mut img, RIGHT_X, 76, 236, 38, 19, rgba(pink, 255));
    draw_centered_text(
        &mut img,
        RIGHT_X,
        76,
        236,
        38,
        18.0,
        white,
        "LOSOWA POSTAĆ ANIME",
        true,
    );
    let name_text = trim_baseline(58.0, name, RIGHT_W, true);
    draw_text_baseline(&mut img, RIGHT_X, 194, 58.0, white, &name_text, true);
    let native_trimmed = native_name.trim();
    let subtitle = if !native_trimmed.is_empty() && font_supports(native_trimmed) {
        native_trimmed
    } else {
        "Postać z AniList"
    };
    let subtitle_text = trim_baseline(26.0, subtitle, RIGHT_W, false);
    draw_text_baseline(&mut img, RIGHT_X, 236, 26.0, sub, &subtitle_text, false);

    let line_y = 270;
    for x in RIGHT_X..(RIGHT_X + RIGHT_W as i32) {
        composite_pixel(&mut img, x, line_y, rgba(0xFFFFFF, 42), 1.0);
    }

    draw_text_baseline(&mut img, RIGHT_X, 322, 20.0, rgba(pink, 255), "ANIME", true);
    let anime_text = trim_baseline(34.0, anime, RIGHT_W, true);
    draw_text_baseline(&mut img, RIGHT_X, 368, 34.0, white, &anime_text, true);

    let fav_text = format!("{} ulubionych na AniList", format_count(favourites));
    draw_text_baseline(&mut img, RIGHT_X, 436, 24.0, sub, &fav_text, false);
    fill_rounded(&mut img, RIGHT_X, 470, 170, 34, 17, rgba(pink, 34));
    draw_centered_text(
        &mut img,
        RIGHT_X,
        470,
        170,
        34,
        18.0,
        sub,
        &format!("#{character_id}"),
        true,
    );
    draw_text_baseline(
        &mut img,
        RIGHT_X,
        558,
        19.0,
        rgba(0xC9CCD3, 190),
        "Wybierz rolę przyciskami pod kartą",
        false,
    );
    encode_png(&img)
}

#[allow(clippy::too_many_arguments)]
pub fn render_rank(
    name: &str,
    handle: &str,
    text_level: i32,
    text_xp: i64,
    voice_level: i32,
    voice_xp: i64,
    rank_total: usize,
    rank_text: usize,
    rank_voice: usize,
    avatar: Option<&Arc<RgbaImage>>,
) -> Vec<u8> {
    const W: u32 = 1100;
    const H: u32 = 470;
    const LEFT: i32 = 340;
    const RIGHT: i32 = 1036;
    const SIZE: u32 = 204;

    let pink = accent();
    let sub = rgba(0xC9CCD3, 255);
    let white = Rgba([255, 255, 255, 255]);
    let track = Rgba([0x1E, 0x1F, 0x22, 255]);

    let mut img = RgbaImage::from_pixel(W, H, Rgba([0, 0, 0, 0]));
    fill_rounded_card(&mut img, W, H, 18, 0x3A2230, 0x24252A, rgba(0xEE266F, 70));
    draw_paw(&mut img, 985.0, 380.0, 52.0);
    draw_paw(&mut img, 1035.0, 90.0, 34.0);
    draw_paw(&mut img, 610.0, 430.0, 28.0);
    draw_paw(&mut img, 900.0, 425.0, 24.0);

    fill_ellipse_blend(&mut img, 174.0, 200.0, 124.0, 124.0, rgba(pink, 60));
    fill_ellipse_blend(&mut img, 174.0, 200.0, 102.0, 102.0, track);
    if let Some(avatar) = avatar {
        draw_avatar_masked(&mut img, avatar, 72, 98, SIZE);
    } else {
        let letter = name
            .chars()
            .next()
            .map(|ch| ch.to_uppercase().to_string())
            .unwrap_or_else(|| "?".to_string());
        let width = text_width_baseline(92.0, &letter, true) as i32;
        draw_text_baseline(
            &mut img,
            72 + (SIZE as i32 - width) / 2,
            226,
            92.0,
            sub,
            &letter,
            true,
        );
    }
    stroke_circle(&mut img, 174.0, 200.0, 110.0, 8.0, rgba(pink, 255));

    for x in LEFT..=RIGHT {
        composite_pixel(&mut img, x, 252, rgba(0xFFFFFF, 45), 1.0);
    }

    let rank_text_value = format!("#{rank_total}");
    let rank_width = text_width_baseline(84.0, &rank_text_value, true);
    draw_text_baseline(
        &mut img,
        RIGHT - rank_width as i32,
        168,
        84.0,
        rgba(pink, 255),
        &rank_text_value,
        true,
    );
    let max_name_width = (RIGHT - LEFT - rank_width as i32 - 24).clamp(60, 400) as u32;
    let name_trimmed = trim_baseline(52.0, name, max_name_width, true);
    draw_text_baseline(
        &mut img,
        LEFT + 2,
        166,
        52.0,
        Rgba([0, 0, 0, 110]),
        &name_trimmed,
        true,
    );
    draw_text_baseline(&mut img, LEFT, 164, 52.0, white, &name_trimmed, true);
    let handle_text = trim_baseline(26.0, &format!("@{handle}"), 400, false);
    draw_text_baseline(&mut img, LEFT, 202, 26.0, sub, &handle_text, false);

    let ranking_label = "ranking";
    let ranking_width = text_width_baseline(25.0, ranking_label, true);
    draw_text_baseline(
        &mut img,
        RIGHT - ranking_width as i32,
        204,
        25.0,
        rgba(pink, 255),
        ranking_label,
        true,
    );
    let tc_vc = format!("TC #{rank_text} · VC #{rank_voice}");
    let tc_vc_width = text_width_baseline(24.0, &tc_vc, false);
    draw_text_baseline(
        &mut img,
        RIGHT - tc_vc_width as i32,
        232,
        24.0,
        sub,
        &tc_vc,
        false,
    );

    let draw_bar = |label: &str, level: i32, xp: i64, y: i32, img: &mut RgbaImage| {
        let needed = crate::storage::xp_needed(level);
        let ratio = if needed <= 0 {
            0.0f64
        } else {
            (xp as f64 / needed as f64).clamp(0.0, 1.0)
        };
        draw_text_baseline(img, LEFT, y - 14, 28.0, white, label, true);
        let label_width = text_width_baseline(28.0, label, true);
        draw_text_baseline(
            img,
            LEFT + label_width as i32,
            y - 14,
            28.0,
            rgba(pink, 255),
            &format!("  lvl {level}"),
            true,
        );
        let value = format!("{xp} / {needed} XP ({}%)", (ratio * 100.0).round() as i64);
        let value_width = text_width_baseline(24.0, &value, false);
        draw_text_baseline(
            img,
            RIGHT - value_width as i32,
            y - 14,
            24.0,
            sub,
            &value,
            false,
        );

        let bar_width = (RIGHT - LEFT) as u32;
        fill_rounded(img, LEFT, y, bar_width, 28, 14, track);
        let fill = (bar_width as f64 * ratio).round() as u32;
        if fill > 0 {
            let radius = fill.min(14);
            fill_rounded_gradient(
                img,
                LEFT,
                y,
                fill,
                28,
                radius,
                rgba(pink, 255),
                rgba(0xFF5C96, 255),
            );
        }
    };
    draw_bar("Text chat", text_level, text_xp, 300, &mut img);
    draw_bar("Voice chat", voice_level, voice_xp, 382, &mut img);

    let total_text = format!(
        "Total: {} XP   (TC {} · VC {})",
        crate::storage::LevelEntry {
            text_level,
            text_xp,
            voice_level,
            voice_xp,
        }
        .total(),
        crate::storage::LevelEntry {
            text_level,
            text_xp,
            voice_level,
            voice_xp,
        }
        .total_text(),
        crate::storage::LevelEntry {
            text_level,
            text_xp,
            voice_level,
            voice_xp,
        }
        .total_voice(),
    );
    let total_trimmed = trim_baseline(22.0, &total_text, W - 100, false);
    let pill_width = text_width_baseline(22.0, &total_trimmed, false) + 52;
    let pill_x = (W as i32 - pill_width as i32) / 2;
    fill_rounded(&mut img, pill_x, 418, pill_width, 34, 17, rgba(pink, 30));
    let text_width = text_width_baseline(22.0, &total_trimmed, false) as i32;
    draw_text_baseline(
        &mut img,
        pill_x + (pill_width as i32 - text_width) / 2,
        441,
        22.0,
        sub,
        &total_trimmed,
        false,
    );
    encode_png(&img)
}

pub fn render_welcome(
    name: &str,
    handle: &str,
    member_count: u64,
    joined_timestamp: i64,
    avatar: Option<&Arc<RgbaImage>>,
) -> Vec<u8> {
    const W: u32 = 1100;
    const H: u32 = 380;
    const AVATAR_X: i32 = 68;
    const AVATAR_Y: i32 = 70;
    const AVATAR_SIZE: u32 = 240;
    const INNER_SIZE: u32 = AVATAR_SIZE - 16;
    const LEFT: i32 = 360;
    const RIGHT: i32 = W as i32 - 64;

    let pink = accent();
    let sub = rgba(0xC9CCD3, 255);
    let white = Rgba([255, 255, 255, 255]);
    let track = rgba(0x1E1F22, 255);

    let mut img = RgbaImage::from_pixel(W, H, Rgba([0, 0, 0, 0]));
    fill_rounded_card(&mut img, W, H, 18, 0x3A2230, 0x24252A, rgba(0xEE266F, 70));
    draw_paw_alpha(&mut img, 965.0, 315.0, 58.0, rgba(0xFFFFFF, 14));
    draw_paw_alpha(&mut img, 1035.0, 250.0, 36.0, rgba(0xFFFFFF, 14));
    draw_paw_alpha(&mut img, 890.0, 60.0, 42.0, rgba(0xFFFFFF, 14));
    draw_paw_alpha(&mut img, 630.0, 322.0, 30.0, rgba(0xFFFFFF, 14));
    draw_paw_alpha(&mut img, 505.0, 55.0, 28.0, rgba(0xFFFFFF, 14));
    fill_ellipse_blend(&mut img, 188.0, 190.0, 134.0, 134.0, rgba(0xEE266F, 55));
    fill_rounded(&mut img, LEFT, 78, 214, 36, 18, rgba(pink, 255));
    draw_centered_text(
        &mut img,
        LEFT,
        78,
        214,
        36,
        20.0,
        white,
        "NOWY CZŁONEK",
        true,
    );
    draw_text_baseline(
        &mut img,
        LEFT,
        302,
        24.0,
        sub,
        "Miłego pobytu w kawiarence!",
        false,
    );
    draw_right_text(&mut img, RIGHT, 214, 24.0, sub, "członek", false);

    let ix = AVATAR_X + 8;
    let iy = AVATAR_Y + 8;
    fill_ellipse_blend(
        &mut img,
        ix as f32 + INNER_SIZE as f32 / 2.0,
        iy as f32 + INNER_SIZE as f32 / 2.0,
        INNER_SIZE as f32 / 2.0,
        INNER_SIZE as f32 / 2.0,
        track,
    );
    match avatar {
        Some(avatar) => draw_avatar_masked(&mut img, avatar, ix, iy, INNER_SIZE),
        None => {
            let letter = name
                .chars()
                .next()
                .map(|ch| ch.to_uppercase().to_string())
                .unwrap_or_else(|| "?".to_string());
            draw_centered_text(
                &mut img,
                ix,
                iy,
                INNER_SIZE as i32,
                INNER_SIZE as i32,
                92.0,
                sub,
                &letter,
                true,
            );
        }
    }
    stroke_circle(
        &mut img,
        AVATAR_X as f32 + AVATAR_SIZE as f32 / 2.0,
        AVATAR_Y as f32 + AVATAR_SIZE as f32 / 2.0,
        AVATAR_SIZE as f32 / 2.0,
        8.0,
        rgba(pink, 255),
    );

    let counter_text = format!("#{member_count}");
    let counter_width = text_width_baseline(84.0, &counter_text, true) as i32;
    let available_width = (RIGHT - counter_width - LEFT - 32).clamp(100, 420) as u32;
    let name_trimmed = trim_baseline(58.0, name, available_width, true);
    draw_text_baseline(
        &mut img,
        LEFT + 2,
        204,
        58.0,
        Rgba([0, 0, 0, 110]),
        &name_trimmed,
        true,
    );
    draw_text_baseline(&mut img, LEFT, 202, 58.0, white, &name_trimmed, true);
    let username = trim_baseline(24.0, &format!("@{handle}"), 420, false);
    draw_text_baseline(&mut img, LEFT, 242, 24.0, sub, &username, false);

    draw_right_text(
        &mut img,
        RIGHT,
        178,
        84.0,
        rgba(pink, 255),
        &counter_text,
        true,
    );

    let joined = if joined_timestamp > 0 {
        chrono::DateTime::<chrono::Utc>::from_timestamp(joined_timestamp, 0)
            .map(|dt| {
                dt.with_timezone(&chrono_tz::Europe::Warsaw)
                    .format("%d.%m.%Y")
                    .to_string()
            })
            .unwrap_or_default()
    } else {
        chrono::Utc::now()
            .with_timezone(&chrono_tz::Europe::Warsaw)
            .format("%d.%m.%Y")
            .to_string()
    };
    draw_right_text(
        &mut img,
        RIGHT,
        352,
        24.0,
        sub,
        &format!("Dołączył(a) {joined}"),
        false,
    );
    encode_png(&img)
}

pub fn render_season_chart(
    items: &[(String, i32)],
    season_label: &str,
    year: i64,
    covers: &[Option<Arc<RgbaImage>>],
) -> Vec<u8> {
    const W: u32 = 1160;
    const H: u32 = 880;
    const COVER_W: u32 = 200;
    const COVER_H: u32 = 280;
    const COLS: i32 = 5;

    let pink = accent();
    let sub = rgba(0xC9CCD3, 255);
    let white = Rgba([255, 255, 255, 255]);
    let mut img = RgbaImage::from_pixel(W, H, Rgba([0, 0, 0, 255]));
    fill_rounded_card(&mut img, W, H, 18, 0x3A2230, 0x24252A, rgba(0xEE266F, 70));

    draw_text_baseline(
        &mut img,
        44,
        46,
        18.0,
        rgba(pink, 255),
        "S E Z O N   A N I M E",
        true,
    );
    draw_text_baseline(
        &mut img,
        44,
        92,
        38.0,
        white,
        &format!("{season_label} {year}"),
        true,
    );
    draw_text_baseline(
        &mut img,
        44,
        124,
        18.0,
        sub,
        &format!(
            "Top {} najpopularniejszych anime · źródło: AniList",
            items.len()
        ),
        false,
    );
    for x in 44..(W as i32 - 44) {
        composite_pixel(&mut img, x, 148, rgba(0xFFFFFF, 40), 1.0);
        composite_pixel(&mut img, x, 149, rgba(0xFFFFFF, 40), 1.0);
    }

    for (index, (title, score)) in items.iter().take(10).enumerate() {
        let col = index as i32 % COLS;
        let row = index as i32 / COLS;
        let x = 44 + col * (COVER_W as i32 + 24);
        let y = 176 + row * (COVER_H as i32 + 56);

        fill_rounded(
            &mut img,
            x + 4,
            y + 7,
            COVER_W,
            COVER_H,
            10,
            rgba(0x000000, 90),
        );
        draw_season_cover(
            &mut img,
            covers.get(index).and_then(|cover| cover.as_deref()),
            x,
            y,
        );
        fill_ellipse_blend(
            &mut img,
            x as f32 + 28.0,
            y as f32 + 28.0,
            18.0,
            18.0,
            rgba(pink, 255),
        );
        draw_centered_text(
            &mut img,
            x + 10,
            y + 10,
            36,
            36,
            18.0,
            white,
            &(index + 1).to_string(),
            true,
        );
        let caption = trim_baseline(19.0, title, COVER_W, true);
        draw_text_baseline(
            &mut img,
            x,
            y + COVER_H as i32 + 24,
            19.0,
            white,
            &caption,
            true,
        );
        let score_text = if *score > 0 {
            format!("{score} / 100")
        } else {
            "brak oceny".to_string()
        };
        draw_text_baseline(
            &mut img,
            x,
            y + COVER_H as i32 + 46,
            17.0,
            sub,
            &score_text,
            false,
        );
    }
    encode_png(&img)
}

fn inside_round_rect(ix: i32, iy: i32, w: i32, h: i32, radius: i32) -> bool {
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

fn draw_season_cover(img: &mut RgbaImage, cover: Option<&RgbaImage>, x: i32, y: i32) {
    const COVER_W: u32 = 200;
    const COVER_H: u32 = 280;
    match cover {
        None => {
            fill_rounded(img, x, y, COVER_W, COVER_H, 10, rgba(0x1E1F22, 255));
            draw_text_baseline(
                img,
                x + COVER_W as i32 / 2 - 12,
                y + COVER_H as i32 / 2 + 14,
                40.0,
                rgba(0xC9CCD3, 255),
                "?",
                true,
            );
        }
        Some(source) => {
            let scale = (COVER_W as f32 / source.width() as f32)
                .max(COVER_H as f32 / source.height() as f32);
            let dw = (source.width() as f32 * scale).ceil().max(1.0) as u32;
            let dh = (source.height() as f32 * scale).ceil().max(1.0) as u32;
            let resized =
                image::imageops::resize(source, dw, dh, image::imageops::FilterType::Triangle);
            let dx = x - (dw as i32 - COVER_W as i32) / 2;
            let dy = y - (dh as i32 - COVER_H as i32) / 2;
            for py in 0..COVER_H as i32 {
                for px in 0..COVER_W as i32 {
                    if !inside_round_rect(px, py, COVER_W as i32, COVER_H as i32, 10) {
                        continue;
                    }
                    let sx = (x + px - dx).clamp(0, dw as i32 - 1) as u32;
                    let sy = (y + py - dy).clamp(0, dh as i32 - 1) as u32;
                    let pixel = resized.get_pixel(sx, sy);
                    img.put_pixel((x + px) as u32, (y + py) as u32, *pixel);
                }
            }
        }
    }
    stroke_rounded_rect(img, x, y, COVER_W, COVER_H, 10, 2, rgba(0xFFFFFF, 36));
}

pub fn render_wrapped(
    title: &str,
    subtitle: &str,
    lines: &[(String, String)],
    footer: &str,
    width: u32,
    height: u32,
) -> Vec<u8> {
    let accent = accent();
    let mut img = draw_card_background(width, height, accent);
    draw_text(&mut img, 52, 46, 40.0, Rgba([255, 255, 255, 255]), title);
    draw_text(&mut img, 52, 100, 21.0, rgba(0xB8B5C8, 255), subtitle);
    let columns = if lines.len() > 6 { 2 } else { 1 };
    let rows = lines.len().div_ceil(columns);
    let col_width = (width - 104) / columns as u32;
    let row_height = if rows == 0 {
        1
    } else {
        ((height - 240) / rows as u32).max(52)
    };
    for (index, (label, value)) in lines.iter().enumerate() {
        let col = index / rows.max(1);
        let row = index % rows.max(1);
        let x = 52 + col as u32 * col_width;
        let y = 160 + row as u32 * row_height;
        draw_text(
            &mut img,
            x as i32,
            y as i32,
            19.0,
            rgba(0xB8B5C8, 255),
            label,
        );
        draw_text(
            &mut img,
            x as i32,
            y as i32 + 26,
            28.0,
            rgba(accent, 255),
            value,
        );
    }
    draw_text(
        &mut img,
        52,
        height as i32 - 64,
        17.0,
        rgba(0x8B87A0, 255),
        footer,
    );
    encode_png(&img)
}
