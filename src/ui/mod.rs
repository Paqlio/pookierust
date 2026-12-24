pub mod assets;
pub mod card;
pub mod charts;
pub mod panel;
pub mod render;
pub mod wrapped;

pub use assets as Assets;
pub use panel::{
    Panel, bar, bar_values, button, link_button, parse_color, relative_time, simple_panel,
    timestamp, trim, trim_utf16,
};

use serenity::all::Colour;

use crate::config::{Settings, brand_display_name};

#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub brand: u32,
    pub success: u32,
    pub warning: u32,
    pub danger: u32,
    pub muted: u32,
}

impl Colors {
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            brand: parse_color(&settings.brand_primary, 0xEE266F),
            success: parse_color(&settings.brand_success, 0x2F7D57),
            warning: parse_color(&settings.brand_warning, 0xB07D2B),
            danger: parse_color(&settings.brand_danger, 0xA24444),
            muted: parse_color(&settings.brand_muted, 0x4B5563),
        }
    }

    pub fn colour(value: u32) -> Colour {
        Colour::new(value)
    }
}

pub fn colors() -> Colors {
    Colors::from_settings(&crate::config_shared())
}

pub fn brand(title: impl Into<String>) -> Panel {
    Panel::new(title, colors().brand)
}

pub fn info(title: impl Into<String>) -> Panel {
    Panel::new(title, colors().brand)
}

pub fn success(title: impl Into<String>) -> Panel {
    Panel::new(title, colors().success)
}

pub fn warn(title: impl Into<String>) -> Panel {
    Panel::new(title, colors().warning)
}

pub fn error(title: impl Into<String>) -> Panel {
    Panel::new(title, colors().danger)
}

pub fn muted(title: impl Into<String>) -> Panel {
    Panel::new(title, colors().muted)
}

pub fn error_panel(title: &str, text: &str) -> Panel {
    error(title).text(text).footer()
}

pub fn success_panel(title: &str, text: &str) -> Panel {
    success(title).text(text).footer()
}

pub fn warning_panel(title: &str, text: &str) -> Panel {
    warn(title).text(text).footer()
}

pub fn cooldown_panel(seconds: u64) -> Panel {
    warn("Chwilkę!")
        .text(format!("Kolejna próba będzie możliwa za **{seconds} s**."))
        .footer()
}

pub fn no_permission_panel(permission: Option<&str>) -> Panel {
    let mut panel = error("Brak uprawnień");
    if let Some(permission) = permission.filter(|value| !value.trim().is_empty()) {
        panel = panel.text(format!("Wymagane uprawnienie: **{permission}**."));
    } else {
        panel = panel.text("Nie masz wystarczających uprawnień do wykonania tej operacji.");
    }
    panel.footer()
}

pub fn no_results_panel(title: &str, hint: &str) -> Panel {
    warn(title).text(hint).footer()
}

pub fn unavailable_panel(module: &str) -> Panel {
    error("Moduł niedostępny")
        .text(format!(
            "Moduł **{module}** jest chwilowo niedostępny. Spróbuj ponownie za chwilę."
        ))
        .footer()
}

pub fn confirm_panel(title: &str, text: &str) -> Panel {
    success(title).text(text).footer()
}

pub fn loading_panel(title: &str) -> Panel {
    brand(title).text("Przetwarzam żądanie…").footer()
}

pub fn brand_name() -> String {
    brand_display_name(&crate::config_shared()).to_string()
}

pub async fn send_panel(
    ctx: &serenity::all::Context,
    command: &serenity::all::CommandInteraction,
    panel: Panel,
    ephemeral: bool,
) {
    crate::utils::interaction::reply_panel(ctx, command, panel, ephemeral).await;
}

pub async fn edit_panel(
    ctx: &serenity::all::Context,
    command: &serenity::all::CommandInteraction,
    panel: Panel,
) {
    crate::utils::interaction::edit_panel(ctx, command, panel).await;
}
