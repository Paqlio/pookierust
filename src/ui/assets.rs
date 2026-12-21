use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

pub const BANNER: &[u8] = include_bytes!("../../resources/assets/banner.png");
pub const BANNER2: &[u8] = include_bytes!("../../resources/assets/banner2.png");
pub const ICON: &[u8] = include_bytes!("../../resources/assets/icon.png");
pub const FONT: &[u8] = include_bytes!("../../resources/fonts/LexendDeca.ttf");
pub const DEFAULT_CONFIG: &[u8] = include_bytes!("../../resources/config.toml");
pub const DEFAULT_QUESTIONS: &[u8] = include_bytes!("../../resources/questions.json");

pub fn extract_defaults(data_dir: &PathBuf) {
    let _ = fs::create_dir_all(data_dir);
    let legacy_config =
        data_dir.join("config.json").exists() || data_dir.join("config.yml").exists();
    if !legacy_config {
        write_if_missing(&data_dir.join("config.toml"), DEFAULT_CONFIG);
    }
    write_if_missing(&data_dir.join("questions.json"), DEFAULT_QUESTIONS);
    write_if_missing(&data_dir.join("assets/banner.png"), BANNER);
    write_if_missing(&data_dir.join("assets/banner2.png"), BANNER2);
    write_if_missing(&data_dir.join("assets/icon.png"), ICON);
    write_if_missing(&data_dir.join("fonts/LexendDeca.ttf"), FONT);
}

fn write_if_missing(path: &std::path::Path, bytes: &[u8]) {
    if path.exists() {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, bytes);
}

fn cached_asset(name: &str) -> &'static [u8] {
    static BANNER_BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    static BANNER2_BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    static ICON_BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    static FONT_BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    match name {
        "banner.png" => BANNER_BYTES.get_or_init(|| load_asset("assets/banner.png", BANNER)),
        "banner2.png" => BANNER2_BYTES.get_or_init(|| load_asset("assets/banner2.png", BANNER2)),
        "icon.png" => ICON_BYTES.get_or_init(|| load_asset("assets/icon.png", ICON)),
        "LexendDeca.ttf" => FONT_BYTES.get_or_init(|| load_asset("fonts/LexendDeca.ttf", FONT)),
        _ => &[],
    }
}

fn load_asset(relative: &str, fallback: &[u8]) -> Vec<u8> {
    let data_dir = crate::data_dir();
    fs::read(data_dir.join(relative))
        .ok()
        .filter(|data| !data.is_empty())
        .unwrap_or_else(|| fallback.to_vec())
}

pub fn asset(name: &str) -> Vec<u8> {
    cached_asset(name).to_vec()
}

pub fn banner() -> Vec<u8> {
    asset("banner.png")
}

pub fn banner2() -> Vec<u8> {
    asset("banner2.png")
}

pub fn icon() -> Vec<u8> {
    asset("icon.png")
}
