use serde_json::Value;
use serenity::all::{
    ButtonStyle, CreateActionRow, CreateButton, CreateContainerComponent, CreateMediaGallery,
    CreateMediaGalleryItem, CreateSection, CreateSectionAccessory, CreateSectionComponent,
    CreateSelectMenu, CreateSelectMenuKind, CreateSelectMenuOption, CreateTextDisplay,
    CreateThumbnail, CreateUnfurledMediaItem,
};

use crate::ui::{self, Panel, trim};

const MAX_COMPONENTS: usize = 30;
const MAX_GALLERY: usize = 10;
const MAX_OPTIONS: usize = 25;
const MAX_BUTTONS: usize = 5;

/// Java `String.hashCode()` equivalent (signed 32-bit over UTF-16 code units).
pub fn java_string_hash(value: &str) -> i32 {
    let mut hash: i32 = 0;
    for unit in value.encode_utf16() {
        hash = hash.wrapping_mul(31).wrapping_add(unit as i32);
    }
    hash
}

pub fn java_hash_hex(value: &str) -> String {
    format!("{:x}", java_string_hash(value) as u32)
}

fn spec_str(value: &Value, key: &str, fallback: &str) -> String {
    match value.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        _ => fallback.to_string(),
    }
}

fn valid_url(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 512 {
        return false;
    }
    let lower = trimmed.to_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

fn spec_color(spec: &Value) -> u32 {
    let raw = spec_str(spec, "accentColor", "#EE266F")
        .replace('#', "")
        .trim()
        .to_string();
    u32::from_str_radix(&raw, 16)
        .map(|value| value.min(0xFFFFFF))
        .unwrap_or(0xEE266F)
}

fn spec_button(
    spec: &Value,
    component_index: usize,
    button_index: usize,
) -> Option<CreateButton<'static>> {
    let label = trim(&spec_str(spec, "label", "Przycisk"), 80);
    let style = spec_str(spec, "style", "secondary").to_lowercase();
    let url = spec_str(spec, "url", "");
    if style == "link" {
        return valid_url(&url).then(|| CreateButton::new_link(url).label(label));
    }
    let mut custom_id = spec_str(spec, "customId", "");
    if custom_id.trim().is_empty() {
        custom_id = format!(
            "webmsg:btn:{}",
            java_hash_hex(&format!("{label}:{component_index}:{button_index}"))
        );
    }
    let mapped = match style.as_str() {
        "primary" => ButtonStyle::Primary,
        "success" => ButtonStyle::Success,
        "danger" => ButtonStyle::Danger,
        _ => ButtonStyle::Secondary,
    };
    let mut button = CreateButton::new(custom_id).label(label).style(mapped);
    if spec
        .get("disabled")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        button = button.disabled(true);
    }
    Some(button)
}

fn accessory(component: &Value) -> Option<CreateSectionAccessory<'static>> {
    let thumbnail = spec_str(component, "thumbnail", "");
    if valid_url(&thumbnail) {
        let mut value = CreateThumbnail::new(CreateUnfurledMediaItem::new(thumbnail));
        let description = spec_str(component, "thumbnailDescription", "");
        if !description.trim().is_empty() {
            value = value.description(trim(&description, 100));
        }
        return Some(CreateSectionAccessory::Thumbnail(value));
    }
    if let Some(button_spec) = component.get("button")
        && button_spec.is_object()
        && let Some(button) = spec_button(button_spec, 0, 0)
    {
        return Some(CreateSectionAccessory::Button(button));
    }
    None
}

fn select(component: &Value, index: usize) -> Option<CreateSelectMenu<'static>> {
    let mut options: Vec<CreateSelectMenuOption<'static>> = Vec::new();
    if let Some(items) = component.get("options").and_then(Value::as_array) {
        for item in items {
            if options.len() >= MAX_OPTIONS {
                break;
            }
            if !item.is_object() {
                break;
            }
            let label = trim(&spec_str(item, "label", ""), 100);
            let value = trim(&spec_str(item, "value", &label), 100);
            if label.trim().is_empty() || value.trim().is_empty() {
                continue;
            }
            let description = spec_str(item, "description", "");
            let option = if description.trim().is_empty() {
                CreateSelectMenuOption::new(label, value)
            } else {
                CreateSelectMenuOption::new(label, value).description(trim(&description, 100))
            };
            options.push(option);
        }
    }
    if options.is_empty() {
        return None;
    }
    let mut custom_id = spec_str(component, "customId", "");
    if custom_id.trim().is_empty() {
        let placeholder = spec_str(component, "placeholder", "Wybierz");
        custom_id = format!(
            "webmsg:sel:{}",
            java_hash_hex(&format!("{placeholder}:{index}"))
        );
    }
    let placeholder = trim(&spec_str(component, "placeholder", "Wybierz opcję"), 150);
    Some(
        CreateSelectMenu::new(custom_id, CreateSelectMenuKind::String { options: options.into() })
            .placeholder(placeholder),
    )
}

/// Port of Java `ComponentSpecRenderer.render(spec, withEditButton, source)`.
pub fn render_spec(spec: &Value, with_edit_button: bool, source: Option<&str>) -> Panel {
    let mut panel = Panel::new("", spec_color(spec));
    let mut count = 0usize;
    if let Some(raw) = spec.get("components").and_then(Value::as_array) {
        for element in raw {
            if count >= MAX_COMPONENTS {
                break;
            }
            count += 1;
            let Some(component) = element.as_object() else {
                break;
            };
            let value = Value::Object(component.clone());
            let kind = spec_str(&value, "type", "").to_lowercase();
            match kind.as_str() {
                "text" => {
                    let content = trim(&spec_str(&value, "content", ""), 4000);
                    if !content.trim().is_empty() {
                        panel = panel.text(content);
                    }
                }
                "separator" => {
                    let divider = match value.get("divider") {
                        Some(Value::Bool(flag)) => *flag,
                        Some(Value::String(text)) => text.eq_ignore_ascii_case("true"),
                        Some(Value::Number(number)) => number.as_i64().unwrap_or(0) != 0,
                        _ => true,
                    };
                    let spacing = spec_str(&value, "spacing", "small");
                    let large = !spacing.eq_ignore_ascii_case("small");
                    panel = match (divider, large) {
                        (true, true) => panel.large_separator(),
                        (true, false) => panel.separator(),
                        (false, true) => panel.large_spacing(),
                        (false, false) => panel.spacing(),
                    };
                }
                "section" => {
                    let content = trim(&spec_str(&value, "content", ""), 3000);
                    if content.trim().is_empty() {
                        continue;
                    }
                    match accessory(&value) {
                        Some(acc) => {
                            let section = CreateSection::new(
                                vec![CreateSectionComponent::TextDisplay(CreateTextDisplay::new(
                                    content,
                                ))],
                                acc,
                            );
                            panel = panel.component(CreateContainerComponent::Section(section));
                        }
                        None => {
                            panel = panel.text(content);
                        }
                    }
                }
                "gallery" => {
                    let mut items: Vec<CreateMediaGalleryItem<'static>> = Vec::new();
                    if let Some(raw_items) = value.get("items").and_then(Value::as_array) {
                        for item in raw_items {
                            if items.len() >= MAX_GALLERY {
                                break;
                            }
                            let url = match item {
                                Value::String(text) => text.clone(),
                                Value::Object(_) => spec_str(item, "url", ""),
                                _ => continue,
                            };
                            if !valid_url(&url) {
                                continue;
                            }
                            let mut entry = CreateMediaGalleryItem::new(
                                CreateUnfurledMediaItem::new(url),
                            );
                            if let Value::Object(_) = item {
                                let description = spec_str(item, "description", "");
                                if !description.trim().is_empty() {
                                    entry = entry.description(trim(&description, 100));
                                }
                            }
                            items.push(entry);
                        }
                    }
                    if !items.is_empty() {
                        panel = panel.component(CreateContainerComponent::MediaGallery(
                            CreateMediaGallery::new(items),
                        ));
                    }
                }
                "buttons" => {
                    let mut buttons: Vec<CreateButton<'static>> = Vec::new();
                    if let Some(raw_buttons) = value.get("buttons").and_then(Value::as_array) {
                        for item in raw_buttons {
                            if buttons.len() >= MAX_BUTTONS || !item.is_object() {
                                break;
                            }
                            if let Some(button) = spec_button(item, count, buttons.len()) {
                                buttons.push(button);
                            }
                        }
                    }
                    if !buttons.is_empty() {
                        panel = panel.buttons(buttons);
                    }
                }
                "select" => {
                    if let Some(menu) = select(&value, count) {
                        panel = panel.row(CreateActionRow::SelectMenu(menu));
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(source) = source
        && !source.trim().is_empty()
        && spec
            .get("panelNotice")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        panel = panel.small(trim(source, 200));
    }
    if with_edit_button
        && spec
            .get("editButton")
            .and_then(Value::as_bool)
            .unwrap_or(true)
    {
        panel = panel.component(CreateContainerComponent::ActionRow(CreateActionRow::Buttons(
            vec![ui::button("broadcast_edit", "Edytuj", ButtonStyle::Secondary)].into(),
        )));
    }
    if spec
        .get("spoiler")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        panel = panel.spoiler(true);
    }
    panel
}

/// Convenience wrapper matching the Java 2-argument overload.
pub fn render(spec: &Value, with_edit_button: bool) -> Panel {
    render_spec(spec, with_edit_button, None)
}

/// Backwards-compatible alias used by existing announcement code.
pub fn render_spec_panel(spec: &Value, source: &str, with_edit_button: bool) -> Panel {
    render_spec(spec, with_edit_button, Some(source))
}
