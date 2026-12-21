use serenity::all::{
    CommandInteraction, ComponentInteraction, ComponentInteractionDataKind, Context, CreateActionRow,
    CreateCommand, CreateComponent, CreateInteractionResponse, CreateInteractionResponseMessage,
    CreateSelectMenu, CreateSelectMenuKind, CreateSelectMenuOption, EditAttachments,
    EditInteractionResponse, GenericChannelId, GuildId, MessageFlags, ReactionType, Role, RoleId,
};

use crate::core::{
    BoxFuture, CommandRegistration, SelectHandler, SelectRegistration, SlashCommand,
};
use crate::ui::{self, Assets, Panel};
use crate::utils::interaction::{defer, edit_panel, is_admin, reply_panel, send_panel_to_channel};

const PREFIX: &str = "roles:";

struct Opt {
    label: &'static str,
    value: &'static str,
    emoji: &'static str,
    description: &'static str,
}

const PLEC: &[Opt] = &[
    Opt {
        label: "Dziewczyna",
        value: "dziewczyna",
        emoji: "💗",
        description: "Dołącz do dziewczyn z kawiarenki",
    },
    Opt {
        label: "Chłopak",
        value: "chłopak",
        emoji: "💙",
        description: "Dołącz do chłopaków z kawiarenki",
    },
    Opt {
        label: "Inna",
        value: "inna",
        emoji: "🤍",
        description: "Wolę nie określać się inaczej",
    },
];

const WIEK: &[Opt] = &[
    Opt {
        label: "13-15 lat",
        value: "13-15",
        emoji: "🌱",
        description: "Najmłodsza ekipa",
    },
    Opt {
        label: "16-17 lat",
        value: "16-17",
        emoji: "🌿",
        description: "Jeszcze przed dorosłością",
    },
    Opt {
        label: "18-20 lat",
        value: "18-20",
        emoji: "🍀",
        description: "Świeżo upieczeni dorośli",
    },
    Opt {
        label: "21-24 lata",
        value: "21-24",
        emoji: "🌷",
        description: "Młodzi dorośli",
    },
    Opt {
        label: "25-29 lat",
        value: "25-29",
        emoji: "🌸",
        description: "Dorośli z doświadczeniem",
    },
    Opt {
        label: "30+ lat",
        value: "30+",
        emoji: "🌳",
        description: "Starsza gwardia",
    },
];

const ZAINTERESOWANIA: &[Opt] = &[
    Opt {
        label: "Anime & Manga",
        value: "anime&manga",
        emoji: "🌸",
        description: "Odcinki, tomiki i dyskusje o fabule",
    },
    Opt {
        label: "Gry",
        value: "gry",
        emoji: "🎮",
        description: "Wspólne granie i rozmowy o grach",
    },
    Opt {
        label: "Rysowanie",
        value: "rysowanie",
        emoji: "🎨",
        description: "Własne prace, fanarty i szkice",
    },
    Opt {
        label: "Muzyka",
        value: "muzyka",
        emoji: "🎵",
        description: "Ulubione utwory, artyści i playlisty",
    },
    Opt {
        label: "Cosplay",
        value: "cosplay",
        emoji: "🎭",
        description: "Stroje, makijaże i projekty",
    },
    Opt {
        label: "Książki",
        value: "książki",
        emoji: "📚",
        description: "Powieści, light novele i polecajki",
    },
    Opt {
        label: "Filmy i seriale",
        value: "filmy i seriale",
        emoji: "🎬",
        description: "Seanse, nowości i rekomendacje",
    },
];

const KOLOR: &[Opt] = &[
    Opt {
        label: "Pomarańczowy",
        value: "pomarańczowy",
        emoji: "🟠",
        description: "Ciepły i energiczny",
    },
    Opt {
        label: "Biały",
        value: "biały",
        emoji: "⚪",
        description: "Czysty i minimalistyczny",
    },
    Opt {
        label: "Żółty",
        value: "żółty",
        emoji: "🟡",
        description: "Słoneczny i wesoły",
    },
    Opt {
        label: "Zielony",
        value: "zielony",
        emoji: "🟢",
        description: "Świeży i spokojny",
    },
    Opt {
        label: "Niebieski",
        value: "niebieski",
        emoji: "🔵",
        description: "Klasyczny i chłodny",
    },
    Opt {
        label: "Fioletowy",
        value: "fioletowy",
        emoji: "🟣",
        description: "Tajemniczy i magiczny",
    },
    Opt {
        label: "Różowy",
        value: "różowy",
        emoji: "🌸",
        description: "Słodki i uroczy",
    },
    Opt {
        label: "Błękitny",
        value: "błękitny",
        emoji: "🧊",
        description: "Lodowy i delikatny",
    },
];

fn options_for(suffix: &str) -> Option<&'static [Opt]> {
    match suffix {
        "plec" => Some(PLEC),
        "wiek" => Some(WIEK),
        "zainteresowania" => Some(ZAINTERESOWANIA),
        "kolor" => Some(KOLOR),
        _ => None,
    }
}

fn menu(suffix: &str, placeholder: &str, max: u8, opts: &[Opt]) -> CreateSelectMenu<'static> {
    let options: Vec<CreateSelectMenuOption<'static>> = opts
        .iter()
        .map(|opt| {
            let mut option =
                CreateSelectMenuOption::new(opt.label, opt.value).description(opt.description);
            if let Ok(emoji) = opt.emoji.parse::<ReactionType>() {
                option = option.emoji(emoji);
            }
            option
        })
        .collect();
    CreateSelectMenu::new(
        format!("{PREFIX}{suffix}"),
        CreateSelectMenuKind::String {
            options: options.into(),
        },
    )
    .placeholder(placeholder.to_string())
    .min_values(0)
    .max_values(max)
}

async fn guild_icon_or_avatar(ctx: &Context, guild_id: GuildId) -> String {
    if let Some(icon) = ctx
        .http
        .get_guild(guild_id)
        .await
        .ok()
        .and_then(|guild| guild.icon_url())
    {
        return icon;
    }
    if let Ok(user) = ctx.http.get_current_user().await {
        return user
            .avatar_url()
            .unwrap_or_else(|| user.default_avatar_url());
    }
    "https://cdn.discordapp.com/embed/avatars/0.png".to_string()
}

pub async fn publish(
    ctx: &Context,
    guild_id: GuildId,
    destination: GenericChannelId,
) -> Result<(), String> {
    let icon_url = guild_icon_or_avatar(ctx, guild_id).await;
    let panel = ui::brand("`📦`〡Personalizacja profilu")
        .banner("banner2.png", Assets::banner2())
        .section(
            icon_url,
            concat!(
                "`🌸`〡Wybierz role, które najlepiej do Ciebie pasują.\n",
                "Od podstawowych informacji, przez zainteresowania, aż po ulubiony kolor nicku!\n",
                "-# Możesz je zmienić w każdej chwili, wystarczy wybrać ponownie."
            ),
        )
        .separator()
        .text("### `💗`〡Płeć\n-# Wybierz jedną opcję.")
        .row(CreateActionRow::select_menu(menu(
            "plec",
            "💗〡Wybierz płeć",
            1,
            PLEC,
        )))
        .separator()
        .text("### `📅`〡Wiek\n-# Wybierz swój przedział wiekowy.")
        .row(CreateActionRow::select_menu(menu(
            "wiek",
            "📅〡Wybierz wiek",
            1,
            WIEK,
        )))
        .separator()
        .text("### `⭐`〡Zainteresowania\n-# Wybierz wszystko, co Cię kręci. Możesz zaznaczyć kilka opcji.")
        .row(CreateActionRow::select_menu(menu(
            "zainteresowania",
            "⭐〡Wybierz zainteresowania",
            7,
            ZAINTERESOWANIA,
        )))
        .separator()
        .text("### `🎨`〡Kolorek\n-# Wybierz kolor swojego nicku.")
        .row(CreateActionRow::select_menu(menu(
            "kolor",
            "🎨〡Wybierz kolor",
            1,
            KOLOR,
        )))
        .footer()
        .add_file_bytes("icon.png", Assets::icon());

    send_panel_to_channel(ctx, destination, panel)
        .await
        .map(|_| ())
        .map_err(|_| {
            "Nie udało się wysłać panelu. Sprawdź uprawnienia bota na tym kanale.".to_string()
        })
}

struct RolesCommand;

impl SlashCommand for RolesCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("roles").description("Panel personalizacji ról (Admin)")
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else {
                return;
            };
            if command.member.is_none() {
                return;
            }
            if !is_admin(command) {
                reply_panel(ctx, command, ui::error("Brak uprawnień."), true).await;
                return;
            }
            defer(ctx, command, true).await;
            match publish(ctx, guild_id, command.channel_id).await {
                Ok(()) => {
                    edit_panel(ctx, command, ui::success("Panel ról został opublikowany.")).await;
                }
                Err(message) => {
                    edit_panel(ctx, command, ui::error(message)).await;
                }
            }
        })
    }
}

fn norm(value: &str) -> String {
    value
        .to_lowercase()
        .chars()
        .map(|ch| match ch {
            '–' | '—' | '−' => '-',
            other => other,
        })
        .filter(|ch| !ch.is_whitespace())
        .collect()
}

fn strip_decoration(name: &str) -> &str {
    match name.rfind('ǀ') {
        Some(index) => &name[index + 'ǀ'.len_utf8()..],
        None => name,
    }
}

fn find_role(roles: &[Role], guild_id: GuildId, value: &str) -> Option<RoleId> {
    if !value.is_empty() && value.chars().all(|ch| ch.is_ascii_digit()) {
        let raw = value.parse::<u64>().ok()?;
        return roles
            .iter()
            .find(|role| role.id.get() == raw)
            .map(|role| role.id);
    }
    let wanted = norm(value);
    let mut fallback: Option<RoleId> = None;
    for role in roles {
        if role.id.get() == guild_id.get() || role.managed() {
            continue;
        }
        if norm(strip_decoration(role.name.as_str())) == wanted {
            return Some(role.id);
        }
        if fallback.is_none() && norm(role.name.as_str()).ends_with(&wanted) {
            fallback = Some(role.id);
        }
    }
    fallback
}

async fn edit_select_response(ctx: &Context, interaction: &ComponentInteraction, panel: Panel) {
    let mut panel = panel;
    let files = panel.take_files();
    let container = panel.into_container();
    let mut edit = EditInteractionResponse::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(container)]);
    if !files.is_empty() {
        let mut attachments = EditAttachments::new();
        for file in files {
            attachments = attachments.add(file);
        }
        edit = edit.attachments(attachments);
    }
    if let Err(err) = interaction.edit_response(&ctx.http, edit).await {
        tracing::error!("[Roles] Blad edycji odpowiedzi: {err}");
    }
}

struct RolesSelect;

impl SelectHandler for RolesSelect {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let custom_id = interaction.data.custom_id.as_str();
            let Some(suffix) = custom_id.strip_prefix(PREFIX) else {
                return;
            };
            let Some(options) = options_for(suffix) else {
                return;
            };
            let Some(guild_id) = interaction.guild_id else {
                return;
            };
            let Some(member) = interaction.member.as_deref().cloned() else {
                return;
            };
            let selected_values: Vec<String> = match &interaction.data.kind {
                ComponentInteractionDataKind::StringSelect { values } => {
                    values.iter().map(|value| value.to_string()).collect()
                }
                _ => return,
            };

            let result = interaction
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::Defer(
                        CreateInteractionResponseMessage::new().ephemeral(true),
                    ),
                )
                .await;
            crate::utils::interaction::record_response(result.is_ok());
            if result.is_err() {
                return;
            }

            let roles: Vec<Role> = match guild_id.roles(&ctx.http).await {
                Ok(map) => map.iter().cloned().collect(),
                Err(err) => {
                    tracing::error!("[Roles] {err}");
                    edit_select_response(
                        ctx,
                        interaction,
                        ui::error("Nie udało się zmienić ról").text("Zgłoś to administracji."),
                    )
                    .await;
                    return;
                }
            };

            let mut to_add: Vec<RoleId> = Vec::new();
            let mut to_remove: Vec<RoleId> = Vec::new();
            for option in options.iter() {
                let Some(role_id) = find_role(&roles, guild_id, option.value) else {
                    continue;
                };
                let selected = selected_values
                    .iter()
                    .any(|value| value.as_str() == option.value);
                let has = member.roles.contains(&role_id);
                if selected && !has {
                    to_add.push(role_id);
                } else if !selected && has {
                    to_remove.push(role_id);
                }
            }

            if to_add.is_empty() && to_remove.is_empty() {
                edit_select_response(ctx, interaction, ui::warn("Nic się nie zmieniło.")).await;
                return;
            }

            let mut summary_parts: Vec<String> = Vec::new();
            if !to_add.is_empty() {
                let mentions = to_add
                    .iter()
                    .map(|id| format!("<@&{}>", id.get()))
                    .collect::<Vec<_>>()
                    .join(", ");
                summary_parts.push(format!("`➕`〡Dodano: {mentions}"));
            }
            if !to_remove.is_empty() {
                let mentions = to_remove
                    .iter()
                    .map(|id| format!("<@&{}>", id.get()))
                    .collect::<Vec<_>>()
                    .join(", ");
                summary_parts.push(format!("`➖`〡Usunięto: {mentions}"));
            }
            let summary = summary_parts.join("\n");

            let mut failure = None;
            for role_id in &to_add {
                if let Err(err) = ctx
                    .http
                    .add_member_role(guild_id, member.user.id, *role_id, None)
                    .await
                {
                    failure = Some(err);
                    break;
                }
            }
            if failure.is_none() {
                for role_id in &to_remove {
                    if let Err(err) = ctx
                        .http
                        .remove_member_role(guild_id, member.user.id, *role_id, None)
                        .await
                    {
                        failure = Some(err);
                        break;
                    }
                }
            }

            match failure {
                None => {
                    let panel = ui::success("Role zaktualizowane")
                        .field(
                            "`👤`〡Użytkownik",
                            crate::ui::trim(member.display_name(), 100),
                        )
                        .text(summary)
                        .small("Ta wiadomość jest widoczna tylko dla Ciebie.")
                        .footer();
                    edit_select_response(ctx, interaction, panel).await;
                }
                Some(err) => {
                    tracing::error!("[Roles] {err}");
                    edit_select_response(
                        ctx,
                        interaction,
                        ui::error("Nie udało się zmienić ról").text("Zgłoś to administracji."),
                    )
                    .await;
                }
            }
        })
    }
}

inventory::submit! {
    CommandRegistration {
        create: || Box::new(RolesCommand),
    }
}

inventory::submit! {
    SelectRegistration {
        key: PREFIX,
        create: || Box::new(RolesSelect),
    }
}
