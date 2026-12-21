use std::collections::HashMap;
use std::sync::Arc;

use image::{Rgba, RgbaImage};
use serenity::all::{ButtonStyle, CreateButton};

use super::Panel;
use super::render::{
    composite_pixel, draw_avatar_masked, draw_text_baseline, encode_png, fill_ellipse_blend,
    fill_rounded, rgba, stroke_circle, stroke_rounded_rect, text_width_baseline,
};
use crate::storage::analytics::{AnalyticsSnapshot, ChannelStat, SnapshotPoint, UserStat};

// ------------------------------------------------------------------ styl / formatowanie

pub const BG_TOP: u32 = 0x3A162E;
pub const BG_BOTTOM: u32 = 0x130E18;
pub const CARD: Rgba<u8> = Rgba([0x2A, 0x18, 0x2A, 220]);
pub const CARD_SOFT: Rgba<u8> = Rgba([0xFF, 0xFF, 0xFF, 18]);
pub const TEXT_COLOR: Rgba<u8> = Rgba([0xFF, 0xF5, 0xFA, 255]);
pub const SUB_COLOR: Rgba<u8> = Rgba([0xD5, 0xC1, 0xCF, 255]);
pub const GREEN_COLOR: Rgba<u8> = Rgba([0x76, 0xD7, 0xA7, 255]);
pub const RED_COLOR: Rgba<u8> = Rgba([0xF0, 0x82, 0x9A, 255]);

pub fn pink_rgb() -> u32 {
    super::colors().brand
}

pub fn pink() -> Rgba<u8> {
    rgba(pink_rgb(), 255)
}

pub fn style_number(value: i64) -> String {
    let negative = value < 0;
    let digits = value.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    let len = digits.len();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (len - index).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(ch);
    }
    if negative { format!("-{out}") } else { out }
}

pub fn style_duration(seconds: i64) -> String {
    if seconds < 60 {
        return format!("{seconds} s");
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{minutes} min");
    }
    let hours = minutes / 60;
    let rest = minutes % 60;
    if rest == 0 {
        format!("{hours} h")
    } else {
        format!("{hours} h {rest} min")
    }
}

pub fn style_delta(current: i64, previous: i64) -> String {
    if previous <= 0 {
        return if current > 0 {
            "nowe dane".into()
        } else {
            "brak danych".into()
        };
    }
    let percent = ((current - previous) as f64 * 100.0 / previous as f64).round() as i64;
    if percent > 0 {
        format!("+{percent}%")
    } else {
        format!("{percent}%")
    }
}

pub fn style_delta_color(current: i64, previous: i64) -> Rgba<u8> {
    if previous <= 0 {
        SUB_COLOR
    } else if current >= previous {
        GREEN_COLOR
    } else {
        RED_COLOR
    }
}

pub fn personality(target: &UserStat) -> String {
    let sample = target.messages + target.voice_seconds / 60 + target.quizzes * 3;
    if sample < 20 {
        return "Nowy bywalec".to_string();
    }
    let mut total_hours = 0i64;
    let mut peak_hour = 0usize;
    let hours: Vec<i64> = (0..24)
        .map(|index| target.hours.get(index).copied().unwrap_or(0))
        .collect();
    for (index, value) in hours.iter().enumerate() {
        total_hours += *value;
        if *value > hours[peak_hour] {
            peak_hour = index;
        }
    }
    if total_hours > 0 {
        let night: i64 = hours.iter().take(6).sum();
        if night * 100 / total_hours >= 40 {
            return "Nocny marek".to_string();
        }
        if (5..=9).contains(&peak_hour) {
            return "Poranny ptaszek".to_string();
        }
    }
    if target.quizzes >= 5 && target.quiz_correct as f64 / target.quizzes as f64 >= 0.7 {
        return "Quizowy ekspert".to_string();
    }
    if target.voice_seconds > target.messages * 120 {
        return "Dusza towarzystwa".to_string();
    }
    if target.messages > target.voice_seconds / 30 {
        return "Mistrz klawiatury".to_string();
    }
    if target.active_days >= 20 {
        return "Stały bywalec".to_string();
    }
    if target.coin_flips >= 5 && target.coin_wins as f64 / target.coin_flips.max(1) as f64 >= 0.6 {
        return "Szczęściarz".to_string();
    }
    "Wszechstronny bywalec".to_string()
}

fn background(width: u32, height: u32) -> RgbaImage {
    let mut img = RgbaImage::new(width, height);
    let top = rgba(BG_TOP, 255);
    let bottom = rgba(BG_BOTTOM, 255);
    let w = width as f32 - 1.0;
    let h = height as f32 - 1.0;
    let denom = (w * w + h * h).max(1.0);
    for (x, y, pixel) in img.enumerate_pixels_mut() {
        let t = ((x as f32 * w + y as f32 * h) / denom).clamp(0.0, 1.0);
        for channel in 0..3 {
            pixel[channel] =
                (top[channel] as f32 * (1.0 - t) + bottom[channel] as f32 * t).round() as u8;
        }
        pixel[3] = 255;
    }
    for index in 0..7 {
        let cx = width as f32 - 260.0 + index as f32 * 22.0 + 110.0;
        let cy = 80.0 + index as f32 * 80.0 + 110.0;
        fill_ellipse_blend(&mut img, cx, cy, 110.0, 110.0, Rgba([255, 255, 255, 12]));
    }
    img
}

fn draw_card(img: &mut RgbaImage, x: i32, y: i32, w: u32, h: u32) {
    fill_rounded(img, x, y, w, h, 17, CARD);
    stroke_rounded_rect(
        img,
        x + 1,
        y + 1,
        w.saturating_sub(2),
        h.saturating_sub(2),
        17,
        1,
        Rgba([255, 255, 255, 22]),
    );
}

fn draw_soft_card(img: &mut RgbaImage, x: i32, y: i32, w: u32, h: u32, radius: u32) {
    fill_rounded(img, x, y, w, h, radius, CARD_SOFT);
}

fn baseline_text(
    img: &mut RgbaImage,
    x: i32,
    baseline_y: i32,
    size: f32,
    color: Rgba<u8>,
    text: &str,
) {
    draw_text_baseline(img, x, baseline_y, size, color, text, false);
}

fn baseline_bold(
    img: &mut RgbaImage,
    x: i32,
    baseline_y: i32,
    size: f32,
    color: Rgba<u8>,
    text: &str,
) {
    draw_text_baseline(img, x, baseline_y, size, color, text, true);
}

fn fit_text(text: &str, max_width: u32, size: f32, bold: bool) -> String {
    if text_width_baseline(size, text, bold) <= max_width {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while chars.len() > 1 {
        chars.pop();
        let candidate: String = chars.iter().collect::<String>() + "…";
        if text_width_baseline(size, &candidate, bold) <= max_width {
            return candidate;
        }
    }
    "…".to_string()
}

#[allow(clippy::too_many_arguments)]
fn draw_fit_text(
    img: &mut RgbaImage,
    x: i32,
    baseline_y: i32,
    size: f32,
    color: Rgba<u8>,
    text: &str,
    max_width: u32,
    bold: bool,
) {
    let fitted = fit_text(text, max_width, size, bold);
    draw_text_baseline(img, x, baseline_y, size, color, &fitted, bold);
}

fn draw_icon(img: &mut RgbaImage, image: Option<&Arc<RgbaImage>>, x: i32, y: i32, size: u32) {
    let center_x = x as f32 + size as f32 / 2.0;
    let center_y = y as f32 + size as f32 / 2.0;
    let radius = size as f32 / 2.0;
    fill_ellipse_blend(img, center_x, center_y, radius, radius, CARD);
    if let Some(image) = image {
        draw_avatar_masked(img, image, x, y, size);
    }
    stroke_circle(img, center_x, center_y, radius, 3.0, pink());
}

fn encode(img: &RgbaImage) -> Vec<u8> {
    encode_png(img)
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

fn fill_chart_area(
    img: &mut RgbaImage,
    points: &[(f32, f32)],
    top: f32,
    chart_height: f32,
    pink_rgb: u32,
) {
    if points.len() < 3 {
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
            let ratio_from_top = ((y as f32 - top) / chart_height.max(1.0)).clamp(0.0, 1.0);
            let alpha = (100.0 * (1.0 - ratio_from_top)).round() as u8;
            if alpha > 0 {
                composite_pixel(img, x, y, rgba(pink_rgb, alpha), hits as f32 / 9.0);
            }
        }
    }
}

fn draw_segment(
    img: &mut RgbaImage,
    start: (f32, f32),
    end: (f32, f32),
    thickness: f32,
    color: Rgba<u8>,
) {
    let half = thickness / 2.0;
    let min_x = (start.0.min(end.0) - half - 1.0).floor() as i32;
    let max_x = (start.0.max(end.0) + half + 1.0).ceil() as i32;
    let min_y = (start.1.min(end.1) - half - 1.0).floor() as i32;
    let max_y = (start.1.max(end.1) + half + 1.0).ceil() as i32;
    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    let len2 = dx * dx + dy * dy;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let t = if len2 <= 0.0 {
                0.0
            } else {
                (((px - start.0) * dx + (py - start.1) * dy) / len2).clamp(0.0, 1.0)
            };
            let cx = start.0 + dx * t;
            let cy = start.1 + dy * t;
            let dist = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
            let coverage = (half - dist + 0.5).clamp(0.0, 1.0);
            if coverage > 0.0 {
                composite_pixel(img, x, y, color, coverage);
            }
        }
    }
}

// ------------------------------------------------------------------ wykresy / karty

pub fn draw_activity_chart(
    img: &mut RgbaImage,
    points: &[SnapshotPoint],
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) {
    draw_card(img, x, y, width, height);
    if points.is_empty() {
        baseline_text(
            img,
            x + 24,
            y + height as i32 / 2 + 6,
            18.0,
            SUB_COLOR,
            "Brak danych aktywnosci",
        );
        return;
    }
    let max = points
        .iter()
        .map(|point| point.messages)
        .max()
        .unwrap_or(1)
        .max(1);
    let left = x as f32 + 24.0;
    let top = y as f32 + 24.0;
    let chart_width = width as f32 - 48.0;
    let chart_height = height as f32 - 54.0;
    fill_rounded(
        img,
        left as i32,
        top as i32,
        chart_width.max(1.0) as u32,
        chart_height.max(1.0) as u32,
        9,
        Rgba([255, 255, 255, 16]),
    );
    let mut coords: Vec<(f32, f32)> = Vec::with_capacity(points.len());
    for (index, point) in points.iter().enumerate() {
        let px = left
            + if points.len() == 1 {
                chart_width / 2.0
            } else {
                chart_width * index as f32 / (points.len() - 1) as f32
            };
        let ratio = point.messages as f32 / max as f32;
        let py = top + chart_height - chart_height * ratio;
        coords.push((px, py));
    }
    let bottom = top + chart_height;
    let mut area: Vec<(f32, f32)> = Vec::with_capacity(coords.len() + 2);
    area.push((coords[0].0, bottom));
    for point in &coords {
        area.push(*point);
    }
    area.push((left + chart_width, bottom));
    fill_chart_area(img, &area, top, chart_height, pink_rgb());

    let line_color = pink();
    for window in coords.windows(2) {
        draw_segment(img, window[0], window[1], 3.0, line_color);
    }
    if coords.len() == 1 {
        fill_ellipse_blend(img, coords[0].0, coords[0].1, 1.5, 1.5, line_color);
    }
    let peak = points.iter().map(|point| point.messages).max().unwrap_or(0);
    baseline_bold(
        img,
        left as i32 + 12,
        top as i32 + 22,
        16.0,
        SUB_COLOR,
        &format!("{} wiadomosci", style_number(peak)),
    );
}

pub fn render_activity_chart(points: &[SnapshotPoint], width: u32, height: u32) -> Vec<u8> {
    let mut img = RgbaImage::new(width, height);
    draw_activity_chart(&mut img, points, 0, 0, width, height);
    encode(&img)
}

pub fn draw_activity_heatmap(
    img: &mut RgbaImage,
    cells: &[Vec<i64>],
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) {
    draw_card(img, x, y, width, height);
    if cells.is_empty() || cells[0].is_empty() {
        baseline_text(
            img,
            x + 20,
            y + height as i32 / 2,
            16.0,
            SUB_COLOR,
            "Brak danych godzinowych",
        );
        return;
    }
    let rows = cells.len() as u32;
    let cols = cells[0].len() as u32;
    let max = cells
        .iter()
        .flat_map(|row| row.iter())
        .copied()
        .max()
        .unwrap_or(1)
        .max(1);
    let left = x + 20;
    let top = y + 20;
    let cell_w = ((width.saturating_sub(40)) / cols.max(1)).max(4);
    let cell_h = ((height.saturating_sub(40)) / rows.max(1)).max(4);
    let pink_rgb = pink_rgb();
    for (row_index, row) in cells.iter().enumerate() {
        for (col_index, value) in row.iter().enumerate() {
            let ratio = *value as f64 / max as f64;
            let alpha = (30.0 + ratio * 200.0).min(255.0) as u8;
            let px = left + col_index as i32 * cell_w as i32;
            let py = top + row_index as i32 * cell_h as i32;
            let w = cell_w.saturating_sub(2).max(2);
            let h = cell_h.saturating_sub(2).max(2);
            for oy in 0..h {
                for ox in 0..w {
                    composite_pixel(
                        img,
                        px + ox as i32,
                        py + oy as i32,
                        rgba(pink_rgb, alpha),
                        1.0,
                    );
                }
            }
        }
    }
}

pub fn render_activity_heatmap(cells: &[Vec<i64>], width: u32, height: u32) -> Vec<u8> {
    let mut img = RgbaImage::new(width, height);
    draw_activity_heatmap(&mut img, cells, 0, 0, width, height);
    encode(&img)
}

pub fn render_channel_stats_card(
    channels: &[ChannelStat],
    names: &HashMap<String, String>,
    voice: bool,
    width: u32,
    height: u32,
) -> Vec<u8> {
    let mut img = background(width, height);
    baseline_bold(
        &mut img,
        40,
        58,
        28.0,
        pink(),
        if voice {
            "Najpopularniejsze kanaly voice"
        } else {
            "Najpopularniejsze kanaly tekstowe"
        },
    );
    let row_height = ((height as i32 - 150) / 5).max(60);
    for (index, channel) in channels.iter().take(5).enumerate() {
        let y = 120 + index as i32 * row_height;
        draw_card(&mut img, 36, y - 28, width.saturating_sub(72), 54);
        let name = names
            .get(&channel.id)
            .cloned()
            .unwrap_or_else(|| format!("#{}", channel.id));
        let label = format!(
            "#{}  {}",
            index + 1,
            fit_text(&name, width.saturating_sub(360), 20.0, true)
        );
        baseline_bold(&mut img, 56, y + 2, 20.0, TEXT_COLOR, &label);
        let value = if voice {
            style_duration(channel.voice_seconds)
        } else {
            format!("{} wiadomosci", style_number(channel.messages))
        };
        baseline_bold(&mut img, width as i32 - 260, y + 2, 18.0, pink(), &value);
    }
    baseline_text(
        &mut img,
        36,
        height as i32 - 20,
        15.0,
        SUB_COLOR,
        "Pookie-chan  Silly Kawiarenka",
    );
    encode(&img)
}

pub fn render_top_users_card(
    users: &[UserStat],
    names: &[String],
    avatars: &[Option<Arc<RgbaImage>>],
    title: &str,
    width: u32,
    height: u32,
) -> Vec<u8> {
    let mut img = background(width, height);
    baseline_bold(&mut img, 40, 58, 30.0, pink(), title);
    let row_height = ((height as i32 - 120) / 10).max(44);
    for (index, user) in users.iter().take(10).enumerate() {
        let y = 100 + index as i32 * row_height;
        draw_card(&mut img, 36, y - 30, width.saturating_sub(72), 50);
        if let Some(avatar_slot) = avatars.get(index)
            && let Some(avatar) = avatar_slot
        {
            draw_avatar_masked(&mut img, avatar, 52, y - 20, 32);
        }
        let name = names.get(index).cloned().unwrap_or_else(|| user.id.clone());
        let label = format!(
            "#{}  {}",
            index + 1,
            fit_text(&name, width.saturating_sub(380), 18.0, true)
        );
        baseline_bold(&mut img, 98, y + 2, 18.0, TEXT_COLOR, &label);
        let value = format!("{} XP", style_number(user.total_xp()));
        baseline_bold(&mut img, width as i32 - 240, y + 2, 18.0, pink(), &value);
    }
    baseline_text(
        &mut img,
        36,
        height as i32 - 20,
        15.0,
        SUB_COLOR,
        "Pookie-chan  Silly Kawiarenka",
    );
    encode(&img)
}

pub fn render_server_placeholder(guild_name: &str, period: &str) -> Vec<u8> {
    let (width, height) = (1400, 900);
    let mut img = background(width, height);
    baseline_bold(&mut img, 80, 120, 58.0, pink(), "SILLY WRAPPED");
    baseline_bold(
        &mut img,
        80,
        240,
        44.0,
        TEXT_COLOR,
        if guild_name.trim().is_empty() {
            "Serwer"
        } else {
            guild_name
        },
    );
    baseline_text(&mut img, 80, 290, 24.0, SUB_COLOR, period);
    baseline_text(
        &mut img,
        80,
        390,
        28.0,
        SUB_COLOR,
        "Brak wystarczających danych do wygenerowania grafiki.",
    );
    baseline_text(
        &mut img,
        80,
        830,
        18.0,
        SUB_COLOR,
        "Pookie-chan • Silly Kawiarenka",
    );
    encode(&img)
}

pub fn render_server_card(
    guild_name: &str,
    icon: Option<&Arc<RgbaImage>>,
    snapshot: &AnalyticsSnapshot,
    previous: Option<&AnalyticsSnapshot>,
    top_users: &[UserStat],
    top_names: &[String],
    avatars: &[Option<Arc<RgbaImage>>],
) -> Vec<u8> {
    let (width, height) = (1400, 900);
    let mut img = background(width, height);
    baseline_bold(&mut img, 72, 100, 54.0, pink(), "SILLY WRAPPED");
    draw_fit_text(&mut img, 72, 146, 32.0, TEXT_COLOR, guild_name, 900, true);
    baseline_text(&mut img, 72, 182, 22.0, SUB_COLOR, &snapshot.period.label);
    if let Some(icon) = icon {
        draw_icon(&mut img, Some(icon), 1240, 56, 96);
    }
    tile(
        &mut img,
        "`💬`〡Wiadomości",
        &style_number(snapshot.messages),
        72,
        220,
        300,
        150,
        previous.map(|p| p.messages).unwrap_or(0),
    );
    tile(
        &mut img,
        "`🔊`〡Voice",
        &style_duration(snapshot.voice_seconds),
        392,
        220,
        300,
        150,
        previous.map(|p| p.voice_seconds).unwrap_or(0),
    );
    tile(
        &mut img,
        "`👥`〡Nowi",
        &style_number(snapshot.joins),
        712,
        220,
        260,
        150,
        previous.map(|p| p.joins).unwrap_or(0),
    );
    tile(
        &mut img,
        "`✨`〡XP",
        &style_number(snapshot.total_xp()),
        992,
        220,
        300,
        150,
        previous.map(|p| p.total_xp()).unwrap_or(0),
    );
    draw_activity_chart(&mut img, &snapshot.activity, 72, 400, 870, 290);
    draw_card(&mut img, 972, 400, 356, 290);
    baseline_bold(&mut img, 996, 438, 22.0, SUB_COLOR, "`🏆`〡TOP 3");
    for (index, user) in top_users.iter().take(3).enumerate() {
        let y = 500 + index as i32 * 62;
        if let Some(avatar_slot) = avatars.get(index)
            && let Some(avatar) = avatar_slot
        {
            draw_icon(&mut img, Some(avatar), 996, y - 34, 44);
        }
        let name = top_names
            .get(index)
            .cloned()
            .unwrap_or_else(|| format!("<@{}>", user.id));
        let medal = medal(index);
        let display = format!("{medal} {}", fit_text(&name, 190, 18.0, true));
        baseline_bold(&mut img, 1052, y - 6, 18.0, TEXT_COLOR, &display);
        baseline_text(
            &mut img,
            1052,
            y + 18,
            16.0,
            SUB_COLOR,
            &format!("{} XP", style_number(user.total_xp())),
        );
    }
    draw_soft_card(&mut img, 72, 720, 1256, 82, 13);
    let delta = match previous {
        None => "brak danych porównawczych".to_string(),
        Some(previous) => format!(
            "Wiadomości {} · Voice {} · Nowi {}",
            style_delta(snapshot.messages, previous.messages),
            style_delta(snapshot.voice_seconds, previous.voice_seconds),
            style_delta(snapshot.joins, previous.joins)
        ),
    };
    baseline_text(
        &mut img,
        98,
        770,
        20.0,
        SUB_COLOR,
        &format!("`📈`〡{delta}"),
    );
    baseline_text(
        &mut img,
        72,
        852,
        18.0,
        SUB_COLOR,
        "Pookie-chan • Silly Kawiarenka",
    );
    encode(&img)
}

#[allow(clippy::too_many_arguments)]
fn tile(
    img: &mut RgbaImage,
    label: &str,
    value: &str,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    previous: i64,
) {
    draw_card(img, x, y, w, h);
    baseline_text(img, x + 22, y + 32, 18.0, SUB_COLOR, label);
    draw_fit_text(
        img,
        x + 22,
        y + 86,
        38.0,
        pink(),
        value,
        w.saturating_sub(44),
        true,
    );
    if previous > 0 {
        baseline_text(
            img,
            x + 22,
            y + 122,
            15.0,
            SUB_COLOR,
            &format!("poprzednio: {}", style_number(previous)),
        );
    }
}

pub fn render_user_placeholder(name: &str, period: &str, reason: &str) -> Vec<u8> {
    let (width, height) = (1080, 1350);
    let mut img = background(width, height);
    baseline_bold(&mut img, 76, 100, 52.0, pink(), "MY SILLY WRAPPED");
    baseline_text(&mut img, 78, 138, 22.0, SUB_COLOR, period);
    let display_name = if name.is_empty() { "Użytkownik" } else { name };
    draw_fit_text(&mut img, 78, 360, 46.0, TEXT_COLOR, display_name, 900, true);
    baseline_text(
        &mut img,
        78,
        430,
        26.0,
        SUB_COLOR,
        if reason.is_empty() {
            "Brak danych do wygenerowania karty"
        } else {
            reason
        },
    );
    baseline_text(
        &mut img,
        78,
        1280,
        18.0,
        SUB_COLOR,
        "Pookie-chan • Silly Kawiarenka",
    );
    encode(&img)
}

pub fn render_user_card(
    name: &str,
    avatar: Option<&Arc<RgbaImage>>,
    snapshot: &AnalyticsSnapshot,
    personality: &str,
    top_text: &str,
    top_voice: &str,
) -> Vec<u8> {
    let (width, height) = (1080, 1350);
    let mut img = background(width, height);
    baseline_bold(&mut img, 76, 100, 52.0, pink(), "MY SILLY WRAPPED");
    baseline_text(&mut img, 78, 138, 22.0, SUB_COLOR, &snapshot.period.label);
    fill_ellipse_blend(&mut img, 163.0, 275.0, 85.0, 85.0, CARD);
    match avatar {
        Some(avatar) => draw_avatar_masked(&mut img, avatar, 78, 190, 170),
        None => baseline_bold(&mut img, 145, 297, 64.0, SUB_COLOR, "?"),
    }
    stroke_circle(&mut img, 163.0, 275.0, 85.0, 4.0, pink());
    draw_fit_text(&mut img, 280, 265, 42.0, TEXT_COLOR, name, 700, true);
    baseline_text(&mut img, 282, 302, 22.0, SUB_COLOR, "Silly Kawiarenka");
    baseline_bold(
        &mut img,
        282,
        338,
        20.0,
        pink(),
        &format!(
            "Pozycja w rankingu: {}",
            if snapshot.target.rank > 0 {
                format!("#{}", snapshot.target.rank)
            } else {
                "brak".to_string()
            }
        ),
    );
    user_tile(
        &mut img,
        "`💬`〡Wiadomości",
        &style_number(snapshot.target.messages),
        78,
        410,
        450,
        190,
    );
    user_tile(
        &mut img,
        "`🔊`〡Czas na voice",
        &style_duration(snapshot.target.voice_seconds),
        558,
        410,
        450,
        190,
    );
    user_tile(
        &mut img,
        "`✨`〡Zdobyte XP",
        &style_number(snapshot.target.total_xp()),
        78,
        630,
        280,
        160,
    );
    user_tile(
        &mut img,
        "`📅`〡Aktywne dni",
        &snapshot.target.active_days.to_string(),
        388,
        630,
        280,
        160,
    );
    user_tile(
        &mut img,
        "`🏆`〡Ranking",
        &if snapshot.target.rank > 0 {
            format!("#{}", snapshot.target.rank)
        } else {
            "brak".to_string()
        },
        698,
        630,
        310,
        160,
    );
    draw_soft_card(&mut img, 78, 830, 930, 100, 15);
    baseline_bold(
        &mut img,
        108,
        890,
        30.0,
        TEXT_COLOR,
        &format!("`🌸`〡{personality}"),
    );
    draw_activity_chart(&mut img, &snapshot.activity, 78, 970, 930, 250);
    let text_channel = if top_text.is_empty() {
        "brak"
    } else {
        top_text
    };
    let voice_channel = if top_voice.is_empty() {
        "brak"
    } else {
        top_voice
    };
    baseline_text(
        &mut img,
        78,
        1260,
        20.0,
        SUB_COLOR,
        &format!("`💬`〡Najczęstszy kanał: {text_channel}"),
    );
    baseline_text(
        &mut img,
        78,
        1292,
        20.0,
        SUB_COLOR,
        &format!("`🔊`〡Najczęstszy voice: {voice_channel}"),
    );
    baseline_text(
        &mut img,
        78,
        1328,
        18.0,
        SUB_COLOR,
        "Pookie-chan • Silly Kawiarenka",
    );
    encode(&img)
}

fn user_tile(img: &mut RgbaImage, label: &str, value: &str, x: i32, y: i32, w: u32, h: u32) {
    draw_card(img, x, y, w, h);
    baseline_text(img, x + 24, y + 38, 20.0, SUB_COLOR, label);
    draw_fit_text(
        img,
        x + 24,
        y + h as i32 - 32,
        46.0,
        pink(),
        value,
        w.saturating_sub(48),
        true,
    );
}

// ------------------------------------------------------------------ panele Discord (Components V2)

pub const USER_TABS: [&str; 5] = ["summary", "chat", "voice", "fun", "ranks"];
pub const USER_LABELS: [&str; 5] = ["Podsumowanie", "Czat", "Voice", "Rozrywka", "Rankingi"];
pub const SERVER_TABS: [&str; 5] = ["summary", "activity", "channels", "users", "fun"];
pub const SERVER_LABELS: [&str; 5] = [
    "Podsumowanie",
    "Aktywność",
    "Kanały",
    "Użytkownicy",
    "Rozrywka",
];

const FALLBACK_AVATAR: &str = "https://cdn.discordapp.com/embed/avatars/0.png";

pub fn panel_id(prefix: &str, owner_id: &str, expires: i64, tab: &str) -> String {
    format!("{prefix}:{owner_id}:{expires}:{tab}")
}

fn tab_buttons(
    owner_id: &str,
    expires: i64,
    selected: &str,
    tabs: &[&str],
    labels: &[&str],
    prefix: &str,
) -> Vec<CreateButton<'static>> {
    tabs.iter()
        .zip(labels.iter())
        .map(|(tab, label)| {
            let id = panel_id(prefix, owner_id, expires, tab);
            let button = CreateButton::new(id).label((*label).to_string());
            if *tab == selected {
                button.style(ButtonStyle::Primary).disabled(true)
            } else {
                button.style(ButtonStyle::Secondary)
            }
        })
        .collect()
}

fn normalize_tab<'a>(tab: &str, tabs: &[&'a str]) -> &'a str {
    tabs.iter()
        .copied()
        .find(|value| *value == tab)
        .unwrap_or(tabs[0])
}

fn medal(index: usize) -> &'static str {
    match index {
        0 => "🥇",
        1 => "🥈",
        _ => "🥉",
    }
}

fn member_name(id: &str) -> String {
    if id.trim().is_empty() {
        "Nieznany".to_string()
    } else {
        format!("`{id}`")
    }
}

fn panel_channel_name(id: Option<&str>, names: &HashMap<String, String>) -> String {
    let Some(id) = id else {
        return "brak".to_string();
    };
    if !names.contains_key(id) {
        return "brak dostępu".to_string();
    }
    names.get(id).cloned().unwrap_or_else(|| format!("<#{id}>"))
}

fn avatar_or_fallback(url: &str) -> String {
    if url.trim().is_empty() {
        FALLBACK_AVATAR.to_string()
    } else {
        url.to_string()
    }
}

fn add_top_sections(
    mut panel: Panel,
    top_users: &[UserStat],
    names: Option<&HashMap<String, String>>,
    member_avatars: &HashMap<String, String>,
    limit: usize,
) -> Panel {
    for (index, user) in top_users.iter().take(limit).enumerate() {
        let cached_avatar = member_avatars.get(&user.id);
        let name = if cached_avatar.is_some() {
            format!("<@{}>", user.id)
        } else {
            match names {
                Some(names) => names
                    .get(&user.id)
                    .cloned()
                    .unwrap_or_else(|| member_name(&user.id)),
                None => member_name(&user.id),
            }
        };
        let entry = format!(
            "### {}〡{}\n**{} XP**",
            medal(index),
            name,
            style_number(user.total_xp())
        );
        match cached_avatar {
            Some(avatar) => {
                panel = panel.section(avatar_or_fallback(avatar), entry);
            }
            None => {
                panel = panel.text(entry);
            }
        }
    }
    panel
}

fn peak_hour(snapshot: &AnalyticsSnapshot) -> String {
    let mut best_hour: Option<usize> = None;
    let mut best = 0i64;
    for (index, value) in snapshot.hourly_messages.iter().enumerate() {
        if *value > best {
            best = *value;
            best_hour = Some(index);
        }
    }
    match best_hour {
        None => "brak danych".to_string(),
        Some(hour) => format!("{hour:02}:00 · {} wiadomości", style_number(best)),
    }
}

fn activity_lines(snapshot: &AnalyticsSnapshot) -> String {
    if snapshot.activity.is_empty() {
        return "-# Brak danych aktywności dla wybranego okresu.".to_string();
    }
    let start = snapshot.activity.len().saturating_sub(10);
    let mut out = String::new();
    for point in snapshot.activity.iter().skip(start) {
        out.push_str(&format!(
            "`{}` — {} wiadomości · {}\n",
            point.date,
            style_number(point.messages),
            style_duration(point.voice_seconds)
        ));
    }
    out.trim_end_matches('\n').to_string()
}

fn channel_lines(channels: &[ChannelStat], names: &HashMap<String, String>, voice: bool) -> String {
    if channels.is_empty() {
        return "-# Brak danych.".to_string();
    }
    let mut out = String::new();
    for (index, channel) in channels.iter().take(5).enumerate() {
        if !names.contains_key(&channel.id) {
            continue;
        }
        let value = if voice {
            style_duration(channel.voice_seconds)
        } else {
            format!("{} wiadomości", style_number(channel.messages))
        };
        out.push_str(&format!(
            "`#{}`〡{} — **{}**\n",
            index + 1,
            panel_channel_name(Some(&channel.id), names),
            value
        ));
    }
    if out.is_empty() {
        "-# Brak widocznych kanałów.".to_string()
    } else {
        out.trim_end_matches('\n').to_string()
    }
}

fn user_lines(
    users: &[UserStat],
    names: &HashMap<String, String>,
    _metric: &str,
    voice: bool,
) -> String {
    if users.is_empty() {
        return "-# Brak danych.".to_string();
    }
    let mut out = String::new();
    for (index, user) in users.iter().take(10).enumerate() {
        let name = names
            .get(&user.id)
            .cloned()
            .unwrap_or_else(|| member_name(&user.id));
        let value = if voice {
            style_duration(user.voice_seconds)
        } else {
            format!("{} XP", style_number(user.total_xp()))
        };
        out.push_str(&format!("`#{}`〡{} — **{}**\n", index + 1, name, value));
    }
    out.trim_end_matches('\n').to_string()
}

fn active_lines(users: &[UserStat], names: &HashMap<String, String>) -> String {
    if users.is_empty() {
        return "-# Brak danych.".to_string();
    }
    let mut out = String::new();
    for (index, user) in users.iter().take(10).enumerate() {
        let name = names
            .get(&user.id)
            .cloned()
            .unwrap_or_else(|| member_name(&user.id));
        out.push_str(&format!(
            "`#{}`〡{} — **{} dni**\n",
            index + 1,
            name,
            user.active_days
        ));
    }
    out.trim_end_matches('\n').to_string()
}

#[allow(clippy::too_many_arguments)]
pub fn user_panel(
    snapshot: &AnalyticsSnapshot,
    previous: Option<&AnalyticsSnapshot>,
    target_name: &str,
    target_avatar: &str,
    owner_id: &str,
    expires: i64,
    tab: &str,
    channel_names: &HashMap<String, String>,
    member_avatars: &HashMap<String, String>,
) -> Panel {
    let selected = normalize_tab(tab, &USER_TABS);
    let target = &snapshot.target;
    let mut panel = super::brand("").section(
        avatar_or_fallback(target_avatar),
        format!(
            "## 🎁 Silly Wrapped\n**{}**\n`🌸`〡{}",
            target_name, snapshot.period.label
        ),
    );
    match selected {
        "chat" => {
            panel = panel
                .field(
                    "`💬`〡Wiadomości",
                    format!("**{}**", style_number(target.messages)),
                )
                .field(
                    "`📎`〡Załączniki",
                    format!("**{}**", style_number(target.attachments)),
                )
                .field(
                    "`😀`〡Reakcje wysłane",
                    format!("**{}**", style_number(target.reactions_given)),
                )
                .field(
                    "`💌`〡Reakcje otrzymane",
                    format!("**{}**", style_number(target.reactions_received)),
                )
                .field("`📅`〡Aktywne dni", format!("**{}**", target.active_days))
                .field(
                    "`📌`〡Najczęstszy kanał",
                    panel_channel_name(target.top_text_channel.as_deref(), channel_names),
                );
        }
        "voice" => {
            let average = if target.voice_sessions > 0 {
                target.voice_seconds / target.voice_sessions
            } else {
                0
            };
            panel = panel
                .field(
                    "`🔊`〡Czas na voice",
                    format!("**{}**", style_duration(target.voice_seconds)),
                )
                .field("`🎙️`〡Sesje", format!("**{}**", target.voice_sessions))
                .field("`⏱️`〡Średnia sesja", style_duration(average))
                .field(
                    "`🏔️`〡Najdłuższa sesja",
                    style_duration(target.longest_voice),
                )
                .field(
                    "`✨`〡XP voice",
                    format!("**{}**", style_number(target.voice_xp)),
                )
                .field(
                    "`📌`〡Najczęstszy voice",
                    panel_channel_name(target.top_voice_channel.as_deref(), channel_names),
                );
        }
        "fun" => {
            panel = panel
                .field("`🧠`〡Quizy", format!("**{}**", target.quizzes))
                .field(
                    "`✅`〡Poprawne odpowiedzi",
                    format!("**{}**", target.quiz_correct),
                )
                .field("`🪙`〡Rzuty monetą", format!("**{}**", target.coin_flips))
                .field("`🏆`〡Wygrane rzuty", format!("**{}**", target.coin_wins))
                .field(
                    "`🎁`〡Udział w giveawayach",
                    format!("**{}**", target.giveaway_joins),
                )
                .field(
                    "`🗳️`〡Głosy w ankietach",
                    format!("**{}**", target.poll_votes),
                )
                .field("`💡`〡Sugestie", format!("**{}**", target.suggestions))
                .field("`📨`〡Zaproszenia", format!("**{}**", target.invites));
        }
        "ranks" => {
            panel = panel
                .field(
                    "`🏅`〡Pozycja w rankingu",
                    if target.rank > 0 {
                        format!("**#{}**", target.rank)
                    } else {
                        "brak danych".to_string()
                    },
                )
                .field(
                    "`✨`〡Łączne XP",
                    format!("**{}**", style_number(target.total_xp())),
                )
                .separator();
            panel = add_top_sections(panel, &snapshot.top_xp, None, member_avatars, 3);
        }
        _ => {
            panel = panel.text(format!(
                "`💬`〡Wiadomości **{}** · `🔊`〡Voice **{}**\n`✨`〡XP **{}** · `📅`〡Aktywne dni **{}** · `🏆`〡Pozycja **{}**",
                style_number(target.messages),
                style_duration(target.voice_seconds),
                style_number(target.total_xp()),
                target.active_days,
                if target.rank > 0 {
                    format!("#{}", target.rank)
                } else {
                    "brak".to_string()
                }
            ));
            if let Some(previous) = previous {
                panel = panel.text(format!(
                    "`📊`〡Porównanie: wiadomości {} · voice {}",
                    style_delta(target.messages, previous.target.messages),
                    style_delta(target.voice_seconds, previous.target.voice_seconds)
                ));
            }
            panel = panel.separator().text("### `🏆`〡TOP 3 XP w okresie");
            panel = add_top_sections(panel, &snapshot.top_xp, None, member_avatars, 3);
        }
    }
    panel
        .separator()
        .buttons(tab_buttons(
            owner_id,
            expires,
            selected,
            &USER_TABS,
            &USER_LABELS,
            "wrapped",
        ))
        .small(if snapshot.tracking_start.trim().is_empty() {
            "Dane od: brak".to_string()
        } else {
            format!("Dane od: {}", snapshot.tracking_start)
        })
        .footer()
}

#[allow(clippy::too_many_arguments)]
pub fn server_panel(
    snapshot: &AnalyticsSnapshot,
    previous: Option<&AnalyticsSnapshot>,
    owner_id: &str,
    expires: i64,
    tab: &str,
    guild_name: &str,
    guild_icon_url: &str,
    member_count: u64,
    channel_names: &HashMap<String, String>,
    user_names: &HashMap<String, String>,
    member_avatars: &HashMap<String, String>,
) -> Panel {
    let _ = guild_name;
    let selected = normalize_tab(tab, &SERVER_TABS);
    let mut panel = super::brand("").section(
        avatar_or_fallback(guild_icon_url),
        format!(
            "## 🎁 Silly Wrapped\n**Podsumowanie serwera**\n`🌸`〡{}",
            snapshot.period.label
        ),
    );
    match selected {
        "activity" => {
            let busiest = snapshot
                .activity
                .iter()
                .max_by(|a, b| a.messages.cmp(&b.messages))
                .map(|point| {
                    format!(
                        "{} · {} wiadomości",
                        point.date,
                        style_number(point.messages)
                    )
                })
                .unwrap_or_else(|| "brak danych".to_string());
            let average = if snapshot.activity.is_empty() {
                "brak danych".to_string()
            } else {
                format!(
                    "{} wiadomości",
                    style_number(snapshot.messages / snapshot.activity.len() as i64)
                )
            };
            panel = panel
                .field(
                    "`📊`〡Aktywne dni",
                    format!("**{}**", snapshot.activity.len()),
                )
                .field("`📅`〡Najaktywniejszy dzień", busiest)
                .field("`🕒`〡Najaktywniejsza godzina", peak_hour(snapshot))
                .field("`📈`〡Średnia dzienna", average)
                .separator()
                .text(activity_lines(snapshot));
        }
        "channels" => {
            panel = panel
                .text(format!(
                    "### `💬`〡TOP kanały tekstowe\n{}",
                    channel_lines(&snapshot.text_channels, channel_names, false)
                ))
                .separator()
                .text(format!(
                    "### `🔊`〡TOP kanały głosowe\n{}",
                    channel_lines(&snapshot.voice_channels, channel_names, true)
                ));
        }
        "users" => {
            panel = panel.text("### `✨`〡Najwięcej XP");
            panel = add_top_sections(panel, &snapshot.top_xp, Some(user_names), member_avatars, 3);
            panel = panel
                .separator()
                .text(format!(
                    "### `💬`〡Najwięcej wiadomości\n{}",
                    user_lines(&snapshot.top_messages, user_names, "wiadomości", false)
                ))
                .separator()
                .text(format!(
                    "### `🔊`〡Najwięcej voice\n{}",
                    user_lines(&snapshot.top_voice, user_names, "voice", true)
                ))
                .separator()
                .text(format!(
                    "### `📅`〡Najwięcej aktywnych dni\n{}",
                    active_lines(&snapshot.top_active, user_names)
                ));
        }
        "fun" => {
            panel = panel
                .field("`🧠`〡Quizy", format!("**{}**", snapshot.quizzes))
                .field(
                    "`✅`〡Poprawne odpowiedzi",
                    format!("**{}**", snapshot.quiz_correct),
                )
                .field("`🪙`〡Rzuty monetą", format!("**{}**", snapshot.coin_flips))
                .field("`🏆`〡Wygrane rzuty", format!("**{}**", snapshot.coin_wins))
                .field("`🎁`〡Giveawaye", format!("**{}**", snapshot.giveaways))
                .field(
                    "`👥`〡Udziały w giveawayach",
                    format!("**{}**", snapshot.giveaway_joins),
                )
                .field(
                    "`🗳️`〡Głosy w ankietach",
                    format!("**{}**", snapshot.poll_votes),
                )
                .field("`💡`〡Sugestie", format!("**{}**", snapshot.suggestions))
                .field("`📨`〡Zaproszenia", format!("**{}**", snapshot.invites));
        }
        _ => {
            let net = snapshot.net_members();
            panel = panel
                .field("`👥`〡Członkowie", format!("**{}**", member_count))
                .field("`🆕`〡Nowi", format!("**{}**", snapshot.joins))
                .field("`📤`〡Wyszli", format!("**{}**", snapshot.leaves))
                .field(
                    "`📈`〡Przyrost netto",
                    format!("{}{}", if net >= 0 { "+" } else { "" }, net),
                )
                .field(
                    "`🔥`〡Aktywni użytkownicy",
                    format!("**{}**", snapshot.active_users),
                )
                .field(
                    "`💬`〡Wiadomości",
                    format!("**{}**", style_number(snapshot.messages)),
                )
                .field(
                    "`🔊`〡Voice",
                    format!("**{}**", style_duration(snapshot.voice_seconds)),
                )
                .field(
                    "`✨`〡XP",
                    format!("**{}**", style_number(snapshot.total_xp())),
                )
                .field("`🧠`〡Quizy", format!("**{}**", snapshot.quizzes));
            if let Some(previous) = previous {
                panel = panel.separator().field(
                    "`📊`〡Porównanie z poprzednim okresem",
                    format!(
                        "Wiadomości {} · Voice {} · Nowi {}",
                        style_delta(snapshot.messages, previous.messages),
                        style_delta(snapshot.voice_seconds, previous.voice_seconds),
                        style_delta(snapshot.joins, previous.joins)
                    ),
                );
            }
            panel = panel.separator().text("### `🏆`〡TOP 3 XP");
            panel = add_top_sections(panel, &snapshot.top_xp, Some(user_names), member_avatars, 3);
        }
    }
    panel
        .separator()
        .buttons(tab_buttons(
            owner_id,
            expires,
            selected,
            &SERVER_TABS,
            &SERVER_LABELS,
            "serverstats",
        ))
        .small(if snapshot.tracking_start.trim().is_empty() {
            "Dane od: brak".to_string()
        } else {
            format!("Dane od: {}", snapshot.tracking_start)
        })
        .footer()
}

pub fn published_server_panel(
    guild_name: &str,
    guild_icon_url: &str,
    snapshot: &AnalyticsSnapshot,
    previous: Option<&AnalyticsSnapshot>,
    user_names: &HashMap<String, String>,
    member_avatars: &HashMap<String, String>,
) -> Panel {
    let mut panel = super::brand("").section(
        avatar_or_fallback(guild_icon_url),
        format!(
            "## 🎁 Silly Wrapped\n**{}**\n`📖`〡{}",
            guild_name, snapshot.period.label
        ),
    );
    panel = panel
        .separator()
        .text(format!(
            "`💬`〡Wiadomości **{}** · `🔊`〡Voice **{}**\n`👥`〡Nowi członkowie **{}** · `✨`〡XP **{}**",
            style_number(snapshot.messages),
            style_duration(snapshot.voice_seconds),
            snapshot.joins,
            style_number(snapshot.total_xp())
        ))
        .separator()
        .text("### `🏆`〡TOP 3 XP");
    panel = add_top_sections(panel, &snapshot.top_xp, Some(user_names), member_avatars, 3);
    if let Some(previous) = previous {
        panel = panel.separator().text(format!(
            "`📊`〡Porównanie: wiadomości {} · voice {} · nowi {}",
            style_delta(snapshot.messages, previous.messages),
            style_delta(snapshot.voice_seconds, previous.voice_seconds),
            style_delta(snapshot.joins, previous.joins)
        ));
    }
    panel.footer()
}

pub fn channel_name(names: &HashMap<String, String>, id: Option<&str>) -> String {
    match id {
        None => "brak".to_string(),
        Some(id) => names.get(id).cloned().unwrap_or_else(|| format!("#{id}")),
    }
}
