use chrono::Utc;
use serenity::all::{
    ButtonStyle, CreateActionRow, CreateAttachment, CreateButton, CreateContainer,
    CreateContainerComponent, CreateFile, CreateMediaGallery, CreateMediaGalleryItem,
    CreateSection, CreateSectionAccessory, CreateSectionComponent, CreateSeparator,
    CreateTextDisplay, CreateThumbnail, CreateUnfurledMediaItem, SeparatorSpacingSize,
};

use crate::config::brand_display_name;

const MAX_TEXT_UNITS: usize = 4000;
const MAX_CONTAINER_COMPONENTS: usize = 40;

pub fn parse_color(value: &str, fallback: u32) -> u32 {
    let raw = value.trim().trim_start_matches('#');
    u32::from_str_radix(raw, 16)
        .map(|v| v.min(0xFFFFFF))
        .unwrap_or(fallback)
}

pub fn bar(ratio: f64) -> String {
    bar_width(ratio, 10)
}

pub fn bar_width(ratio: f64, width: usize) -> String {
    let width = width.clamp(1, 100);
    let clamped = if ratio.is_nan() {
        0.0
    } else {
        ratio.clamp(0.0, 1.0)
    };
    let filled = (clamped * width as f64).round() as usize;
    format!(
        "{}{} {}%",
        "█".repeat(filled),
        "░".repeat(width - filled),
        (clamped * 100.0).round() as i64
    )
}

pub fn bar_values(current: i64, maximum: i64) -> String {
    if maximum <= 0 {
        bar(0.0)
    } else {
        bar(current as f64 / maximum as f64)
    }
}

pub fn trim(text: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    if max == 1 {
        return ".".to_string();
    }
    let mut out: String = text.chars().take(max - 1).collect();
    out.push('.');
    out
}

pub fn trim_utf16(text: &str, max: usize) -> String {
    if text.encode_utf16().count() <= max {
        return text.to_string();
    }
    let mut used = 0;
    let mut out = String::new();
    for ch in text.chars() {
        let units = ch.len_utf16();
        if used + units > max.saturating_sub(1) {
            break;
        }
        used += units;
        out.push(ch);
    }
    out.push('.');
    out
}

pub fn timestamp() -> String {
    format!("<t:{}:f>", Utc::now().timestamp())
}

pub fn relative_time(ts: i64) -> String {
    format!("<t:{ts}:R>")
}

#[derive(Clone)]
pub struct Panel {
    color: u32,
    components: Vec<CreateContainerComponent<'static>>,
    files: Vec<CreateAttachment<'static>>,
    spoiler: bool,
}

impl Panel {
    pub fn new(title: impl Into<String>, color: u32) -> Self {
        let mut panel = Self {
            color,
            components: Vec::with_capacity(12),
            files: Vec::new(),
            spoiler: false,
        };
        let title = title.into();
        if !title.trim().is_empty() {
            panel = panel.heading(title).separator();
        }
        panel
    }

    pub fn color(mut self, color: u32) -> Self {
        self.color = color;
        self
    }

    pub fn spoiler(mut self, spoiler: bool) -> Self {
        self.spoiler = spoiler;
        self
    }

    pub fn heading(mut self, title: impl AsRef<str>) -> Self {
        self.components.push(CreateContainerComponent::TextDisplay(
            CreateTextDisplay::new(format!("## {}", title.as_ref())),
        ));
        self
    }

    pub fn subheading(mut self, title: impl AsRef<str>) -> Self {
        self.components.push(CreateContainerComponent::TextDisplay(
            CreateTextDisplay::new(format!("### {}", title.as_ref())),
        ));
        self
    }

    pub fn text(mut self, text: impl AsRef<str>) -> Self {
        let text = text.as_ref();
        if !text.trim().is_empty() {
            self.components.push(CreateContainerComponent::TextDisplay(
                CreateTextDisplay::new(trim_utf16(text, MAX_TEXT_UNITS)),
            ));
        }
        self
    }

    pub fn field(self, name: impl AsRef<str>, value: impl AsRef<str>) -> Self {
        self.text(format!("**{}**\n{}", name.as_ref(), value.as_ref()))
    }

    pub fn small(self, text: impl AsRef<str>) -> Self {
        self.text(format!("-# {}", text.as_ref()))
    }

    pub fn quote(self, text: impl AsRef<str>) -> Self {
        let text = text.as_ref();
        self.text(format!("> {}", text.replace('\n', "\n> ")))
    }

    pub fn bullet_list(self, entries: &[String]) -> Self {
        if entries.is_empty() {
            return self;
        }
        self.text(format!("- {}", entries.join("\n- ")))
    }

    pub fn numbered_list(self, entries: &[String]) -> Self {
        if entries.is_empty() {
            return self;
        }
        let text = entries
            .iter()
            .enumerate()
            .map(|(i, entry)| format!("{}. {}", i + 1, entry))
            .collect::<Vec<_>>()
            .join("\n");
        self.text(text)
    }

    pub fn progress(self, title: impl AsRef<str>, ratio: f64) -> Self {
        self.field(title, bar(ratio))
    }

    pub fn progress_values(self, title: impl AsRef<str>, current: i64, maximum: i64) -> Self {
        let bar = bar_values(current, maximum);
        self.field(title, format!("{bar}\n-# {current} / {maximum}"))
    }

    pub fn banner(mut self, filename: &str, data: Vec<u8>) -> Self {
        let url = format!("attachment://{filename}");
        self.files
            .push(CreateAttachment::bytes(data, filename.to_string()));
        self.components.insert(
            0,
            CreateContainerComponent::MediaGallery(CreateMediaGallery::new(vec![
                CreateMediaGalleryItem::new(CreateUnfurledMediaItem::new(url)),
            ])),
        );
        self
    }

    pub fn banner_opt(self, filename: &str, data: Option<Vec<u8>>) -> Self {
        match data {
            Some(data) => self.banner(filename, data),
            None => self,
        }
    }

    pub fn gallery_bytes(mut self, filename: &str, data: Vec<u8>) -> Self {
        let url = format!("attachment://{filename}");
        self.files
            .push(CreateAttachment::bytes(data, filename.to_string()));
        self.components.push(CreateContainerComponent::MediaGallery(
            CreateMediaGallery::new(vec![CreateMediaGalleryItem::new(
                CreateUnfurledMediaItem::new(url),
            )]),
        ));
        self
    }

    pub fn image(mut self, url: impl Into<String>) -> Self {
        let url = url.into();
        self.components.push(CreateContainerComponent::MediaGallery(
            CreateMediaGallery::new(vec![CreateMediaGalleryItem::new(
                CreateUnfurledMediaItem::new(url),
            )]),
        ));
        self
    }

    pub fn images(mut self, urls: &[String]) -> Self {
        if urls.is_empty() {
            return self;
        }
        let items: Vec<CreateMediaGalleryItem<'static>> = urls
            .iter()
            .map(|url| CreateMediaGalleryItem::new(CreateUnfurledMediaItem::new(url.clone())))
            .collect();
        self.components.push(CreateContainerComponent::MediaGallery(
            CreateMediaGallery::new(items),
        ));
        self
    }

    pub fn section(mut self, avatar_url: impl Into<String>, text: impl AsRef<str>) -> Self {
        let thumbnail = CreateThumbnail::new(CreateUnfurledMediaItem::new(avatar_url.into()));
        self.components
            .push(CreateContainerComponent::Section(CreateSection::new(
                vec![CreateSectionComponent::TextDisplay(CreateTextDisplay::new(
                    text.as_ref().to_string(),
                ))],
                CreateSectionAccessory::Thumbnail(thumbnail),
            )));
        self
    }

    pub fn section_with_description(
        mut self,
        avatar_url: impl Into<String>,
        description: impl Into<String>,
        text: impl AsRef<str>,
    ) -> Self {
        let thumbnail = CreateThumbnail::new(CreateUnfurledMediaItem::new(avatar_url.into()))
            .description(description.into());
        self.components
            .push(CreateContainerComponent::Section(CreateSection::new(
                vec![CreateSectionComponent::TextDisplay(CreateTextDisplay::new(
                    text.as_ref().to_string(),
                ))],
                CreateSectionAccessory::Thumbnail(thumbnail),
            )));
        self
    }

    pub fn header(
        self,
        avatar_url: impl Into<String>,
        title: impl AsRef<str>,
        subtitle: Option<&str>,
    ) -> Self {
        let mut content = format!("## {}", title.as_ref());
        if let Some(subtitle) = subtitle
            && !subtitle.trim().is_empty()
        {
            content.push('\n');
            content.push_str(subtitle);
        }
        self.section(avatar_url, content).separator()
    }

    pub fn separator(mut self) -> Self {
        self.components.push(CreateContainerComponent::Separator(
            CreateSeparator::new()
                .divider(true)
                .spacing(SeparatorSpacingSize::Small),
        ));
        self
    }

    pub fn large_separator(mut self) -> Self {
        self.components.push(CreateContainerComponent::Separator(
            CreateSeparator::new()
                .divider(true)
                .spacing(SeparatorSpacingSize::Large),
        ));
        self
    }

    pub fn spacing(mut self) -> Self {
        self.components.push(CreateContainerComponent::Separator(
            CreateSeparator::new()
                .divider(false)
                .spacing(SeparatorSpacingSize::Small),
        ));
        self
    }

    pub fn large_spacing(mut self) -> Self {
        self.components.push(CreateContainerComponent::Separator(
            CreateSeparator::new()
                .divider(false)
                .spacing(SeparatorSpacingSize::Large),
        ));
        self
    }

    pub fn row(mut self, row: CreateActionRow<'static>) -> Self {
        self.components
            .push(CreateContainerComponent::ActionRow(row));
        self
    }

    pub fn buttons(mut self, buttons: Vec<CreateButton<'static>>) -> Self {
        for chunk in buttons.chunks(5) {
            self.components.push(CreateContainerComponent::ActionRow(
                CreateActionRow::Buttons(chunk.to_vec().into()),
            ));
        }
        self
    }

    pub fn component(mut self, component: CreateContainerComponent<'static>) -> Self {
        self.components.push(component);
        self
    }

    pub fn file_display(mut self, filename: &str) -> Self {
        let file = CreateFile::new(CreateUnfurledMediaItem::new(format!(
            "attachment://{filename}"
        )));
        self.components.push(CreateContainerComponent::File(file));
        self
    }

    pub fn add_file_bytes(mut self, filename: &str, data: Vec<u8>) -> Self {
        self.files
            .push(CreateAttachment::bytes(data, filename.to_string()));
        self
    }

    pub fn footer(self) -> Self {
        let settings = crate::config_shared();
        let mut label = brand_display_name(&settings).to_string();
        if !settings.brand_footer.trim().is_empty() {
            label.push_str(" • ");
            label.push_str(&settings.brand_footer);
        }
        self.footer_text(format!("{label} • {}", timestamp()))
    }

    pub fn footer_text(self, text: impl AsRef<str>) -> Self {
        self.small(text)
    }

    pub fn into_container(mut self) -> CreateContainer<'static> {
        if self.components.is_empty() {
            self.components.push(CreateContainerComponent::TextDisplay(
                CreateTextDisplay::new("Brak komponentów wiadomości."),
            ));
        }
        if self.components.len() > MAX_CONTAINER_COMPONENTS {
            tracing::error!(
                "[Ui] Panel ma {} komponentów - obcinam do {}.",
                self.components.len(),
                MAX_CONTAINER_COMPONENTS
            );
            self.components.truncate(MAX_CONTAINER_COMPONENTS);
        }
        let mut container = CreateContainer::new(self.components).accent_color(self.color);
        if self.spoiler {
            container = container.spoiler(true);
        }
        container
    }

    pub fn build(self) -> CreateContainer<'static> {
        self.into_container()
    }

    pub fn take_files(&mut self) -> Vec<CreateAttachment<'static>> {
        std::mem::take(&mut self.files)
    }
}

pub fn simple_panel(title: &str, text: &str, color: u32) -> Panel {
    Panel::new(title, color).text(text).footer()
}

pub fn link_button(url: impl Into<String>, label: impl Into<String>) -> CreateButton<'static> {
    CreateButton::new_link(url.into()).label(label.into())
}

pub fn button(
    custom_id: impl Into<String>,
    label: impl Into<String>,
    style: ButtonStyle,
) -> CreateButton<'static> {
    CreateButton::new(custom_id.into())
        .label(label.into())
        .style(style)
}
