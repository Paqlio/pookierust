use image::Rgba;

use super::render::{accent, canvas, draw_text, encode_png, fill_rounded, rgba};

pub use super::wrapped::{
    render_activity_chart, render_activity_heatmap, render_channel_stats_card, render_server_card,
    render_server_placeholder, render_top_users_card, render_user_card, render_user_placeholder,
};

pub fn horizontal_bars(title: &str, items: &[(String, f64)], unit: &str) -> Vec<u8> {
    let count = items.len().clamp(1, 12) as u32;
    let width = 900;
    let height = 150 + count * 46;
    let mut img = canvas(width, height, 0x15121F, 0x0E0C16);
    let accent = accent();
    draw_text(&mut img, 36, 28, 30.0, Rgba([255, 255, 255, 255]), title);
    let max = items
        .iter()
        .map(|(_, v)| *v)
        .fold(0.0_f64, f64::max)
        .max(1.0);
    for (index, (label, value)) in items.iter().take(12).enumerate() {
        let y = 96 + index as i32 * 46;
        let label: String = label.chars().take(24).collect();
        draw_text(&mut img, 36, y, 20.0, Rgba([255, 255, 255, 255]), &label);
        fill_rounded(&mut img, 260, y + 4, 520, 20, 10, Rgba([48, 42, 68, 255]));
        let filled = ((520.0 * (*value / max)) as u32).max(if *value > 0.0 { 20 } else { 0 });
        if filled > 0 {
            fill_rounded(&mut img, 260, y + 4, filled, 20, 10, rgba(accent, 255));
        }
        let text = format!("{} {}", format_number(*value), unit);
        draw_text(&mut img, 792, y, 19.0, rgba(accent, 255), &text);
    }
    encode_png(&img)
}

pub fn activity_heatmap(title: &str, days: &[(String, u64)]) -> Vec<u8> {
    let width = 900;
    let height = 300;
    let mut img = canvas(width, height, 0x15121F, 0x0E0C16);
    let accent = accent();
    draw_text(&mut img, 36, 26, 30.0, Rgba([255, 255, 255, 255]), title);
    let max = days.iter().map(|(_, v)| *v).max().unwrap_or(1).max(1);
    let cell = 16;
    let cols = days.len().min(30) as u32;
    for (index, (_, value)) in days.iter().take(30).enumerate() {
        let intensity = (*value as f64 / max as f64).clamp(0.0, 1.0);
        let x = 36 + index as u32 * (cell + 6);
        let h = (60.0 + 150.0 * intensity) as u32;
        let y = 240 - h as i32;
        fill_rounded(
            &mut img,
            x as i32,
            y,
            cell,
            h,
            4,
            rgba(accent, (60.0 + 195.0 * intensity) as u8),
        );
        if index % 5 == 0 {
            let day: String = days[index].0.chars().skip(5).take(5).collect();
            draw_text(&mut img, x as i32, 252, 14.0, rgba(0xB8B5C8, 255), &day);
        }
    }
    let _ = cols;
    encode_png(&img)
}

fn format_number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{value:.1}")
    }
}
