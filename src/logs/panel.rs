use std::path::Path;

use serenity::all::{
    ButtonStyle, CreateActionRow, CreateMediaGallery, CreateMediaGalleryItem,
    CreateUnfurledMediaItem,
};

use crate::logs::database::{AttachmentRow, StoredMessage, VersionRow};
use crate::ui::{Panel, button, link_button};

pub const DELETE_COLOR: u32 = 0xED4245;
pub const EDIT_COLOR: u32 = 0xF0B232;
pub const BULK_COLOR: u32 = 0xA855F7;
pub const INFO_COLOR: u32 = 0x5865F2;

pub const PREFIX: &str = "mlog:";

#[derive(Clone, Copy, Default)]
pub struct MessageLogPanelBuilder;

impl MessageLogPanelBuilder {
    pub fn delete(
        &self,
        stored: &StoredMessage,
        attachments: &[AttachmentRow],
        executor: Option<&str>,
        channel_name: &str,
        dashboard_url: &str,
    ) -> Panel {
        let snapshot = &stored.snapshot;
        let mut panel = Panel::new("", DELETE_COLOR).section(
            snapshot.author_avatar.as_str(),
            format!(
                "## Wiadomość usunięta\n**{}** · #{}\n-# <t:{}:F> · ID `{}`",
                escape(&snapshot.author_name),
                channel_name,
                snapshot.created_at / 1000,
                snapshot.message_id
            ),
        );

        if !snapshot.content.trim().is_empty() {
            panel = panel.separator().text(trim_text(&snapshot.content, 1800));
        }
        if !snapshot.reply_message_id.trim().is_empty() {
            let author_suffix = if snapshot.reply_author.is_empty() {
                String::new()
            } else {
                format!(" · {}", snapshot.reply_author)
            };
            panel = panel.small(format!(
                "Odpowiedź na `{}`{}",
                snapshot.reply_message_id, author_suffix
            ));
        }
        if !snapshot.sticker_json.trim().is_empty() {
            panel = panel.small(format!("Naklejki: {}", snapshot.sticker_json));
        }
        panel = panel.small(format!(
            "Usunięto: <t:{}:F> · Usunął: {} · Edycje: {}",
            stored.deleted_at / 1000,
            executor_label(executor),
            snapshot.edit_count
        ));

        let mut upload_count = 0usize;
        let mut image_names: Vec<String> = Vec::new();
        let mut file_names: Vec<String> = Vec::new();
        for row in attachments {
            let attachment = &row.attachment;
            if attachment.status != "stored" || attachment.storage_path.trim().is_empty() {
                continue;
            }
            let path = Path::new(attachment.storage_path.as_str());
            if !path.is_file() {
                continue;
            }
            if upload_count >= 6 {
                break;
            }
            let name = safe_name(&attachment.file_name);
            let Ok(bytes) = std::fs::read(path) else {
                continue;
            };
            panel = panel.add_file_bytes(&name, bytes);
            upload_count += 1;
            if is_image(&attachment.content_type, &attachment.file_name) && image_names.len() < 10 {
                image_names.push(name);
            } else if file_names.len() < 4 {
                file_names.push(name);
            }
        }
        if !image_names.is_empty() {
            let items: Vec<CreateMediaGalleryItem<'static>> = image_names
                .iter()
                .map(|name| {
                    CreateMediaGalleryItem::new(CreateUnfurledMediaItem::new(format!(
                        "attachment://{name}"
                    )))
                })
                .collect();
            panel = panel.component(serenity::all::CreateContainerComponent::MediaGallery(
                CreateMediaGallery::new(items),
            ));
        }
        for name in &file_names {
            panel = panel.file_display(name);
        }
        if attachments.is_empty() {
            panel = panel.small("Brak załączników.");
        } else if upload_count == 0 {
            panel = panel.small("Załączniki niedostępne lub pominięte.");
        }

        panel = panel.row(action_row(vec![
            button(
                format!("{PREFIX}details:{}", snapshot.message_id),
                "Szczegóły",
                ButtonStyle::Secondary,
            ),
            button(
                format!("{PREFIX}edits:{}", snapshot.message_id),
                "Historia edycji",
                ButtonStyle::Secondary,
            ),
            button(
                format!("{PREFIX}attachments:{}", snapshot.message_id),
                "Załączniki",
                ButtonStyle::Secondary,
            ),
            link_button(
                format!(
                    "https://discord.com/channels/{}/{}/{}",
                    snapshot.guild_id, snapshot.channel_id, snapshot.message_id
                ),
                "Otwórz wiadomość",
            ),
            link_button(dashboard_url, "Dashboard"),
        ]));
        panel
    }

    #[allow(clippy::too_many_arguments)]
    pub fn edit(
        &self,
        stored: &StoredMessage,
        version: i32,
        before: &str,
        after: &str,
        author: &str,
        channel_name: &str,
        attachment_diff: &str,
        dashboard_url: &str,
    ) -> Panel {
        let snapshot = &stored.snapshot;
        let now = chrono::Utc::now().timestamp();
        let mut panel = Panel::new("", EDIT_COLOR)
            .section(
                snapshot.author_avatar.as_str(),
                format!(
                    "## Wiadomość edytowana\n**{}** · #{}\n-# <t:{now}:F> · wersja {version}",
                    escape(author),
                    channel_name
                ),
            )
            .separator()
            .text(format!("**Przed**\n{}", trim_text(before, 1500)))
            .text(format!("**Po**\n{}", trim_text(after, 1500)))
            .small(format!(
                "Zmiana długości: {}",
                utf16_len(after) as i64 - utf16_len(before) as i64
            ));
        if !attachment_diff.trim().is_empty() {
            panel = panel.small(format!("Załączniki: {attachment_diff}"));
        }
        panel = panel.row(action_row(vec![
            button(
                format!("{PREFIX}edits:{}", snapshot.message_id),
                "Historia edycji",
                ButtonStyle::Secondary,
            ),
            link_button(
                format!(
                    "https://discord.com/channels/{}/{}/{}",
                    snapshot.guild_id, snapshot.channel_id, snapshot.message_id
                ),
                "Otwórz wiadomość",
            ),
            link_button(dashboard_url, "Dashboard"),
        ]));
        panel
    }

    #[allow(clippy::too_many_arguments)]
    pub fn bulk(
        &self,
        _guild_id: &str,
        channel_id: &str,
        channel_name: &str,
        count: i64,
        authors: i64,
        from: i64,
        to: i64,
        attachments: i64,
        executor: Option<&str>,
        dashboard_url: &str,
    ) -> Panel {
        Panel::new("", BULK_COLOR)
            .text("## Masowe usunięcie wiadomości")
            .text(format!(
                "**Kanał:** #{channel_name}\n**Liczba:** {count}\n**Autorzy:** {authors}"
            ))
            .text(format!(
                "**Zakres:** <t:{}:f> – <t:{}:f>\n**Załączniki:** {attachments}\n**Wykonujący:** {}",
                from / 1000,
                to / 1000,
                executor_label(executor)
            ))
            .row(action_row(vec![
                button(
                    format!("{PREFIX}bulk:{channel_id}:{from}:{to}"),
                    "Zobacz wiadomości",
                    ButtonStyle::Secondary,
                ),
                link_button(dashboard_url, "Dashboard"),
            ]))
            .row(action_row(vec![
                button(
                    format!("{PREFIX}transcript:{channel_id}:{from}:{to}:txt"),
                    "Transcript TXT",
                    ButtonStyle::Secondary,
                ),
                button(
                    format!("{PREFIX}transcript:{channel_id}:{from}:{to}:html"),
                    "Transcript HTML",
                    ButtonStyle::Secondary,
                ),
                button(
                    format!("{PREFIX}transcript:{channel_id}:{from}:{to}:json"),
                    "Transcript JSON",
                    ButtonStyle::Secondary,
                ),
            ]))
    }

    pub fn details(
        &self,
        stored: &StoredMessage,
        versions: &[VersionRow],
        attachments: &[AttachmentRow],
        channel_name: &str,
    ) -> Panel {
        let snapshot = &stored.snapshot;
        let deleted = if stored.deleted_at > 0 {
            format!("<t:{}:F>", stored.deleted_at / 1000)
        } else {
            "brak".to_string()
        };
        let mut panel = Panel::new("", INFO_COLOR)
            .section(
                snapshot.author_avatar.as_str(),
                format!(
                    "## Szczegóły wiadomości\n**{}** · #{}",
                    escape(&snapshot.author_name),
                    channel_name
                ),
            )
            .separator()
            .text(format!(
                "**ID:** `{}`\n**Autor:** <@{}>\n**Utworzono:** <t:{}:F>\n**Usunięto:** {}\n**Edycje:** {}\n**Załączniki:** {}",
                snapshot.message_id,
                snapshot.author_id,
                snapshot.created_at / 1000,
                deleted,
                snapshot.edit_count,
                attachments.len()
            ))
            .separator()
            .text(trim_text(&snapshot.content, 3000));
        if !versions.is_empty() {
            let mut history = String::from("### Historia edycji\n");
            for version in versions {
                history.push_str(&format!(
                    "- wersja {} · <t:{}:f>\n",
                    version.version,
                    version.edited_at / 1000
                ));
            }
            panel = panel.text(history);
        }
        panel
    }

    pub fn attachments(&self, _stored: &StoredMessage, attachments: &[AttachmentRow]) -> Panel {
        let mut panel = Panel::new("", INFO_COLOR)
            .text(format!("## Załączniki\n-# {} pozycji", attachments.len()));
        if attachments.is_empty() {
            panel = panel.text("Brak zapisanych załączników.");
        } else {
            let mut text = String::new();
            for row in attachments {
                let item = &row.attachment;
                text.push_str(&format!(
                    "- **{}** · {} B · {}",
                    escape(&item.file_name),
                    item.size,
                    item.status
                ));
                if !item.error.trim().is_empty() {
                    text.push_str(&format!(" · {}", item.error));
                }
                text.push('\n');
            }
            panel = panel.text(text);
        }
        panel
    }
}

pub fn action_row(buttons: Vec<serenity::all::CreateButton<'static>>) -> CreateActionRow<'static> {
    CreateActionRow::Buttons(buttons.into())
}

fn executor_label(executor: Option<&str>) -> &str {
    match executor {
        Some(value) if !value.trim().is_empty() => value,
        _ => "Nie ustalono",
    }
}

fn is_image(content_type: &str, name: &str) -> bool {
    let kind = content_type.to_ascii_lowercase();
    let lower = name.to_ascii_lowercase();
    kind.starts_with("image/")
        || lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
        || lower.ends_with(".gif")
}

pub(crate) fn safe_name(name: &str) -> String {
    if name.trim().is_empty() {
        return "attachment.bin".to_string();
    }
    let clean: String = name
        .chars()
        .map(|ch| {
            if ch == '\\' || ch == '/' || ch.is_control() {
                '_'
            } else {
                ch
            }
        })
        .collect();
    truncate_utf16_units(&clean, 100)
}

pub(crate) fn truncate_utf16_units(value: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if value.encode_utf16().count() <= max {
        return value.to_string();
    }
    let mut used = 0usize;
    let mut out = String::new();
    for ch in value.chars() {
        let units = ch.len_utf16();
        if used + units > max {
            break;
        }
        used += units;
        out.push(ch);
    }
    out
}

fn utf16_len(value: &str) -> usize {
    value.encode_utf16().count()
}

pub(crate) fn trim_text(value: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if utf16_len(value) <= max {
        return value.to_string();
    }
    let mut out = truncate_utf16_units(value, max - 1);
    out.push('…');
    out
}

pub(crate) fn escape(value: &str) -> String {
    value
        .replace('[', "(")
        .replace(']', ")")
        .replace("@everyone", "@\u{200b}everyone")
        .replace("@here", "@\u{200b}here")
}

pub(crate) fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
