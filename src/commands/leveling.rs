use std::collections::HashMap;
use std::path::PathBuf;

use futures::future::join_all;
use serenity::all::{
    ButtonStyle, CommandInteraction, CommandOptionType, ComponentInteraction, Context, CreateActionRow,
    CreateButton, CreateCommand, CreateCommandOption, GuildId, UserId,
};

use crate::core::{
    BoxFuture, ButtonHandler, ButtonRegistration, CommandRegistration, SlashCommand,
};
use crate::ui::{self, card};
use crate::utils::interaction::{
    avatar_url, component_update_panel, defer, edit_panel, is_admin, member_avatar, reply_panel,
    user_option, user_option_id,
};
use crate::utils::images::load_avatar;

const TOP_BUTTON_PREFIX: &str = "lvl_top:";
const TOP_PAGE_SIZE: usize = 7;
const TOP_LIMIT: usize = 50;

struct LevelingCommand;

impl SlashCommand for LevelingCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("importlevelsy")
            .description("Zaimportuj poziomy z pliku import-levels.json lub .dat")
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            handle_import(ctx, command).await;
        })
    }
}

struct RankingCommand;

impl SlashCommand for RankingCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("ranking")
            .description("Karta poziomu, ranking serwera i ranking tygodniowy")
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::SubCommand,
                    "karta",
                    "Pokaż kartę poziomu i pozycję w rankingach",
                )
                .add_sub_option(CreateCommandOption::new(
                    CommandOptionType::User,
                    "uzytkownik",
                    "Użytkownik do sprawdzenia (domyślnie Ty)",
                )),
            )
            .add_option(CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "top",
                "Pokaż ranking poziomów serwera",
            ))
            .add_option(CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "tydzien",
                "Pokaż ranking XP z ostatniego tygodnia",
            ))
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::SubCommand,
                    "majatki",
                    "Pokaż ranking najbogatszych użytkowników",
                )
                .add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::String,
                        "okres",
                        "Okres rankingu majątku",
                    )
                    .add_string_choice("Ogólny", "all")
                    .add_string_choice("Tygodniowy", "weekly")
                    .add_string_choice("Miesięczny", "monthly"),
                ),
            )
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let (sub, _) = crate::utils::interaction::subcommand(command).unwrap_or(("karta", &[]));
            match sub {
                "top" => handle_top(ctx, command).await,
                "tydzien" => crate::commands::weekly::handle_weekly(ctx, command).await,
                "majatki" => {
                    let Some(guild_id) = command.guild_id else { return };
                    let period = crate::utils::interaction::string_option(command, "okres")
                        .unwrap_or_else(|| "all".into());
                    let panel = crate::commands::economy::rank_panel(&guild_id.get().to_string(), &period);
                    reply_panel(ctx, command, panel, false).await;
                }
                _ => handle_rank(ctx, command).await,
            }
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(LevelingCommand) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(RankingCommand) }
}

async fn handle_rank(ctx: &Context, command: &CommandInteraction) {
    let target_user = user_option(command, "uzytkownik");
    let target_id = target_user
        .as_ref()
        .map(|u| u.id)
        .or_else(|| user_option_id(command, "uzytkownik"))
        .unwrap_or_else(|| command.member.as_ref().map(|m| m.user.id).unwrap_or(command.user.id));
    let is_bot = target_user.as_ref().is_some_and(|u| u.bot());
    if is_bot {
        reply_panel(ctx, command, ui::warn("Boty nie mają poziomów.").footer(), true).await;
        return;
    }
    let (name, handle, avatar) = if let Some(member) = command
        .member
        .as_deref()
        .filter(|m| m.user.id == target_id)
    {
        (
            member.display_name().to_string(),
            member.user.name.to_string(),
            member_avatar(member),
        )
    } else if let Some(user) = &target_user {
        (
            user.display_name().to_string(),
            user.name.to_string(),
            avatar_url(user),
        )
    } else {
        (
            command.user.display_name().to_string(),
            command.user.name.to_string(),
            avatar_url(&command.user),
        )
    };
    let id_string = target_id.get().to_string();
    defer(ctx, command, false).await;
    let state = crate::state::state();
    let entry = state.levels.snapshot(&id_string).unwrap_or_default();
    let ranks = state.levels.rank(&id_string);
    let avatar_image = load_avatar(&avatar).await;
    let name_clone = name.clone();
    let handle_clone = handle.clone();
    let png = crate::utils::runtime::render(move || {
        card::render_rank(
            &name_clone,
            &handle_clone,
            entry.text_level,
            entry.text_xp,
            entry.voice_level,
            entry.voice_xp,
            ranks[0],
            ranks[1],
            ranks[2],
            avatar_image.as_ref(),
        )
    })
    .await;
    let panel = match png {
        Some(png) => ui::brand("")
            .gallery_bytes("rank.png", png)
            .field(
                "`📊`〡Poziomy",
                format!(
                    "`💬` poziom **{}** • `🔊` poziom **{}**",
                    entry.text_level, entry.voice_level
                ),
            )
            .field(
                "`🏆`〡Ranking",
                format!("#{} (TC #{} • VC #{})", ranks[0], ranks[1], ranks[2]),
            )
            .footer(),
        None => ui::error("Nie udało się wygenerować karty")
            .text("Spróbuj ponownie za chwilę.")
            .footer(),
    };
    edit_panel(ctx, command, panel).await;
}

async fn handle_top(ctx: &Context, command: &CommandInteraction) {
    defer(ctx, command, false).await;
    let state = crate::state::state();
    if !state.levels.has_any_xp() {
        let panel = ui::warn("Ranking jest pusty")
            .text("`📊`〡Nikt nie zdobył jeszcze XP.\n-# Napisz wiadomość albo wejdź na voice, aby zacząć!")
            .footer();
        edit_panel(ctx, command, panel).await;
        return;
    }
    let panel = build_top_panel(
        ctx,
        command.guild_id,
        command.member.as_deref().map(|m| m.user.id),
        0,
    )
    .await;
    let panel = match panel {
        Some(panel) => panel,
        None => ui::warn("Ranking jest pusty").footer(),
    };
    edit_panel(ctx, command, panel).await;
}

fn fallback_avatar_url(user_id: &str, icon_url: &str) -> String {
    user_id
        .parse::<u64>()
        .ok()
        .map(|id| format!("https://cdn.discordapp.com/embed/avatars/{}.png", (id >> 22) % 6))
        .unwrap_or_else(|| icon_url.to_string())
}

async fn resolve_ranking_avatars(
    ctx: &Context,
    guild: Option<&serenity::all::Guild>,
    user_ids: &[String],
) -> HashMap<String, String> {
    let tasks = user_ids.iter().map(|user_id| async move {
        let Some(id) = user_id.parse::<u64>().ok().map(UserId::new) else {
            return (user_id.clone(), None);
        };
        if let Some(guild) = guild
            && let Some(member) = guild.members.get(&id)
        {
            return (user_id.clone(), Some(member_avatar(member)));
        }
        if let Some(guild) = guild
            && let Ok(member) = ctx.http.get_member(guild.id, id).await
        {
            return (user_id.clone(), Some(member_avatar(&member)));
        }
        match ctx.http.get_user(id).await {
            Ok(user) => (user_id.clone(), Some(avatar_url(&user))),
            Err(_) => (user_id.clone(), None),
        }
    });
    join_all(tasks)
        .await
        .into_iter()
        .filter_map(|(user_id, avatar)| avatar.map(|url| (user_id, url)))
        .collect()
}

async fn build_top_panel(
    ctx: &Context,
    guild_id: Option<GuildId>,
    me_id: Option<UserId>,
    page: usize,
) -> Option<ui::Panel> {
    let state = crate::state::state();
    let top = state.levels.top_total(TOP_LIMIT);
    if top.is_empty() {
        return None;
    }
    let total_pages = top.len().div_ceil(TOP_PAGE_SIZE).max(1);
    let current_page = page.min(total_pages - 1);
    let guild = guild_id.and_then(|gid| ctx.cache.guild(gid).as_deref().cloned());
    let icon_url = guild
        .as_ref()
        .and_then(|g| g.icon_url())
        .unwrap_or_else(|| ctx.cache.current_user().avatar_url().unwrap_or_else(|| ctx.cache.current_user().face()));
    let header = format!(
        "## 🏆 Ranking poziomów\n**Top {TOP_LIMIT} serwera**\n`📖`〡Ranking XP (czat + voice) • strona {} z {total_pages}",
        current_page + 1
    );
    let total_xp: i64 = top.iter().map(|(_, e)| e.total()).sum();
    let average = total_xp / top.len() as i64;
    let start = current_page * TOP_PAGE_SIZE;
    let end = (start + TOP_PAGE_SIZE).min(top.len());
    let page_entries = &top[start..end];
    let me = me_id.map(|id| id.get().to_string());
    let mut avatar_ids: Vec<String> = page_entries.iter().map(|(id, _)| id.clone()).collect();
    if let Some(me) = &me
        && !avatar_ids.contains(me)
    {
        avatar_ids.push(me.clone());
    }
    let avatars = resolve_ranking_avatars(ctx, guild.as_ref(), &avatar_ids).await;
    let mut panel = ui::brand("")
        .section(&icon_url, header)
        .separator()
        .text(format!(
            "`📊`〡**{}** osób w rankingu • **{total_xp} XP** łącznie • średnio **{average} XP**",
            top.len()
        ))
        .separator();
    let medals = ["🥇", "🥈", "🥉"];
    for (i, (user_id, entry)) in page_entries.iter().enumerate() {
        let place = start + i + 1;
        let icon = if place <= 3 { medals[place - 1].to_string() } else { format!("`#{place:02}`") };
        let mention = format!("<@{user_id}>");
        let text = format!(
            "### {icon}〡{mention}\n`💬` poziom **{}** • `🔊` poziom **{}** • **{} XP**",
            entry.text_level,
            entry.voice_level,
            entry.total()
        );
        let avatar = avatars
            .get(user_id)
            .cloned()
            .unwrap_or_else(|| fallback_avatar_url(user_id, &icon_url));
        panel = panel.section(avatar, text);
    }
    panel = panel.separator();
    let self_text = if let Some(me) = &me {
        match state.levels.snapshot(me) {
            Some(mine) => format!(
                "### `📍`〡Twoja pozycja\n**#{}** • `💬` poziom **{}** • `🔊` poziom **{}** • **{} XP**",
                state.levels.rank(me)[0],
                mine.text_level,
                mine.voice_level,
                mine.total()
            ),
            None => "### `📍`〡Twoja pozycja\nNie masz jeszcze XP — napisz coś na czacie!".to_string(),
        }
    } else {
        "### `📍`〡Twoja pozycja\nNie masz jeszcze XP — napisz coś na czacie!".to_string()
    };
    if let Some(me) = &me {
        let avatar = avatars
            .get(me)
            .cloned()
            .unwrap_or_else(|| fallback_avatar_url(me, &icon_url));
        panel = panel.section(avatar, self_text);
    } else {
        panel = panel.text(self_text);
    }
    let prev_id = if current_page > 0 {
        format!("{TOP_BUTTON_PREFIX}{}", current_page - 1)
    } else {
        format!("{TOP_BUTTON_PREFIX}prev")
    };
    let next_id = if current_page + 1 < total_pages {
        format!("{TOP_BUTTON_PREFIX}{}", current_page + 1)
    } else {
        format!("{TOP_BUTTON_PREFIX}next")
    };
    let prev = CreateButton::new(prev_id)
        .label("◀ Poprzednia")
        .style(ButtonStyle::Secondary)
        .disabled(current_page == 0);
    let indicator = CreateButton::new(format!("{TOP_BUTTON_PREFIX}page"))
        .label(format!("{} / {total_pages}", current_page + 1))
        .style(ButtonStyle::Secondary)
        .disabled(true);
    let next = CreateButton::new(next_id)
        .label("Następna ▶")
        .style(ButtonStyle::Primary)
        .disabled(current_page + 1 >= total_pages);
    Some(panel.row(CreateActionRow::buttons(vec![prev, indicator, next])).footer())
}

struct TopButton;

impl ButtonHandler for TopButton {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(suffix) = id.strip_prefix(TOP_BUTTON_PREFIX) else { return };
            let Ok(page) = suffix.parse::<usize>() else { return };
            crate::utils::interaction::component_defer(ctx, interaction).await;
            let panel = build_top_panel(
                ctx,
                interaction.guild_id,
                Some(interaction.user.id),
                page,
            )
            .await
            .unwrap_or_else(|| ui::warn("Ranking jest pusty").footer());
            component_update_panel(ctx, interaction, panel).await;
        })
    }
}

inventory::submit! {
    ButtonRegistration { key: TOP_BUTTON_PREFIX, create: || Box::new(TopButton) }
}

async fn handle_import(ctx: &Context, command: &CommandInteraction) {
    if !is_admin(command) {
        reply_panel(ctx, command, ui::error("Brak uprawnień.").footer(), true).await;
        return;
    }
    defer(ctx, command, true).await;
    let data_dir = crate::data_dir();
    let state = crate::state::state();
    let result = tokio::task::spawn_blocking(move || -> Result<(String, usize), String> {
        let candidates = [
            data_dir.join("import-levels.dat"),
            data_dir.join("import-levels.json"),
            data_dir.join("levels.json"),
            data_dir.join("levels_backup.json"),
        ];
        let mut last_error: Option<String> = None;
        let mut parsed = None;
        let mut used: Option<PathBuf> = None;
        for file in candidates {
            if !file.exists() {
                continue;
            }
            let result = if file.extension().and_then(|e| e.to_str()) == Some("dat") {
                crate::storage::LevelData::parse_dat(&file)
            } else {
                crate::storage::LevelData::parse_json_file(&file)
            };
            match result {
                Ok(map) if !map.is_empty() => {
                    used = Some(file);
                    parsed = Some(map);
                    break;
                }
                Ok(_) => {}
                Err(err) => last_error = Some(err),
            }
        }
        let (Some(used), Some(parsed)) = (used, parsed) else {
            return Err(last_error.unwrap_or_else(|| {
                "Nie znaleziono danych do importu. Wgraj plik `import-levels.dat` lub `import-levels.json` do folderu `data/`.".into()
            }));
        };
        let count = state.levels.import_entries(parsed);
        state.levels.save();
        let name = used.file_name().and_then(|n| n.to_str()).unwrap_or("import").to_string();
        Ok((name, count))
    })
    .await;
    let panel = match result {
        Ok(Ok((name, count))) => ui::success("Import zakończony")
            .field("`📄`〡Plik", format!("`{name}`"))
            .field("`👥`〡Zaimportowano", format!("**{count}** użytkowników"))
            .text("-# Poziomy i XP zostały scalone z obecnymi danymi (zachowano wyższe wartości).")
            .footer(),
        Ok(Err(err)) => ui::error("Nie znaleziono danych do importu").text(err).footer(),
        Err(_) => ui::error("Błąd importu").footer(),
    };
    edit_panel(ctx, command, panel).await;
}
