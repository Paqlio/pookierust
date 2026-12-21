pub const SPECIAL_PERCENT: i32 = 1000;

pub fn is_special_pair(names_a: &[String], names_b: &[String]) -> bool {
    (has(names_a, "paqlio") && has(names_b, "maqio"))
        || (has(names_a, "maqio") && has(names_b, "paqlio"))
}

pub fn random_percent() -> i32 {
    rand::random_range(0..=100)
}

pub fn ship_name(a: &str, b: &str) -> String {
    if a.trim().is_empty() {
        return b.to_string();
    }
    if b.trim().is_empty() {
        return a.to_string();
    }
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let a_part = a_chars.len().div_ceil(2);
    let b_start = b_chars.len() / 2;
    let mut combined: String = a_chars[..a_part.max(1).min(a_chars.len())].iter().collect();
    combined.extend(&b_chars[b_start.min(b_chars.len())..]);
    combined.chars().take(24).collect()
}

fn has(names: &[String], expected: &str) -> bool {
    names
        .iter()
        .any(|name| name.trim().to_lowercase() == expected)
}
