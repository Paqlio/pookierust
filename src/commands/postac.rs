use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::future::join_all;
use serde_json::{Value, json};
use serenity::all::{
    ButtonStyle, CommandInteraction, CommandOptionType, ComponentInteraction,
    ComponentInteractionDataKind, Context, CreateCommand, CreateCommandOption,
    CreateInputText, CreateInteractionResponse, CreateLabel, CreateModal, CreateModalComponent,
    CreateSelectMenu, CreateSelectMenuKind, CreateSelectMenuOption, GenericChannelId,
    InputTextStyle, LabelComponent, ModalComponent, ModalInteraction, Permissions, UserId,
};

use crate::core::{
    AutocompleteHandler, AutocompleteRegistration, BoxFuture, ButtonHandler, ButtonRegistration,
    CommandRegistration, ModalHandler, ModalRegistration, SelectHandler, SelectRegistration,
    SlashCommand,
};
use crate::storage::collection::{self, ActiveRoll, CharacterRow, CollectionSettings, LeaderboardRow, TradeRow};
use crate::ui::{self, card};
use crate::utils::anilist;
use crate::utils::interaction::{
    actor_id, autocomplete_query, component_defer, component_reply_panel, component_update_panel,
    defer, edit_panel, is_admin, modal_reply_panel, reply_panel, respond_autocomplete, string_option,
    user_option,
};

const COLLECTION_PREFIX: &str = "col:";
const TRADE_PREFIX: &str = "trade:";
const ADMIN_PREFIX: &str = "coladmin:";
const PAGE_SIZE: usize = 5;

static POOL_REFRESHING: AtomicBool = AtomicBool::new(false);

const CHARACTER_QUERY: &str = r#"
query ($page: Int, $perPage: Int) {
  Page(page: $page, perPage: $perPage) {
    characters(sort: FAVOURITES_DESC) {
      id
      name { full native }
      image { large }
      description(asHtml: false)
      favourites
      gender
      siteUrl
      media(perPage: 10, sort: POPULARITY_DESC) {
        nodes { type isAdult title { english romaji native } }
      }
    }
  }
}
"#;

fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .replace(['\r', '\n'], " ")
        .trim()
        .to_string()
}

fn clean_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_anilist_character(item: &Value, settings: &CollectionSettings, now: i64) -> Option<CharacterRow> {
    let id = item.get("id")?.as_i64()?;
    let names = item.get("name")?;
    let name = clean_text(&text_of(names, "full"));
    let name = if name.is_empty() { clean_text(&text_of(names, "native")) } else { name };
    if name.is_empty() {
        return None;
    }
    let image = text_of(item.get("image")?, "large");
    if image.is_empty() {
        return None;
    }
    let nodes = item.get("media")?.get("nodes")?.as_array()?;
    let mut has_anime = false;
    let mut has_manga = false;
    let mut series = Vec::new();
    for node in nodes {
        if node.get("isAdult").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        let kind = node.get("type").and_then(Value::as_str).unwrap_or("");
        if kind == "ANIME" {
            has_anime = true;
        } else if kind == "MANGA" {
            has_manga = true;
        } else {
            continue;
        }
        if let Some(title) = node.get("title") {
            let title = [text_of(title, "english"), text_of(title, "romaji"), text_of(title, "native")]
                .into_iter()
                .find(|value| !value.is_empty());
            if let Some(title) = title.map(|value| clean_text(&value))
                && !series.contains(&title)
            {
                series.push(title);
            }
        }
    }
    if !has_anime && !has_manga {
        return None;
    }
    let favourites = item.get("favourites").and_then(Value::as_i64).unwrap_or(0);
    let rarity = settings.rarity_for(favourites).to_string();
    let value = settings.value_for(&rarity, favourites);
    let primary_series = series.first().cloned().unwrap_or_else(|| "Nieznana seria".into());
    let description = clean_text(&text_of(item, "description"));
    let site_url = {
        let raw = text_of(item, "siteUrl");
        if raw.is_empty() { format!("https://anilist.co/character/{id}") } else { raw }
    };
    Some(CharacterRow {
        character_id: id,
        name,
        native_name: clean_text(&text_of(names, "native")),
        image,
        site_url,
        description: description.chars().take(1200).collect(),
        favourites,
        gender: clean_text(&text_of(item, "gender")),
        has_anime,
        has_manga,
        series: primary_series,
        series_json: series.into_iter().take(6).collect(),
        rarity,
        value,
        updated_at: now,
        blocked: false,
    })
}

async fn ensure_pool(settings: &CollectionSettings) -> Result<(), String> {
    let now = collection::now_epoch();
    let fresh = collection::character_count() > 0
        && now - collection::pool_last_refresh() < settings.pool_refresh_hours.max(1) * 3600;
    if fresh {
        return Ok(());
    }
    if POOL_REFRESHING.swap(true, Ordering::SeqCst) {
        let started = std::time::Instant::now();
        while POOL_REFRESHING.load(Ordering::SeqCst) && started.elapsed().as_secs() < 12 {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        }
        if collection::character_count() > 0 {
            return Ok(());
        }
        return Err("Trwa odświeżanie puli postaci. Spróbuj ponownie za chwilę.".into());
    }
    let result = async {
        let pages = (1..=6).map(|page| {
            let settings = settings.clone();
            async move {
                if let Some(data) = anilist::query(
                    CHARACTER_QUERY,
                    json!({ "page": page, "perPage": 50 }),
                    1800,
                )
                .await
                    && let Some(items) = data
                        .get("Page")
                        .and_then(|p| p.get("characters"))
                        .and_then(Value::as_array)
                {
                    return items
                        .iter()
                        .filter_map(|item| parse_anilist_character(item, &settings, collection::now_epoch()))
                        .collect::<Vec<_>>();
                }
                Vec::new()
            }
        });
        let batches = join_all(pages).await;
        let chars: Vec<CharacterRow> = batches.into_iter().flatten().collect();
        if chars.is_empty() {
            return Err("AniList nie zwrócił żadnych postaci. Spróbuj ponownie za chwilę.".into());
        }
        collection::upsert_characters(&chars)?;
        Ok(())
    }
    .await;
    POOL_REFRESHING.store(false, Ordering::SeqCst);
    result
}

fn admin_component(interaction: &ComponentInteraction) -> bool {
    let perms = interaction
        .member
        .as_ref()
        .and_then(|member| member.permissions)
        .unwrap_or(interaction.app_permissions);
    perms.contains(Permissions::ADMINISTRATOR)
}

fn modal_is_admin(interaction: &ModalInteraction) -> bool {
    let perms = interaction
        .member
        .as_ref()
        .and_then(|member| member.permissions)
        .unwrap_or(interaction.app_permissions);
    perms.contains(Permissions::ADMINISTRATOR)
}

fn channel_allowed(settings: &CollectionSettings, channel_id: u64) -> bool {
    let key = channel_id.to_string();
    if settings.excluded_channels.iter().any(|value| value.trim() == key) {
        return false;
    }
    settings.allowed_channels.is_empty()
        || settings.allowed_channels.iter().any(|value| value.trim() == key)
}

fn format_stars(rarity: &str) -> String {
    "★".repeat(collection::rarity_stars(rarity) as usize)
}

fn rarity_badge(rarity: &str) -> String {
    format!("{} {}", format_stars(rarity), collection::rarity_label(rarity))
}

async fn user_display(ctx: &Context, guild_id: Option<u64>, user_id: &str) -> (String, String) {
    let Ok(raw_id) = user_id.parse::<u64>() else {
        return (format!("<@{user_id}>"), String::new());
    };
    let uid = UserId::new(raw_id);
    if let Some(gid) = guild_id
        && let Some(guild) = ctx.cache.guild(serenity::all::GuildId::new(gid))
        && let Some(member) = guild.members.get(&uid)
    {
        let avatar = member
            .avatar_url()
            .or_else(|| member.user.avatar_url())
            .unwrap_or_else(|| member.user.default_avatar_url());
        return (member.display_name().to_string(), avatar);
    }
    if let Ok(user) = ctx.http.get_user(uid).await {
        let avatar = user
            .avatar_url()
            .unwrap_or_else(|| user.default_avatar_url());
        return (user.display_name().to_string(), avatar);
    }
    (format!("<@{user_id}>"), String::new())
}

fn profile_frame_color(guild: &str, user: &str) -> Option<[u8; 3]> {
    crate::storage::progression::active_effects(guild, user)
        .into_iter()
        .find(|(_, t, _, _, _, _)| t == "PROFILE_FRAME")
        .map(|(_, _, _value, source, _, _)| match source.as_str() {
            s if s.contains("Złota") || s.contains("Golden") => [245, 158, 11],
            s if s.contains("Błękitna") || s.contains("Blue") => [59, 130, 246],
            _ => [236, 72, 153],
        })
}

async fn render_card_png(
    ch: &CharacterRow,
    status: &str,
    owner_name: Option<String>,
    owner_avatar_url: Option<String>,
    frame: Option<[u8; 3]>,
) -> Option<Vec<u8>> {
    let image = crate::utils::images::load(&ch.image).await;
    let owner_avatar = match owner_avatar_url {
        Some(url) if !url.is_empty() => crate::utils::images::load_avatar(&url).await,
        _ => None,
    };
    let name = ch.name.clone();
    let native = ch.native_name.clone();
    let series = ch.series.clone();
    let rarity = ch.rarity.clone();
    let stars = collection::rarity_stars(&ch.rarity);
    let favourites = ch.favourites.max(0) as u64;
    let value = ch.value;
    let character_id = ch.character_id.max(0) as u64;
    let status = status.to_string();
    crate::utils::runtime::render(move || {
        card::render_collection_card_framed(
            &name,
            &native,
            &series,
            &rarity,
            stars,
            favourites,
            value,
            character_id,
            &status,
            owner_name.as_deref(),
            owner_avatar.as_deref(),
            image.as_ref(),
            frame,
        )
    })
    .await
}

fn status_label(rack: &ActiveRoll, owned: bool, viewer_is_owner: bool, expired: bool) -> String {
    if owned {
        if viewer_is_owner { "TWOJA KOLEKCJA".into() } else { "ZAJĘTA".into() }
    } else if expired || rack.status == "expired" {
        "WYGASŁA".into()
    } else {
        "DOSTĘPNA".into()
    }
}

async fn build_roll_panel(
    ctx: &Context,
    roll: &ActiveRoll,
    ch: &CharacterRow,
    viewer_id: u64,
    settings: &CollectionSettings,
    png: Option<Vec<u8>>,
) -> ui::Panel {
    let guild_id = roll.guild_id.parse::<u64>().ok();
    let now = collection::now_epoch();
    let owner = collection::owner_of(&roll.guild_id, roll.character_id);
    let owner_id = owner.as_ref().map(|(id, _, _, _)| id.clone());
    let viewer_owned = owner_id.as_deref() == Some(viewer_id.to_string().as_str());
    let expired = roll.status == "claimed"
        || roll.status == "expired"
        || now >= roll.expires_at;
    let status_text = status_label(roll, owner.is_some(), viewer_owned, expired);

    let (owner_name, owner_avatar_url) = match owner_id.as_deref() {
        Some(id) => {
            let (name, url) = user_display(ctx, guild_id, id).await;
            (Some(name), Some(url))
        }
        None => (None, None),
    };
    let png = match png {
        Some(png) => Some(png),
        None => render_card_png(ch, &status_text, owner_name, owner_avatar_url, profile_frame_color(&roll.guild_id, &viewer_id.to_string())).await,
    };

    let limits = collection::limits_info(&roll.guild_id, &viewer_id.to_string(), settings, now);
    let (_, _, total_rolls) = collection::pity_state(&roll.guild_id, &viewer_id.to_string());
    let (pity_epic, pity_legendary, _) = collection::pity_state(&roll.guild_id, &roll.user_id);
    let mut panel = ui::brand("Losowanie postaci")
        .text(format!(
            "`🎲`〡**{}** — {}\n-# Losowanie wygasa <t:{}:R> (<t:{}:t>)",
            ch.name,
            rarity_badge(&ch.rarity),
            roll.expires_at,
            roll.expires_at
        ))
        .field(
            "`🎯`〡Limity losowań",
            format!(
                "pozostało **{}/{}** • odnowienie <t:{}:R>\n-# Pity: Epic+ {}/{} • Legendarna {}/{} • łącznie {} losowań",
                limits.remaining,
                limits.max,
                limits.reset_at,
                pity_epic,
                settings.pity_epic,
                pity_legendary,
                settings.pity_legendary,
                total_rolls
            ),
        );
    let wishlist_fans = collection::wishlist_fans(&roll.guild_id, ch.character_id);
    if !wishlist_fans.is_empty() {
        let mentions = wishlist_fans
            .iter()
            .take(5)
            .map(|id| format!("<@{id}>"))
            .collect::<Vec<_>>()
            .join(", ");
        panel = panel.text(format!("`💫`〡**Na liście życzeń:** {mentions}"));
    }
    if let Some(png) = png {
        panel = panel.gallery_bytes("postac.png", png);
    } else if !ch.image.is_empty() {
        panel = panel.image(ch.image.clone());
    }

    let econ = crate::storage::economy::get_settings(&roll.guild_id);
    let price = if roll.price > 0 {
        roll.price
    } else {
        crate::storage::economy::character_price(&roll.guild_id, ch).0
    };
    let buyer_balance = crate::storage::economy::get_balance(&roll.guild_id, &viewer_id.to_string());
    let buyer_after = buyer_balance - price;
    let affordable = buyer_balance >= price;
    if let Some((owner_id, claimed_at, tradeable, _)) = owner.as_ref() {
        let (name, avatar) = user_display(ctx, guild_id, owner_id).await;
        let bond = collection::ownership_for_user(&roll.guild_id, owner_id, ch.character_id)
            .map(|row| row.bond_level)
            .unwrap_or(1);
        if viewer_owned {
            panel = panel.text(format!(
                "`💞`〡Masz już tę postać w swojej kolekcji (zdobyta <t:{claimed_at}:R>, więź **{bond}**)."
            ));
        } else if !avatar.is_empty() {
            panel = panel.section(
                avatar,
                format!(
                    "## Właściciel: {name}\n-# <@{owner_id}> • przejęta <t:{claimed_at}:R> • więź **{bond}** • {}",
                    if *tradeable { "dostępna do wymiany" } else { "nieudostępniana do wymiany" }
                ),
            );
        } else {
            panel = panel.field(
                "`👤`〡Właściciel",
                format!(
                    "{name} (<@{owner_id}>)\n-# przejęta <t:{claimed_at}:R> • więź **{bond}**"
                ),
            );
        }
    } else if expired {
        panel = panel.text("`⌛`〡Losowanie wygasło — postać wróciła do puli.");
    } else {
        let priority_note = match settings.claim_mode.as_str() {
            "roller_only" => "Tylko autor losowania może przejąć tę kartę.".to_string(),
            "anyone" => "Każdy może przejąć tę kartę.".to_string(),
            _ if viewer_id == roll.user_id.parse::<u64>().unwrap_or(0) => {
                format!("Masz pierwszeństwo do <t:{}:R>, potem karta staje się publiczna.", roll.priority_until)
            }
            _ => format!("Karta zarezerwowana dla <@{}> do <t:{}:t>.", roll.user_id, roll.priority_until),
        };
        let claim_note = if limits.claim_next_at > now {
            format!("Następny zakup z losowania: <t:{}:R>", limits.claim_next_at)
        } else {
            "Możesz teraz kupić postać.".to_string()
        };
        let money_line = if affordable {
            format!(
                "`💰`〡Cena: **{}** • saldo: **{}** • po zakupie: **{}**",
                econ.format_money(price),
                econ.format_money(buyer_balance),
                econ.format_money(buyer_after)
            )
        } else {
            format!(
                "`💰`〡Cena: **{}** • masz: **{}** • brakuje: **{}**\n-# Zarabiaj przez aktywność tekstową, voice, `/daily`, poziomy i osiągnięcia.",
                econ.format_money(price),
                econ.format_money(buyer_balance),
                econ.format_money((price - buyer_balance).max(0))
            )
        };
        panel = panel.text(format!(
            "`✨`〡**Dostępna do zakupu!**\n{money_line}\n-# {priority_note}\n-# {claim_note} • oferta wygasa <t:{}:R>",
            roll.expires_at
        ));
    }

    let roll_id = roll.roll_id.as_str();
    let mut buttons = Vec::new();
    if owner.is_none() && !expired {
        let claim_available = limits.claim_next_at <= now && affordable;
        let label = if limits.claim_next_at > now {
            "Limit zakupów".to_string()
        } else if affordable {
            format!("Kup za {} {}", price, econ.currency_symbol)
        } else {
            format!("Brakuje {} {}", (price - buyer_balance).max(0), econ.currency_symbol)
        };
        buttons.push(
            ui::button(
                format!("{COLLECTION_PREFIX}claim:{roll_id}"),
                label,
                if claim_available { ButtonStyle::Success } else { ButtonStyle::Secondary },
            )
            .disabled(!claim_available),
        );
    }
    if owner.is_some()
        && !viewer_owned
        && settings.trade_enabled
        && let Some((owner_id, _, tradeable, _)) = owner.as_ref()
        && *tradeable
    {
        buttons.push(ui::button(
            format!("{COLLECTION_PREFIX}tradeoff:{owner_id}:{}", ch.character_id),
            "Zaproponuj wymianę",
            ButtonStyle::Secondary,
        ));
    }
    buttons.push(ui::button(
        format!("{COLLECTION_PREFIX}reroll:{roll_id}"),
        "Losuj ponownie",
        ButtonStyle::Secondary,
    ));
    buttons.push(ui::button(
        format!("{COLLECTION_PREFIX}details:{}", ch.character_id),
        "Szczegóły",
        ButtonStyle::Secondary,
    ));
    panel = panel.buttons({
        buttons.push(ui::link_button(ch.site_url.clone(), "AniList"));
        buttons
    });
    panel.footer()
}

async fn generate_roll(
    ctx: &Context,
    guild_id: u64,
    channel_id: u64,
    user_id: u64,
    filter_type: &str,
    replace_roll_id: Option<&str>,
) -> Result<(ActiveRoll, CharacterRow, ui::Panel), String> {
    let guild_key = guild_id.to_string();
    let _ = collection::migrate_guild(&guild_key);
    let settings = collection::get_settings(&guild_key);
    let issues = settings.validate();
    if !issues.is_empty() {
        return Err(issues.join(" "));
    }
    if !channel_allowed(&settings, channel_id) {
        return Err("Losowanie jest wyłączone na tym kanale.".into());
    }
    ensure_pool(&settings).await?;
    let user_key = user_id.to_string();
    let now = collection::now_epoch();
    let limits = collection::limits_info(&guild_key, &user_key, &settings, now);
    if limits.remaining <= 0 {
        return Err(format!(
            "Wykorzystano limit losowań (**{}/{}**). Odnowienie <t:{}:R>.",
            limits.used, limits.max, limits.reset_at
        ));
    }
    if limits.cooldown_until > now {
        return Err(format!(
            "Poczekaj chwilę — kolejne losowanie o <t:{}:R>.",
            limits.cooldown_until
        ));
    }
    let (epic_counter, legendary_counter, _) = collection::pity_state(&guild_key, &user_key);
    let available = collection::rarity_available_counts(&guild_key, filter_type, &settings);
    let Some(rarity) = collection::pick_rarity(&settings, epic_counter, legendary_counter, &available)
    else {
        return Err("Brak postaci w wybranej puli. Spróbuj innego typu losowania.".into());
    };
    let Some(character) = collection::candidate_for_rarity(&guild_key, rarity, filter_type, &settings)
    else {
        return Err("Brak postaci w wybranej puli dla tej rzadkości.".into());
    };
    let roll_id = uuid::Uuid::new_v4().simple().to_string();
    let expiry = now + settings.card_ttl_seconds;
    let priority_until = if settings.claim_mode == "priority" {
        now + settings.claim_priority_seconds
    } else {
        0
    };
    let (price, price_version) = crate::storage::economy::character_price(&guild_key, &character);
    let draft = ActiveRoll {
        roll_id: roll_id.clone(),
        guild_id: guild_key.clone(),
        channel_id: channel_id.to_string(),
        user_id: user_key.clone(),
        character_id: character.character_id,
        rarity: rarity.to_string(),
        filter_type: filter_type.to_string(),
        created_at: now,
        expires_at: expiry,
        priority_until,
        status: "open".into(),
        claimed_by: None,
        claimed_at: None,
        message_id: None,
        price,
        price_version,
    };
    let owner = collection::owner_of(&guild_key, character.character_id);
    let owner_info = match owner.as_ref() {
        Some((id, _, _, _)) => {
            let (name, url) = user_display(ctx, Some(guild_id), id).await;
            (Some(name), Some(url))
        }
        None => (None, None),
    };
    let status = if owner.is_some() { "ZAJĘTA" } else { "DOSTĘPNA" };
    let png = render_card_png(&character, status, owner_info.0, owner_info.1, profile_frame_color(&guild_key, &user_key)).await;
    collection::create_roll(
        collection::CreateRollRequest {
            roll_id: &roll_id,
            guild_id: &guild_key,
            channel_id: &channel_id.to_string(),
            user_id: &user_key,
            character_id: character.character_id,
            rarity,
            filter_type,
            settings: &settings,
            replace_roll_id,
            price,
            price_version,
        },
        now,
    )?;
    let _ = collection::evaluate_achievements(&guild_key, &user_key, now);
    let _ = crate::storage::progression::record_event(
        &guild_key,
        &user_key,
        "ANIME_ROLLS",
        1.0,
        &format!("roll:{guild_key}:{user_key}:{roll_id}"),
        now,
    );
    let _ = (ctx, draft.expires_at);
    let panel = build_roll_panel(ctx, &draft, &character, user_id, &settings, png).await;
    Ok((draft, character, panel))
}

struct LosujCommand;

impl SlashCommand for LosujCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("losuj")
            .description("Wylosuj postać anime z wybranej puli")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "typ", "Wybierz pulę postaci")
                    .add_string_choice("Wszystkie postacie", "all")
                    .add_string_choice("Waifu", "waifu")
                    .add_string_choice("Husbando", "husbando")
                    .add_string_choice("Postacie anime", "anime")
                    .add_string_choice("Postacie mangi", "manga"),
            )
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else {
                reply_panel(ctx, command, ui::error("Brak serwera").footer(), true).await;
                return;
            };
            let filter = string_option(command, "typ").unwrap_or_else(|| "all".into());
            defer(ctx, command, false).await;
            match generate_roll(ctx, guild_id.get(), command.channel_id.get(), actor_id(command).get(), &filter, None).await {
                Ok((_, _, panel)) => edit_panel(ctx, command, panel).await,
                Err(message) => {
                    let panel = ui::warn("Nie udało się wylosować").text(message).footer();
                    edit_panel(ctx, command, panel).await;
                }
            }
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(LosujCommand) }
}

#[allow(clippy::too_many_arguments)]
fn collection_panel(
    ctx_guild: Option<u64>,
    viewer_mention: &str,
    owner_mention: &str,
    viewer_is_owner: bool,
    entries: &[collection::CollectionEntry],
    summary: &collection::CollectionSummary,
    sort: &str,
    search: &str,
    page: usize,
) -> ui::Panel {
    let _ = (ctx_guild, viewer_mention);
    let pages = entries.len().div_ceil(PAGE_SIZE).max(1);
    let current = page.min(pages - 1);
    let start = current * PAGE_SIZE;
    let end = (start + PAGE_SIZE).min(entries.len());
    let mut panel = ui::brand("Kolekcja postaci")
        .text(format!(
            "## Kolekcja: {owner_mention}\n`✨`〡Postaci: **{}** • Wartość: **{}** monet",
            summary.count,
            summary.total_value
        ))
        .field(
            "`📊`〡Rzadkości",
            format!(
                "Legendarne **{}** • Epickie **{}** • Rzadkie **{}** • Niepospolite **{}** • Zwykłe **{}**",
                summary.legendary_count,
                summary.epic_count,
                summary.rare_count,
                summary.uncommon_count,
                summary.common_count
            ),
        )
        .field(
            "`🏆`〡Najrzadsza / ulubiona",
            format!(
                "Najrzadsza: **{}**\nUlubiona: **{}**",
                if summary.rarest_name.is_empty() { "brak" } else { summary.rarest_name.as_str() },
                if summary.favorite_name.is_empty() { "brak" } else { summary.favorite_name.as_str() }
            ),
        );
    if !summary.series_counts.is_empty() {
        let series = summary
            .series_counts
            .iter()
            .map(|(name, count)| format!("{name} ({count})"))
            .collect::<Vec<_>>()
            .join(" • ");
        panel = panel.field("`📺`〡Serie", series);
    }
    if entries.is_empty() {
        panel = panel.text("Brak postaci spełniających kryteria. Użyj `/losuj`, aby zdobyć pierwszą!");
    } else {
        let mut select_options = Vec::new();
        for entry in &entries[start..end] {
            let ch = &entry.character;
            let fav = if entry.favorite { " • ⭐ ulubiona" } else { "" };
            panel = panel.section(
                ch.image.clone(),
                format!(
                    "### {} {}{}\n`📺`〡{}\n-# {} • {} • zdobyta <t:{}:R> • więź **{}**",
                    format_stars(&ch.rarity),
                    ch.name,
                    fav,
                    ch.series,
                    collection::rarity_label(&ch.rarity),
                    ch.value,
                    entry.claimed_at,
                    entry.bond_level
                ),
            );
            if select_options.len() < 25 {
                select_options.push(
                    CreateSelectMenuOption::new(
                        format!("{} {}", format_stars(&ch.rarity), ch.name),
                        ch.character_id.to_string(),
                    )
                    .description(format!(
                        "{} • {} • więź {}",
                        collection::rarity_label(&ch.rarity),
                        ch.value,
                        entry.bond_level
                    )),
                );
            }
        }
        let select = CreateSelectMenu::new(
            "col:pick",
            CreateSelectMenuKind::String {
                options: select_options.into(),
            },
        )
        .placeholder("Wybierz postać, aby zobaczyć profil");
        panel = panel.row(serenity::all::CreateActionRow::select_menu(select));
    }
    let owner_key = owner_mention
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim_start_matches('@')
        .trim_start_matches('!')
        .to_string();
    let mut buttons = Vec::new();
    buttons.push(
        ui::button(
            format!("{COLLECTION_PREFIX}page:{owner_key}:{sort}:{}", current.saturating_sub(1)),
            "◀ Poprzednia",
            ButtonStyle::Secondary,
        )
        .disabled(current == 0),
    );
    buttons.push(
        ui::button(format!("{COLLECTION_PREFIX}noop"), format!("{} / {}", current + 1, pages), ButtonStyle::Secondary)
            .disabled(true),
    );
    buttons.push(
        ui::button(
            format!("{COLLECTION_PREFIX}page:{owner_key}:{sort}:{}", current + 1),
            "Następna ▶",
            ButtonStyle::Secondary,
        )
        .disabled(current + 1 >= pages),
    );
    if !search.trim().is_empty() {
        panel = panel.small(format!("Wyszukiwanie: `{}`", search.trim()));
    }
    if viewer_is_owner {
        panel = panel.small("Ulubioną postać ustawisz w jej profilu (`/postac`). Sortuj przez `/kolekcja`.");
    }
    panel.buttons(buttons).footer()
}

struct KolekcjaCommand;

impl SlashCommand for KolekcjaCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("kolekcja")
            .description("Pokaż kolekcję postaci anime i statystyki kolekcjonera")
            .add_option(
                CreateCommandOption::new(CommandOptionType::User, "uzytkownik", "Czyją kolekcję pokazać (domyślnie Ty)"),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "sortowanie", "Sortowanie kolekcji")
                    .add_string_choice("Domyślne (wartość)", "value")
                    .add_string_choice("Nazwa", "name")
                    .add_string_choice("Rzadkość", "rarity")
                    .add_string_choice("Popularność", "popularity")
                    .add_string_choice("Data zdobycia", "obtained")
                    .add_string_choice("Poziom więzi", "bond"),
            )
            .add_option(CreateCommandOption::new(CommandOptionType::String, "szukaj", "Szukaj po nazwie lub serii"))
            .add_option(CreateCommandOption::new(CommandOptionType::Integer, "strona", "Numer strony").min_int_value(1))
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else {
                return;
            };
            let guild_key = guild_id.get().to_string();
            let _ = collection::migrate_guild(&guild_key);
            let target = user_option(command, "uzytkownik")
                .map(|user| user.id.get())
                .or_else(|| crate::utils::interaction::user_option_id(command, "uzytkownik").map(|id| id.get()))
                .unwrap_or_else(|| actor_id(command).get());
            let sort = string_option(command, "sortowanie").unwrap_or_else(|| "value".into());
            let search = string_option(command, "szukaj").unwrap_or_default();
            let page = crate::utils::interaction::integer_option(command, "strona")
                .unwrap_or(1)
                .max(1) as usize
                - 1;
            let (entries, summary) = collection::collection_entries(&guild_key, &target.to_string(), &sort, &search);
            let viewer = actor_id(command).get();
            let (_, owner_avatar) = user_display(ctx, Some(guild_id.get()), &target.to_string()).await;
            let owner_mention = owner_avatar;
            let panel = collection_panel(
                Some(guild_id.get()),
                &format!("<@{viewer}>"),
                &format!("<@{target}>"),
                viewer == target,
                &entries,
                &summary,
                &sort,
                &search,
                page,
            );
            let _ = owner_mention;
            reply_panel(ctx, command, panel, false).await;
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(KolekcjaCommand) }
}

async fn profile_panel(
    ctx: &Context,
    guild_id: u64,
    character_id: i64,
    viewer_id: u64,
    with_card: bool,
) -> Option<ui::Panel> {
    let guild_key = guild_id.to_string();
    let ch = collection::get_character(character_id)?;
    let settings = collection::get_settings(&guild_key);
    let owner = collection::owner_of(&guild_key, character_id);
    let viewer_key = viewer_id.to_string();
    let viewer_owned = owner.as_ref().map(|(id, _, _, _)| *id == viewer_key).unwrap_or(false);
    let status = if owner.is_some() {
        if viewer_owned { "TWOJA KOLEKCJA" } else { "ZAJĘTA" }
    } else { "DOSTĘPNA" };
    let owner_info = match owner.as_ref() {
        Some((id, _, _, _)) => {
            let (name, url) = user_display(ctx, Some(guild_id), id).await;
            (Some(name), Some(url))
        }
        None => (None, None),
    };
    let frame = profile_frame_color(&guild_key, &viewer_key);
    let png = if with_card {
        render_card_png(&ch, status, owner_info.0.clone(), owner_info.1.clone(), frame).await
    } else {
        None
    };
    let mut panel = ui::brand(format!("Profil postaci • {}", ch.name))
        .text(format!(
            "`✨`〡{} • {} • wartość **{}**\n-# Popularność: {} ulubionych • ID: `{}`",
            rarity_badge(&ch.rarity),
            ch.series,
            ch.value,
            ch.favourites,
            ch.character_id
        ));
    if let Some([r, g, b]) = frame {
        panel = panel.color(((r as u32) << 16) | ((g as u32) << 8) | (b as u32));
        panel = panel.small("Wyposażona ramka profilu jest widoczna na karcie postaci.");
    }
    if let Some(png) = png {
        panel = panel.gallery_bytes("postac.png", png);
    } else if !ch.image.is_empty() {
        panel = panel.image(ch.image.clone());
    }
    if owner.is_none() {
        panel = panel.text("`🟢`〡Postać jest dostępna — można ją wylosować i przejąć.");
    }
    if !ch.description.is_empty() {
        panel = panel.text(format!(
            "`📖`〡**Opis postaci** (może zawierać spoilery):\n{}",
            ui::trim_utf16(&ch.description, 900)
        ));
    }
    if !ch.series_json.is_empty() {
        panel = panel.field("`📺`〡Serie", ch.series_json.join(" • "));
    }
    if let Some((owner_id, claimed_at, tradeable, _)) = owner.as_ref() {
        let (name, avatar) = user_display(ctx, Some(guild_id), owner_id).await;
        let ownership = collection::ownership_for_user(&guild_key, owner_id, character_id);
        let bond = ownership.as_ref().map(|row| row.bond_level).unwrap_or(1);
        let bond_xp = ownership.as_ref().map(|row| row.bond_xp).unwrap_or(0);
        let favorite = ownership.as_ref().is_some_and(|row| row.favorite);
        if !avatar.is_empty() {
            panel = panel.section(
                avatar,
                format!(
                    "## Właściciel: {name}\n-# <@{owner_id}> • zdobyta <t:{claimed_at}:R> • więź **{bond}** ({}) • {}",
                    collection::bond_title(bond),
                    if *tradeable { "dostępna do wymiany" } else { "bez wymiany" }
                ),
            );
        }
        panel = panel
            .field(
                "`💞`〡Więź",
                format!(
                    "poziom **{}** ({}) • postęp `{} / 45 XP`{}",
                    bond,
                    collection::bond_title(bond),
                    bond_xp,
                    if favorite { " • ⭐ ulubiona" } else { "" }
                ),
            );
        let history = collection::ownership_history(&guild_key, character_id, 5);
        if !history.is_empty() {
            let text = history
                .iter()
                .map(|row| {
                    format!(
                        "{} <@{}> <t:{}:R>",
                        match row.action.as_str() {
                            "claimed" => "przejęcie",
                            "trade" => "wymiana",
                            "released" => "wypuszczenie",
                            "admin_transfer" => "transfer administracyjny",
                            "admin_released" => "usunięcie administracyjne",
                            "migrated" => "migracja",
                            _ => "zdarzenie",
                        },
                        row.user_id,
                        row.created_at
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            panel = panel.field("`📜`〡Historia właścicieli", text);
        }
        let mut buttons = Vec::new();
        if viewer_owned {
            buttons.push(ui::button(
                format!("{COLLECTION_PREFIX}favorite:{character_id}"),
                if favorite { "Usuń z ulubionych" } else { "Ustaw jako ulubioną" },
                ButtonStyle::Secondary,
            ));
            buttons.push(ui::button(
                format!("{COLLECTION_PREFIX}bond:{character_id}"),
                "Zwiększ więź",
                ButtonStyle::Primary,
            ));
            if settings.release_enabled {
                buttons.push(ui::button(
                    format!("{COLLECTION_PREFIX}release:{character_id}"),
                    "Wypuść postać",
                    ButtonStyle::Danger,
                ));
            }
        } else if settings.trade_enabled && *tradeable {
            buttons.push(ui::button(
                format!("{COLLECTION_PREFIX}tradeoff:{owner_id}:{character_id}"),
                "Zaproponuj wymianę",
                ButtonStyle::Secondary,
            ));
        }
        buttons.push(ui::link_button(ch.site_url.clone(), "AniList"));
        panel = panel.buttons(buttons);
    } else {
        panel = panel.buttons(vec![ui::link_button(ch.site_url.clone(), "AniList")]);
    }
    Some(panel.footer())
}

struct PostacCommand;

impl SlashCommand for PostacCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("postac")
            .description("Pokaż szczegółowy profil postaci anime")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "nazwa", "Nazwa postaci (wybierz z podpowiedzi)")
                    .required(true)
                    .set_autocomplete(true),
            )
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else {
                return;
            };
            let guild_key = guild_id.get().to_string();
            let _ = collection::migrate_guild(&guild_key);
            let term = string_option(command, "nazwa").unwrap_or_default();
            let character = collection::search_characters(&term, 5).into_iter().find(|ch| {
                ch.name.eq_ignore_ascii_case(term.trim())
                    || ch.character_id.to_string() == term.trim()
            }).or_else(|| collection::search_characters(&term, 1).into_iter().next());
            let Some(ch) = character else {
                let panel = ui::warn("Nie znaleziono postaci")
                    .text("Użyj autocomplete albo najpierw wylosuj postacie komendą `/losuj`.")
                    .footer();
                reply_panel(ctx, command, panel, true).await;
                return;
            };
            defer(ctx, command, false).await;
            match profile_panel(ctx, guild_id.get(), ch.character_id, actor_id(command).get(), true).await {
                Some(panel) => edit_panel(ctx, command, panel).await,
                None => edit_panel(ctx, command, ui::error("Nie udało się wczytać profilu").footer()).await,
            }
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(PostacCommand) }
}

fn wishlist_panel(guild_id: &str, user_id: &str) -> ui::Panel {
    let entries = collection::wishlist_entries(guild_id, user_id);
    let settings = collection::get_settings(guild_id);
    let mut panel = ui::brand("Wishlist").text(format!(
        "`💫`〡Lista życzeń: **{}/{}**\n-# Dodawaj i usuwaj postacie komendą `/wishlist akcja:... postac:...`",
        entries.len(),
        settings.wishlist_limit.max(0)
    ));
    if entries.is_empty() {
        panel = panel.text("Lista życzeń jest pusta.");
    }
    for (ch, added_at, notify) in &entries {
        let owner = collection::owner_of(guild_id, ch.character_id);
        let owner_text = match owner {
            Some((id, _, _, _)) => format!("właściciel: <@{id}>"),
            None => "dostępna".to_string(),
        };
        panel = panel.field(
            format!("{} {} {}", format_stars(&ch.rarity), ch.name, if *notify { "🔔" } else { "🔕" }),
            format!("{}\n-# {} • dodano <t:{}:R>", ch.series, owner_text, added_at),
        );
    }
    panel
        .buttons(vec![
            ui::button(
                format!("{COLLECTION_PREFIX}wish_notify"),
                "Przełącz powiadomienia",
                ButtonStyle::Secondary,
            ),
        ])
        .footer()
}

struct WishlistCommand;

impl SlashCommand for WishlistCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("wishlist")
            .description("Zarządzaj listą wymarzonych postaci anime")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "akcja", "Operacja na liście życzeń")
                    .add_string_choice("Pokaż listę", "pokaz")
                    .add_string_choice("Dodaj postać", "dodaj")
                    .add_string_choice("Usuń postać", "usun"),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "postac", "Postać do dodania lub usunięcia")
                    .set_autocomplete(true),
            )
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else {
                return;
            };
            let guild_key = guild_id.get().to_string();
            let _ = collection::migrate_guild(&guild_key);
            let user_id = actor_id(command).get().to_string();
            let settings = collection::get_settings(&guild_key);
            let action = string_option(command, "akcja").unwrap_or_else(|| "pokaz".into());
            let term = string_option(command, "postac").unwrap_or_default();
            let mut message = String::new();
            if action == "dodaj" || action == "usun" {
                let character = collection::search_characters(&term, 5)
                    .into_iter()
                    .find(|ch| ch.name.eq_ignore_ascii_case(term.trim()) || ch.character_id.to_string() == term.trim())
                    .or_else(|| collection::search_characters(&term, 1).into_iter().next());
                let Some(ch) = character else {
                    message = "Nie znaleziono wybranej postaci.".into();
                    let panel = ui::warn("Wishlist").text(message).footer();
                    reply_panel(ctx, command, panel, true).await;
                    return;
                };
                let result = if action == "dodaj" {
                    collection::wishlist_add(&guild_key, &user_id, ch.character_id, settings.wishlist_limit, collection::now_epoch())
                        .map(|_| format!("Dodano **{}** do listy życzeń.", ch.name))
                } else if collection::wishlist_remove(&guild_key, &user_id, ch.character_id) {
                    Ok(format!("Usunięto **{}** z listy życzeń.", ch.name))
                } else {
                    Err("Tej postaci nie było na liście życzeń.".into())
                };
                match result {
                    Ok(text) => message = text,
                    Err(err) => {
                        let panel = ui::warn("Wishlist").text(err).footer();
                        reply_panel(ctx, command, panel, true).await;
                        return;
                    }
                }
            }
            let mut panel = wishlist_panel(&guild_key, &user_id);
            if !message.is_empty() {
                panel = panel.small(message);
            }
            reply_panel(ctx, command, panel, true).await;
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(WishlistCommand) }
}

fn trade_status_label(status: &str) -> &'static str {
    match status {
        "draft" => "Szkic — dodaj postacie i wyślij ofertę",
        "pending" => "Oczekuje na akceptację odbiorcy",
        "target_accepted" => "Odbiorca zaakceptował — czekamy na potwierdzenie autora",
        "completed" => "Zakończona",
        "declined" => "Odrzucona",
        "cancelled" => "Anulowana",
        "expired" => "Wygasła",
        _ => "Nieznany status",
    }
}

fn trade_panel(guild_id: &str, trade: &TradeRow, viewer_id: u64) -> ui::Panel {
    let items = collection::trade_items(&trade.id);
    let offered: Vec<&collection::TradeItem> = items.iter().filter(|item| item.direction == "offer").collect();
    let requested: Vec<&collection::TradeItem> = items.iter().filter(|item| item.direction == "request").collect();
    let format_items = |list: Vec<&collection::TradeItem>| {
        if list.is_empty() {
            "`brak`".to_string()
        } else {
            list.into_iter()
                .map(|item| format!("{} **{}** ({})", format_stars(&item.rarity), item.name, item.value))
                .collect::<Vec<_>>()
                .join("\n")
        }
    };
    let mut panel = ui::brand("Wymiana postaci")
        .text(format!(
            "## <@{}> ⇄ <@{}>\n`📌`〡Status: **{}**\n-# Wygasa <t:{}:R>",
            trade.from_user_id,
            trade.to_user_id,
            trade_status_label(&trade.status),
            trade.expires_at
        ))
        .field(
            format!("`🎁`〡<@{}> oddaje", trade.from_user_id),
            format!(
                "{}{}",
                format_items(offered),
                if trade.offered_crystals > 0 { format!("\n`💎`〡**{}** monet", trade.offered_crystals) } else { String::new() }
            ),
        )
        .field(
            format!("`🎁`〡<@{}> oddaje", trade.to_user_id),
            format!(
                "{}{}",
                format_items(requested),
                if trade.requested_crystals > 0 { format!("\n`💎`〡**{}** monet", trade.requested_crystals) } else { String::new() }
            ),
        );
    let viewer_is_sender = viewer_id.to_string() == trade.from_user_id;
    let viewer_is_target = viewer_id.to_string() == trade.to_user_id;
    if trade.status == "draft" && viewer_is_sender {
        let sender_entries = collection::owned_entries_shuffled(guild_id, &trade.from_user_id, 25);
        let target_entries = collection::owned_entries_shuffled(guild_id, &trade.to_user_id, 25);
        let make_options = |entries: &[collection::CollectionEntry]| {
            entries
                .iter()
                .map(|entry| {
                    CreateSelectMenuOption::new(
                        format!("{} {}", format_stars(&entry.character.rarity), entry.character.name),
                        entry.character.character_id.to_string(),
                    )
                    .description(format!("{} • {}", collection::rarity_label(&entry.character.rarity), entry.character.value))
                })
                .collect::<Vec<_>>()
        };
        let offer_options = make_options(&sender_entries);
        if !offer_options.is_empty() {
            let menu = CreateSelectMenu::new(
                format!("{TRADE_PREFIX}offer:{}", trade.id),
                CreateSelectMenuKind::String { options: offer_options.into() },
            )
            .placeholder("Dodaj postać do oddania");
            panel = panel.row(serenity::all::CreateActionRow::select_menu(menu));
        }
        let request_options = make_options(&target_entries);
        if !request_options.is_empty() {
            let menu = CreateSelectMenu::new(
                format!("{TRADE_PREFIX}request:{}", trade.id),
                CreateSelectMenuKind::String { options: request_options.into() },
            )
            .placeholder("Dodaj postać oczekiwaną");
            panel = panel.row(serenity::all::CreateActionRow::select_menu(menu));
        }
        panel = panel.buttons(vec![
            ui::button(format!("{TRADE_PREFIX}send:{}", trade.id), "Wyślij ofertę", ButtonStyle::Primary),
            ui::button(format!("{TRADE_PREFIX}decline:{}", trade.id), "Anuluj", ButtonStyle::Secondary),
        ]);
    } else if trade.status == "pending" && viewer_is_target {
        panel = panel.buttons(vec![
            ui::button(format!("{TRADE_PREFIX}accept:{}", trade.id), "Akceptuj", ButtonStyle::Primary),
            ui::button(format!("{TRADE_PREFIX}decline:{}", trade.id), "Odrzuć", ButtonStyle::Danger),
        ]);
    } else if trade.status == "target_accepted" {
        if viewer_is_sender {
            panel = panel.buttons(vec![
                ui::button(format!("{TRADE_PREFIX}confirm:{}", trade.id), "Potwierdź finalizację", ButtonStyle::Primary),
                ui::button(format!("{TRADE_PREFIX}decline:{}", trade.id), "Anuluj", ButtonStyle::Secondary),
            ]);
        } else if viewer_is_target {
            panel = panel.buttons(vec![
                ui::button(format!("{TRADE_PREFIX}decline:{}", trade.id), "Odrzuć", ButtonStyle::Danger),
            ]);
        }
    }
    panel.footer()
}

struct WymianaCommand;

impl SlashCommand for WymianaCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("wymiana")
            .description("Zaproponuj bezpieczną wymianę lub prezent postaci anime")
            .add_option(
                CreateCommandOption::new(CommandOptionType::User, "uzytkownik", "Odbiorca wymiany").required(true),
            )
            .add_option(CreateCommandOption::new(CommandOptionType::Integer, "krysztaly", "Monety oferowane przez Ciebie").min_int_value(0))
            .add_option(CreateCommandOption::new(CommandOptionType::Integer, "oczekiwane-krysztaly", "Monety oczekiwane od odbiorcy").min_int_value(0))
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else {
                return;
            };
            let Some(target) = user_option(command, "uzytkownik") else {
                reply_panel(ctx, command, ui::error("Nie znaleziono użytkownika").footer(), true).await;
                return;
            };
            let from_id = actor_id(command).get();
            let to_id = target.id.get();
            if from_id == to_id || target.bot() {
                reply_panel(ctx, command, ui::warn("Nieprawidłowy odbiorca").text("Wybierz innego człowieka.").footer(), true).await;
                return;
            }
            let guild_key = guild_id.get().to_string();
            let _ = collection::migrate_guild(&guild_key);
            let settings = collection::get_settings(&guild_key);
            if !settings.trade_enabled {
                reply_panel(ctx, command, ui::warn("Wymiana wyłączona").text("Administrator wyłączył handel postaciami.").footer(), true).await;
                return;
            }
            let offered_crystals = crate::utils::interaction::integer_option(command, "krysztaly").unwrap_or(0).max(0);
            let requested_crystals = crate::utils::interaction::integer_option(command, "oczekiwane-krysztaly").unwrap_or(0).max(0);
            if offered_crystals > collection::wallet_balance(&guild_key, &from_id.to_string()) {
                reply_panel(ctx, command, ui::warn("Za mało monet").text("Nie masz wystarczającej liczby monet.").footer(), true).await;
                return;
            }
            match collection::trade_create(&guild_key, &from_id.to_string(), &to_id.to_string(), offered_crystals, requested_crystals, collection::now_epoch()) {
                Ok(trade) => {
                    let panel = trade_panel(&guild_key, &trade, from_id);
                    reply_panel(ctx, command, panel, false).await;
                }
                Err(err) => {
                    reply_panel(ctx, command, ui::error("Nie udało się utworzyć wymiany").text(err).footer(), true).await;
                }
            }
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(WymianaCommand) }
}

fn center_panel(guild_id: &str, user_id: &str, view: &str, rank_period: &str) -> ui::Panel {
    let settings = collection::get_settings(guild_id);
    let now = collection::now_epoch();
    let limits = collection::limits_info(guild_id, user_id, &settings, now);
    let (epic, legendary, total_rolls) = collection::pity_state(guild_id, user_id);
    let (entries, summary) = collection::collection_entries(guild_id, user_id, "value", "");
    let achievements = collection::achievements_view(guild_id, user_id);
    let unlocked = achievements.iter().filter(|a| a.unlocked_at.is_some()).count();
    let wishlist = collection::wishlist_entries(guild_id, user_id);
    let trades = collection::active_trades_for(guild_id, user_id, now);
    let crystals = collection::wallet_balance(guild_id, user_id);
    match view {
        "collection" => collection_panel(None, "", &format!("<@{user_id}>"), true, &entries, &summary, "value", "", 0),
        "wishlist" => wishlist_panel(guild_id, user_id),
        "achievements" => {
            let mut panel = ui::brand("Osiągnięcia kolekcjonera").text(format!(
                "`🏅`〡Odblokowano **{}/{}** osiągnięć",
                unlocked,
                achievements.len()
            ));
            for achievement in &achievements {
                let status = achievement.unlocked_at.map(|t| format!("<t:{t}:R>")).unwrap_or_else(|| "zablokowane".into());
                panel = panel.field(
                    format!("{} {}", if achievement.unlocked_at.is_some() { "✅" } else { "🔒" }, achievement.label),
                    format!("{}\n-# {} • nagroda: **{}** monet", achievement.description, status, achievement.reward_crystals),
                );
            }
            panel.footer()
        }
        "trades" => {
            let mut panel = ui::brand("Aktywne wymiany").text(format!("`🤝`〡Aktywne oferty: **{}**", trades.len()));
            if trades.is_empty() {
                panel = panel.text("Brak aktywnych wymian. Użyj `/wymiana`, aby zaproponować wymianę.");
            }
            for trade in &trades {
                panel = panel.field(
                    format!("`#`〡<@{}> ⇄ <@{}>", trade.from_user_id, trade.to_user_id),
                    format!("{}\n-# wygasa <t:{}:R>", trade_status_label(&trade.status), trade.expires_at),
                );
            }
            panel.footer()
        }
        "crystals" => {
            let history = collection::crystal_history(guild_id, user_id, 10);
            let mut panel = ui::brand("Monety kolekcjonera").field(
                "`💎`〡Saldo",
                format!("**{}** monet", crystals),
            );
            if history.is_empty() {
                panel = panel.text("Brak historii transakcji.");
            } else {
                let text = history
                    .iter()
                    .map(|(amount, reason, reference, created, _)| {
                        format!("`{:+}` • {} • {} • <t:{}:R>", amount, reason, reference, created)
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                panel = panel.field("`📜`〡Historia", text);
            }
            panel.footer()
        }
        "ranking" => {
            let mut panel = ui::brand("Rankingi kolekcjonerów").text(format!(
                "`🏆`〡Okres: **{}**",
                match rank_period {
                    "weekly" => "tydzień",
                    "monthly" => "miesiąc",
                    _ => "ogólny",
                }
            ));
            for (kind, title) in [
                ("count", "Największe kolekcje"),
                ("value", "Najcenniejsze kolekcje"),
                ("legendary", "Najwięcej legendarnych"),
                ("trades", "Najwięcej wymian"),
                ("bond", "Najwyższy poziom więzi"),
            ] {
                let rows = collection::leaderboard(guild_id, kind, rank_period);
                let text = if rows.is_empty() {
                    "brak danych".to_string()
                } else {
                    rows.iter()
                        .take(5)
                        .enumerate()
                        .map(|(i, row)| {
                            let extra = match kind {
                                "trades" => format!("{} wymian", row.value),
                                "bond" => format!("{} XP więzi", row.value),
                                "legendary" => format!("{} legendarnych", row.value),
                                _ => format!("{}", row.value),
                            };
                            format!("**#{}** <@{}> — {}", i + 1, row.user_id, extra)
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                panel = panel.field(format!("`🏆`〡{title}"), text);
            }
            let menu = CreateSelectMenu::new(
                "col:rankperiod",
                CreateSelectMenuKind::String {
                    options: vec![
                        CreateSelectMenuOption::new("Ogólny", "all"),
                        CreateSelectMenuOption::new("Tygodniowy", "weekly"),
                        CreateSelectMenuOption::new("Miesięczny", "monthly"),
                    ].into(),
                },
            )
            .placeholder("Zmień okres rankingu");
            panel.row(serenity::all::CreateActionRow::select_menu(menu)).footer()
        }
        _ => {
            let active_trade_text = if trades.is_empty() {
                "brak".to_string()
            } else {
                format!("{} aktywnych", trades.len())
            };
            ui::brand("Centrum kolekcjonera")
                .text(format!(
                    "## Kolekcjoner <@{user_id}>\n`💎`〡Monety: **{crystals}** • `🏅`〡Osiągnięcia: **{unlocked}/{}** • `💫`〡Wishlist: **{}/{}**",
                    achievements.len(),
                    wishlist.len(),
                    settings.wishlist_limit
                ))
                .field(
                    "`🎲`〡Limity losowań",
                    format!(
                        "pozostało **{}/{}** • odnowienie <t:{}:R>\n-# cooldown: {} s • reset: pełna godzina ({})",
                        limits.remaining, limits.max, limits.reset_at, settings.roll_cooldown_seconds, settings.roll_reset_timezone
                    ),
                )
                .field(
                    "`💞`〡Limity przejęć",
                    format!(
                        "{} • tryb: {}\n-# limit: co {} h",
                        if limits.claim_next_at > now {
                            format!("następne <t:{}:R>", limits.claim_next_at)
                        } else {
                            "dostępne teraz".to_string()
                        },
                        match settings.claim_mode.as_str() {
                            "roller_only" => "tylko autor losowania",
                            "anyone" => "każdy użytkownik",
                            _ => "pierwszeństwo autora 10 s",
                        },
                        settings.claim_limit_hours
                    ),
                )
                .field(
                    "`🃏`〡Kolekcja",
                    format!(
                        "postaci **{}** • wartość **{}** monet\n-# najrzadsza: {} • ulubiona: {}",
                        summary.count,
                        summary.total_value,
                        if summary.rarest_name.is_empty() { "brak" } else { summary.rarest_name.as_str() },
                        if summary.favorite_name.is_empty() { "brak" } else { summary.favorite_name.as_str() }
                    ),
                )
                .field(
                    "`🎯`〡Pity",
                    format!(
                        "Epic+ **{}/{}** • Legendarna **{}/{}** • łącznie **{}** losowań",
                        epic, settings.pity_epic, legendary, settings.pity_legendary, total_rolls
                    ),
                )
                .field("`🤝`〡Wymiany", active_trade_text)
                .buttons(vec![
                    ui::button(format!("{COLLECTION_PREFIX}center:collection"), "Kolekcja", ButtonStyle::Secondary),
                    ui::button(format!("{COLLECTION_PREFIX}center:wishlist"), "Wishlist", ButtonStyle::Secondary),
                    ui::button(format!("{COLLECTION_PREFIX}center:ranking"), "Rankingi", ButtonStyle::Secondary),
                    ui::button(format!("{COLLECTION_PREFIX}center:achievements"), "Osiągnięcia", ButtonStyle::Secondary),
                    ui::button(format!("{COLLECTION_PREFIX}center:trades"), "Wymiany", ButtonStyle::Secondary),
                    ui::button(format!("{COLLECTION_PREFIX}center:crystals"), "Monety", ButtonStyle::Secondary),
                    ui::button(format!("{COLLECTION_PREFIX}daily"), "Odbierz dzienną nagrodę", ButtonStyle::Primary),
                ])
                .footer()
        }
    }
}

struct KolekcjonerCommand;

impl SlashCommand for KolekcjonerCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("kolekcjoner").description("Otwórz centrum kolekcjonera postaci anime")
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else {
                return;
            };
            let guild_key = guild_id.get().to_string();
            let _ = collection::migrate_guild(&guild_key);
            let user_id = actor_id(command).get().to_string();
            let panel = center_panel(&guild_key, &user_id, "overview", "all");
            reply_panel(ctx, command, panel, true).await;
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(KolekcjonerCommand) }
}

fn admin_panel(guild_id: &str) -> ui::Panel {
    let stats = collection::admin_stats(guild_id);
    let settings = collection::get_settings(guild_id);
    let conflicts = collection::migration_conflict_count(guild_id);
    let field = |key: &str| stats.get(key).and_then(Value::as_i64).unwrap_or(0);
    ui::brand("Kolekcja-admin")
        .text("## `🛠️`〡Zarządzanie Anime Collection 2.0\nWszystkie operacje administracyjne są zapisywane w dzienniku audytu.")
        .field(
            "`📊`〡Przegląd",
            format!(
                "postacie w puli **{}** (zablokowane {}) • kolekcje **{}** • aktywne losowania **{}**\n-# łącznie losowań **{}** • wymiany: aktywne **{}**, zakończone **{}** • monety **{}** • konflikty migracji **{}**",
                field("characters"), field("blockedCharacters"), field("ownerships"), field("activeRolls"),
                field("totalRolls"), field("activeTrades"), field("completedTrades"), field("totalCrystals"), conflicts
            ),
        )
        .field(
            "`⚙️`〡Konfiguracja",
            format!(
                "losowania **{}/h** • cooldown **{} s** • karta **{} s** • przejęcie co **{} h** ({})\n-# szanse: C {}% / U {}% / R {}% / E {}% / L {}% • pity E+ {} / L {} • wishlist {}",
                settings.rolls_per_hour, settings.roll_cooldown_seconds, settings.card_ttl_seconds,
                settings.claim_limit_hours, settings.claim_mode, settings.chance_common, settings.chance_uncommon,
                settings.chance_rare, settings.chance_epic, settings.chance_legendary, settings.pity_epic,
                settings.pity_legendary, settings.wishlist_limit
            ),
        )
        .buttons(vec![
            ui::button(format!("{ADMIN_PREFIX}refresh"), "Odśwież pulę", ButtonStyle::Primary),
            ui::button(format!("{ADMIN_PREFIX}history"), "Historia operacji", ButtonStyle::Secondary),
            ui::button(format!("{ADMIN_PREFIX}export"), "Eksport JSON", ButtonStyle::Secondary),
            ui::button(format!("{ADMIN_PREFIX}cancel"), "Anuluj wymiany", ButtonStyle::Danger),
            ui::button(format!("{ADMIN_PREFIX}modal:reset_limits"), "Reset limitów", ButtonStyle::Secondary),
            ui::button(format!("{ADMIN_PREFIX}modal:grant_rolls"), "Dodaj losowania", ButtonStyle::Secondary),
            ui::button(format!("{ADMIN_PREFIX}modal:change_owner"), "Zmień właściciela", ButtonStyle::Secondary),
            ui::button(format!("{ADMIN_PREFIX}modal:remove_ownership"), "Usuń rekord", ButtonStyle::Danger),
            ui::button(format!("{ADMIN_PREFIX}modal:block_character"), "Zablokuj postać", ButtonStyle::Secondary),
            ui::button(format!("{ADMIN_PREFIX}modal:block_user"), "Zablokuj użytkownika", ButtonStyle::Secondary),
        ])
        .footnote()
}

trait PanelFootExt {
    fn footnote(self) -> ui::Panel;
}
impl PanelFootExt for ui::Panel {
    fn footnote(self) -> ui::Panel {
        self.footer()
    }
}

struct KolekcjaAdminCommand;

impl SlashCommand for KolekcjaAdminCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("kolekcja-admin").description("Panel administracyjny systemu Anime Collection 2.0")
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else {
                return;
            };
            if !is_admin(command) {
                reply_panel(ctx, command, ui::no_permission_panel(Some("Administrator")), true).await;
                return;
            }
            let guild_key = guild_id.get().to_string();
            let _ = collection::migrate_guild(&guild_key);
            reply_panel(ctx, command, admin_panel(&guild_key), true).await;
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(KolekcjaAdminCommand) }
}

// ------------------------------------------------------------------ components

async fn component_roll_claim(ctx: &Context, interaction: &ComponentInteraction, roll_id: &str) {
    let Some(roll) = collection::get_active_roll(roll_id) else {
        component_reply_panel(ctx, interaction, ui::warn("Losowanie wygasło").footer(), true).await;
        return;
    };
    let guild_id = interaction.guild_id.map(|g| g.get()).unwrap_or(0);
    if guild_id == 0 || guild_id.to_string() != roll.guild_id {
        return;
    }
    let settings = collection::get_settings(&roll.guild_id);
    let user_id = interaction.user.id.get();
    let outcome = crate::storage::economy::purchase_character_offer(&roll.guild_id, &user_id.to_string(), roll_id, collection::now_epoch());
    match outcome {
        crate::storage::economy::CharacterPurchaseOutcome::Bought { character, .. } => {
            component_defer(ctx, interaction).await;
            let unlocked = collection::evaluate_achievements(&roll.guild_id, &user_id.to_string(), collection::now_epoch());
            let panel = build_roll_panel(ctx, &roll, &character, user_id, &settings, None).await;
            let panel = if unlocked.is_empty() {
                panel
            } else {
                let names = unlocked.iter().map(|(_, label, reward)| format!("{} (+{} 💎)", label, reward)).collect::<Vec<_>>().join("\n");
                panel.field("`🏅`〡Nowe osiągnięcia", names)
            };
            component_update_panel(ctx, interaction, panel).await;
        }
        crate::storage::economy::CharacterPurchaseOutcome::AlreadyOwned { owner_id } => {
            let panel = if owner_id == user_id.to_string() {
                ui::warn("Masz już tę postać").text("Ta postać jest już w Twojej kolekcji.").footer()
            } else {
                ui::warn("Postać jest już zajęta").text(format!("Należy do <@{owner_id}>.")).footer()
            };
            component_reply_panel(ctx, interaction, panel, true).await;
        }
        crate::storage::economy::CharacterPurchaseOutcome::Expired => {
            component_reply_panel(ctx, interaction, ui::warn("Losowanie wygasło").text("Użyj przycisku „Losuj ponownie”.").footer(), true).await;
        }
        crate::storage::economy::CharacterPurchaseOutcome::AlreadyClaimed => {
            component_reply_panel(ctx, interaction, ui::warn("Karta została już przejęta").footer(), true).await;
        }
        crate::storage::economy::CharacterPurchaseOutcome::PriorityLocked { until } => {
            let panel = ui::warn("Karta jest jeszcze zarezerwowana")
                .text(format!("Osoba losująca ma pierwszeństwo do <t:{until}:t>."))
                .footer();
            component_reply_panel(ctx, interaction, panel, true).await;
        }
        crate::storage::economy::CharacterPurchaseOutcome::RollerOnly => {
            component_reply_panel(ctx, interaction, ui::warn("Tylko autor losowania może przejąć tę kartę").footer(), true).await;
        }
        crate::storage::economy::CharacterPurchaseOutcome::LimitCooldown { next_at } => {
            let panel = ui::cooldown_panel((next_at - collection::now_epoch()).max(1) as u64)
                .text(format!("Następne przejęcie dostępne <t:{next_at}:R>."));
            component_reply_panel(ctx, interaction, panel, true).await;
        }
        crate::storage::economy::CharacterPurchaseOutcome::InsufficientFunds { balance, price, missing } => {
            let panel = ui::warn("Brak środków na zakup")
                .text(format!("Masz **{balance}** monet, cena to **{price}**. Brakuje **{missing}** monet.\n-# Zarabiaj przez aktywność, /daily, poziomy i osiągnięcia."))
                .footer();
            component_reply_panel(ctx, interaction, panel, true).await;
        }
        crate::storage::economy::CharacterPurchaseOutcome::Error(err) => {
            component_reply_panel(ctx, interaction, ui::error("Nie udało się kupić postaci").text(err).footer(), true).await;
        }
        crate::storage::economy::CharacterPurchaseOutcome::Blocked => {
            component_reply_panel(ctx, interaction, ui::error("Brak dostępu").text("Jesteś zablokowany w systemie kolekcjonera.").footer(), true).await;
        }
    }
}

async fn component_roll_reroll(ctx: &Context, interaction: &ComponentInteraction, roll_id: &str) {
    let Some(roll) = collection::get_active_roll(roll_id) else {
        component_reply_panel(ctx, interaction, ui::warn("Losowanie wygasło").text("Użyj `/losuj`, aby wylosować nową postać.").footer(), true).await;
        return;
    };
    if roll.user_id != interaction.user.id.get().to_string() {
        component_reply_panel(ctx, interaction, ui::error("To nie Twoje losowanie").footer(), true).await;
        return;
    }
    let Some(guild_id) = interaction.guild_id else { return; };
    component_defer(ctx, interaction).await;
    match generate_roll(ctx, guild_id.get(), interaction.channel_id.get(), interaction.user.id.get(), &roll.filter_type, Some(roll_id)).await {
        Ok((_, _, panel)) => component_update_panel(ctx, interaction, panel).await,
        Err(message) => {
            let panel = ui::warn("Nie udało się wylosować ponownie").text(message).footer();
            component_update_panel(ctx, interaction, panel).await;
        }
    }
}

struct CollectionButton;

impl ButtonHandler for CollectionButton {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(rest) = id.strip_prefix(COLLECTION_PREFIX) else { return };
            let parts: Vec<&str> = rest.split(':').collect();
            let action = parts.first().copied().unwrap_or("");
            let guild_id = interaction.guild_id.map(|g| g.get()).unwrap_or(0);
            if guild_id == 0 { return; }
            let guild_key = guild_id.to_string();
            match action {
                "claim" => {
                    if let Some(roll_id) = parts.get(1) {
                        component_roll_claim(ctx, interaction, roll_id).await;
                    }
                }
                "reroll" => {
                    if let Some(roll_id) = parts.get(1) {
                        component_roll_reroll(ctx, interaction, roll_id).await;
                    }
                }
                "noop" => { component_defer(ctx, interaction).await; }
                "details" => {
                    let Some(character_id) = parts.get(1).and_then(|v| v.parse::<i64>().ok()) else { return };
                    match profile_panel(ctx, guild_id, character_id, interaction.user.id.get(), true).await {
                        Some(panel) => component_reply_panel(ctx, interaction, panel, true).await,
                        None => component_reply_panel(ctx, interaction, ui::error("Nie znaleziono postaci").footer(), true).await,
                    }
                }
                "favorite" => {
                    let Some(character_id) = parts.get(1).and_then(|v| v.parse::<i64>().ok()) else { return };
                    let user_id = interaction.user.id.get().to_string();
                    let Some(state) = collection::set_favorite(&guild_key, &user_id, character_id) else {
                        component_reply_panel(ctx, interaction, ui::warn("Nie posiadasz tej postaci").footer(), true).await;
                        return;
                    };
                    let panel = if state {
                        ui::success("Dodano do ulubionych").text("Postać będzie wyświetlana na początku kolekcji.").footer()
                    } else {
                        ui::success("Usunięto z ulubionych").footer()
                    };
                    component_reply_panel(ctx, interaction, panel, true).await;
                }
                "bond" => {
                    let Some(character_id) = parts.get(1).and_then(|v| v.parse::<i64>().ok()) else { return };
                    let user_id = interaction.user.id.get().to_string();
                    match collection::increase_bond(&guild_key, &user_id, character_id, collection::now_epoch()) {
                        Ok((xp, level)) => {
                            let unlocked = collection::evaluate_achievements(&guild_key, &user_id, collection::now_epoch());
                            let mut panel = ui::success("Więź wzmocniona")
                                .text(format!("Poziom więzi: **{level}** ({})\n`{}` / 45 XP", collection::bond_title(level), xp));
                            if !unlocked.is_empty() {
                                panel = panel.field("`🏅`〡Nowe osiągnięcia", unlocked.iter().map(|(_, l, r)| format!("{l} (+{r} 💎)")).collect::<Vec<_>>().join("\n"));
                            }
                            component_reply_panel(ctx, interaction, panel.footer(), true).await;
                        }
                        Err(err) => component_reply_panel(ctx, interaction, ui::warn("Więź").text(err).footer(), true).await,
                    }
                }
                "release" => {
                    let Some(character_id) = parts.get(1).and_then(|v| v.parse::<i64>().ok()) else { return };
                    let panel = ui::warn("Potwierdź wypuszczenie postaci")
                        .text("Postać wróci do puli i będzie mogła zostać wylosowana przez innych. Tej operacji nie można cofnąć.")
                        .buttons(vec![
                            ui::button(format!("{COLLECTION_PREFIX}release_confirm:{character_id}"), "Tak, wypuść", ButtonStyle::Danger),
                            ui::button(format!("{COLLECTION_PREFIX}noop"), "Anuluj", ButtonStyle::Secondary),
                        ])
                        .footer();
                    component_reply_panel(ctx, interaction, panel, true).await;
                }
                "release_confirm" => {
                    let Some(character_id) = parts.get(1).and_then(|v| v.parse::<i64>().ok()) else { return };
                    let settings = collection::get_settings(&guild_key);
                    let user_id = interaction.user.id.get().to_string();
                    component_defer(ctx, interaction).await;
                    match collection::release_character(&guild_key, &user_id, character_id, &settings, collection::now_epoch()) {
                        Ok((name, reward)) => {
                            let panel = ui::success("Postać wypuszczona")
                                .text(format!("**{name}** wróciła do puli.{}", if reward > 0 { format!(" Otrzymujesz **{reward}** monet.") } else { String::new() }))
                                .footer();
                            component_update_panel(ctx, interaction, panel).await;
                        }
                        Err(err) => component_update_panel(ctx, interaction, ui::warn("Nie wypuszczono").text(err).footer()).await,
                    }
                }
                "tradeoff" => {
                    let Some(owner_id) = parts.get(1) else { return };
                    let Some(character_id) = parts.get(2).and_then(|v| v.parse::<i64>().ok()) else { return };
                    let settings = collection::get_settings(&guild_key);
                    if !settings.trade_enabled || owner_id == &interaction.user.id.get().to_string() {
                        component_reply_panel(ctx, interaction, ui::warn("Wymiana niedostępna").footer(), true).await;
                        return;
                    }
                    let now = collection::now_epoch();
                    match collection::trade_create(&guild_key, &interaction.user.id.get().to_string(), owner_id, 0, 0, now) {
                        Ok(trade) => {
                            let _ = collection::trade_add_items(&trade.id, owner_id, "request", &[character_id]);
                            let panel = trade_panel(&guild_key, &collection::trade_get(&trade.id).unwrap_or(trade), interaction.user.id.get());
                            component_reply_panel(ctx, interaction, panel, true).await;
                        }
                        Err(err) => component_reply_panel(ctx, interaction, ui::error("Błąd wymiany").text(err).footer(), true).await,
                    }
                }
                "page" => {
                    let owner_id = parts.get(1).copied().unwrap_or("");
                    let sort = parts.get(2).copied().unwrap_or("value");
                    let page = parts.get(3).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
                    let (entries, summary) = collection::collection_entries(&guild_key, owner_id, sort, "");
                    let panel = collection_panel(Some(guild_id), "", &format!("<@{owner_id}>"), interaction.user.id.get().to_string() == owner_id, &entries, &summary, sort, "", page);
                    component_defer(ctx, interaction).await;
                    component_update_panel(ctx, interaction, panel).await;
                }
                "daily" => {
                    let settings = collection::get_settings(&guild_key);
                    match collection::claim_daily_crystals(&guild_key, &interaction.user.id.get().to_string(), &settings, collection::now_epoch()) {
                        Ok(amount) => {
                            let panel = ui::success("Dzienna nagroda odebrana").text(format!("Otrzymujesz **{amount}** monet.")).footer();
                            component_reply_panel(ctx, interaction, panel, true).await;
                        }
                        Err(err) => component_reply_panel(ctx, interaction, ui::warn("Monety").text(err).footer(), true).await,
                    }
                }
                "wish_notify" => {
                    let enabled = collection::wishlist_toggle_notify(&guild_key, &interaction.user.id.get().to_string());
                    let panel = ui::success("Powiadomienia wishlisty")
                        .text(if enabled { "Powiadomienia są włączone." } else { "Powiadomienia są wyłączone." })
                        .footer();
                    component_reply_panel(ctx, interaction, panel, true).await;
                }
                "center" => {
                    let view = parts.get(1).copied().unwrap_or("overview");
                    let panel = center_panel(&guild_key, &interaction.user.id.get().to_string(), view, "all");
                    component_defer(ctx, interaction).await;
                    component_update_panel(ctx, interaction, panel).await;
                }
                _ => {}
            }
        })
    }
}

inventory::submit! {
    ButtonRegistration { key: COLLECTION_PREFIX, create: || Box::new(CollectionButton) }
}

struct CollectionSelect;

impl SelectHandler for CollectionSelect {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(guild_id) = interaction.guild_id else { return };
            let guild_key = guild_id.get().to_string();
            let value = match &interaction.data.kind {
                ComponentInteractionDataKind::StringSelect { values } => values.first().cloned().unwrap_or_default(),
                _ => String::new(),
            };
            if id == "col:pick" {
                if let Ok(character_id) = value.parse::<i64>() {
                    match profile_panel(ctx, guild_id.get(), character_id, interaction.user.id.get(), true).await {
                        Some(panel) => component_reply_panel(ctx, interaction, panel, true).await,
                        None => component_reply_panel(ctx, interaction, ui::error("Nie znaleziono postaci").footer(), true).await,
                    }
                }
            } else if id == "col:rankperiod" {
                let panel = center_panel(&guild_key, &interaction.user.id.get().to_string(), "ranking", &value);
                component_defer(ctx, interaction).await;
                component_update_panel(ctx, interaction, panel).await;
            }
        })
    }
}

inventory::submit! {
    SelectRegistration { key: "col:", create: || Box::new(CollectionSelect) }
}

// ------------------------------------------------------------------ trade components

struct TradeSelect;

impl SelectHandler for TradeSelect {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(rest) = id.strip_prefix(TRADE_PREFIX) else { return };
            let Some((direction, trade_id)) = rest.split_once(':') else { return };
            let Some(trade) = collection::trade_get(trade_id) else {
                component_reply_panel(ctx, interaction, ui::warn("Nie znaleziono oferty").footer(), true).await;
                return;
            };
            let selection: Vec<i64> = match &interaction.data.kind {
                ComponentInteractionDataKind::StringSelect { values } => values.iter().filter_map(|v| v.parse().ok()).collect(),
                _ => Vec::new(),
            };
            let result = match direction {
                "offer" => collection::trade_add_items(trade_id, &interaction.user.id.get().to_string(), "offer", &selection),
                "request" => collection::trade_add_items(trade_id, &interaction.user.id.get().to_string(), "request", &selection),
                _ => return,
            };
            match result {
                Ok(()) => {
                    let updated = collection::trade_get(trade_id).unwrap_or(trade);
                    let panel = trade_panel(&updated.guild_id, &updated, interaction.user.id.get());
                    component_defer(ctx, interaction).await;
                    component_update_panel(ctx, interaction, panel).await;
                }
                Err(err) => component_reply_panel(ctx, interaction, ui::warn("Wymiana").text(err).footer(), true).await,
            }
        })
    }
}

inventory::submit! {
    SelectRegistration { key: TRADE_PREFIX, create: || Box::new(TradeSelect) }
}

struct TradeButton;

impl ButtonHandler for TradeButton {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(rest) = id.strip_prefix(TRADE_PREFIX) else { return };
            let Some((action, trade_id)) = rest.split_once(':') else { return };
            let Some(trade) = collection::trade_get(trade_id) else {
                component_reply_panel(ctx, interaction, ui::warn("Nie znaleziono oferty").footer(), true).await;
                return;
            };
            let user_id = interaction.user.id.get();
            let now = collection::now_epoch();
            match action {
                "send" => match collection::trade_send(trade_id, &user_id.to_string(), now) {
                    Ok(updated) => {
                        component_defer(ctx, interaction).await;
                        let panel = trade_panel(&updated.guild_id, &updated, user_id);
                        component_update_panel(ctx, interaction, panel).await;
                    }
                    Err(err) => component_reply_panel(ctx, interaction, ui::warn("Nie wysłano oferty").text(err).footer(), true).await,
                },
                "accept" => match collection::trade_target_accept(trade_id, &user_id.to_string(), now) {
                    collection::TradeActionOutcome::Updated(updated, _) => {
                        component_defer(ctx, interaction).await;
                        let panel = trade_panel(&updated.guild_id, &updated, user_id);
                        component_update_panel(ctx, interaction, panel).await;
                    }
                    collection::TradeActionOutcome::Error(err) => component_reply_panel(ctx, interaction, ui::warn("Wymiana").text(err).footer(), true).await,
                },
                "decline" => {
                    if user_id.to_string() != trade.from_user_id && user_id.to_string() != trade.to_user_id {
                        component_reply_panel(ctx, interaction, ui::warn("Brak dostępu").footer(), true).await;
                        return;
                    }
                    let _ = collection::trade_set_status(trade_id, "declined");
                    component_defer(ctx, interaction).await;
                    let updated = collection::trade_get(trade_id).unwrap_or(trade);
                    let panel = trade_panel(&updated.guild_id, &updated, user_id);
                    component_update_panel(ctx, interaction, panel).await;
                }
                "confirm" => match collection::trade_finalize(trade_id, &user_id.to_string(), now) {
                    Ok(updated) => {
                        component_defer(ctx, interaction).await;
                        let panel = ui::success("Wymiana zakończona")
                            .text(format!("<@{}> i <@{}> wymienili się postaciami!", updated.from_user_id, updated.to_user_id))
                            .footer();
                        let _ = panel;
                        component_update_panel(ctx, interaction, trade_panel(&updated.guild_id, &updated, user_id)).await;
                    }
                    Err(err) => component_reply_panel(ctx, interaction, ui::warn("Nie sfinalizowano wymiany").text(err).footer(), true).await,
                },
                _ => {}
            }
        })
    }
}

inventory::submit! {
    ButtonRegistration { key: TRADE_PREFIX, create: || Box::new(TradeButton) }
}

// ------------------------------------------------------------------ admin panel

fn admin_modal(action: &str) -> CreateModal<'static> {
    let (title, fields): (&str, Vec<(&str, &str, &str)>) = match action {
        "grant_rolls" => ("Dodaj losowania", vec![("user_id", "ID użytkownika", "123456789012345678"), ("value", "Liczba losowań", "5"), ("reason", "Powód", "Nagroda")]),
        "change_owner" => ("Zmień właściciela", vec![("value", "ID postaci (AniList)", "127691"), ("user_id", "ID nowego właściciela", "123456789012345678"), ("reason", "Powód", "Transfer")]),
        "remove_ownership" => ("Usuń rekord posiadania", vec![("value", "ID postaci (AniList)", "127691"), ("reason", "Powód", "Korekta")]),
        "block_character" => ("Zablokuj postać", vec![("value", "ID postaci (AniList)", "127691"), ("reason", "Powód", "Treść nieodpowiednia")]),
        "block_user" => ("Zablokuj / odblokuj użytkownika", vec![("user_id", "ID użytkownika", "123456789012345678"), ("value", "1 = zablokuj, 0 = odblokuj", "1"), ("reason", "Powód", "Nadużycia")]),
        _ => ("Reset limitów", vec![("user_id", "ID użytkownika", "123456789012345678"), ("reason", "Powód", "Reset")]),
    };
    let mut components = Vec::new();
    for (key, label, placeholder) in fields {
        let input = CreateInputText::new(InputTextStyle::Short, key.to_string())
            .placeholder(placeholder)
            .required(true)
            .max_length(200);
        components.push(CreateModalComponent::Label(CreateLabel::input_text(
            label.to_string(),
            input,
        )));
    }
    CreateModal::new(format!("coladmin:modal:{action}"), title).components(components)
}

fn modal_value(interaction: &ModalInteraction, key: &str) -> String {
    for component in &interaction.data.components {
        if let ModalComponent::Label(label) = component
            && let LabelComponent::InputText(input) = &label.component
            && input.custom_id.as_str() == key
        {
            return input.value.trim().to_string();
        }
    }
    String::new()
}

struct CollectionAdminButton;

impl ButtonHandler for CollectionAdminButton {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(action) = id.strip_prefix(ADMIN_PREFIX) else { return };
            if !admin_component(interaction) {
                component_reply_panel(ctx, interaction, ui::no_permission_panel(Some("Administrator")), true).await;
                return;
            }
            let Some(guild_id) = interaction.guild_id else { return };
            let guild_key = guild_id.get().to_string();
            let _ = collection::migrate_guild(&guild_key);
            if let Some(modal_action) = action.strip_prefix("modal:") {
                let modal = admin_modal(modal_action);
                let _ = interaction
                    .create_response(&ctx.http, CreateInteractionResponse::Modal(modal))
                    .await;
                return;
            }
            component_defer(ctx, interaction).await;
            let actor = interaction.user.id.get().to_string();
            let panel = match action {
                "refresh" => {
                    let settings = collection::get_settings(&guild_key);
                    match refresh_pool_force(&settings).await {
                        Ok(count) => ui::success("Pula postaci odświeżona").text(format!("Zaktualizowano **{count}** postaci z AniList.")).footer(),
                        Err(err) => ui::error("Nie udało się odświeżyć puli").text(err).footer(),
                    }
                }
                "history" => {
                    let rows = collection::audit_list(&guild_key, 15);
                    let mut panel = ui::brand("Historia operacji kolekcjonera").text("Ostatnie operacje administracyjne:");
                    if rows.is_empty() {
                        panel = panel.text("Brak zapisów.");
                    }
                    for row in rows {
                        panel = panel.field(
                            format!("`#{}`〡{}", row.id, row.action),
                            format!("wykonawca: <@{}> • cel: `{}`\n-# <t:{}:F> • {}", row.actor_id, row.target, row.created_at, row.reason),
                        );
                    }
                    panel.footer()
                }
                "export" => match collection::export_json(&guild_key) {
                    Ok(path) => ui::success("Eksport zakończony").text(format!("Zapisano dane do `{path}`.")).footer(),
                    Err(err) => ui::error("Eksport nie powiódł się").text(err).footer(),
                },
                "cancel" => {
                    let cancelled = collection::cancel_all_trades(&guild_key);
                    collection::audit_record_db(&guild_key, &actor, "cancel_trades", "trades", "Anulowanie aktywnych wymian", &format!("count={cancelled}"), collection::now_epoch());
                    ui::success("Wymiany anulowane").text(format!("Anulowano **{cancelled}** aktywnych ofert.")).footer()
                }
                _ => admin_panel(&guild_key),
            };
            component_update_panel(ctx, interaction, panel).await;
        })
    }
}

inventory::submit! {
    ButtonRegistration { key: ADMIN_PREFIX, create: || Box::new(CollectionAdminButton) }
}

async fn refresh_pool_force(settings: &CollectionSettings) -> Result<usize, String> {
    while POOL_REFRESHING.load(Ordering::SeqCst) {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }
    POOL_REFRESHING.store(true, Ordering::SeqCst);
    let result = async {
        let pages = (1..=6).map(|page| {
            let settings = settings.clone();
            async move {
                if let Some(data) = anilist::query(CHARACTER_QUERY, json!({ "page": page, "perPage": 50 }), 60).await
                    && let Some(items) = data.get("Page").and_then(|p| p.get("characters")).and_then(Value::as_array)
                {
                    return items.iter().filter_map(|item| parse_anilist_character(item, &settings, collection::now_epoch())).collect::<Vec<_>>();
                }
                Vec::new()
            }
        });
        let chars: Vec<CharacterRow> = join_all(pages).await.into_iter().flatten().collect();
        if chars.is_empty() {
            return Err("AniList nie zwrócił postaci.".into());
        }
        collection::upsert_characters(&chars)
    }
    .await;
    POOL_REFRESHING.store(false, Ordering::SeqCst);
    result
}

struct CollectionAdminModal;

impl ModalHandler for CollectionAdminModal {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ModalInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(action) = id.strip_prefix("coladmin:modal:") else { return };
            if !modal_is_admin(interaction) {
                modal_reply_panel(ctx, interaction, ui::no_permission_panel(Some("Administrator")), true).await;
                return;
            }
            let Some(guild_id) = interaction.guild_id else { return };
            let guild_key = guild_id.get().to_string();
            let actor = interaction.user.id.get().to_string();
            let now = collection::now_epoch();
            let reason = modal_value(interaction, "reason");
            let user_id = modal_value(interaction, "user_id");
            let value = modal_value(interaction, "value");
            let result = match action {
                "reset_limits" => {
                    if user_id.is_empty() {
                        Err("Podaj ID użytkownika.".to_string())
                    } else {
                        collection::admin_reset_limits(&guild_key, &user_id, now);
                        collection::audit_record_db(&guild_key, &actor, "reset_limits", &user_id, &reason, "reset roll/claim limits", now);
                        Ok(format!("Zresetowano limity użytkownika <@{user_id}>."))
                    }
                }
                "grant_rolls" => match value.parse::<i64>() {
                    Ok(amount) if amount > 0 && amount <= 1000 && !user_id.is_empty() => {
                        collection::admin_grant_rolls(&guild_key, &user_id, amount);
                        collection::audit_record_db(&guild_key, &actor, "grant_rolls", &user_id, &reason, &format!("amount={amount}"), now);
                        Ok(format!("Dodano **{amount}** losowań użytkownikowi <@{user_id}>."))
                    }
                    _ => Err("Podaj poprawną liczbę losowań (1-1000) i ID użytkownika.".into()),
                },
                "change_owner" => match (value.parse::<i64>(), user_id.as_str()) {
                    (Ok(character_id), target) if !target.is_empty() => match collection::admin_change_owner(&guild_key, character_id, target, &actor, now) {
                        Ok(name) => {
                            collection::audit_record_db(&guild_key, &actor, "change_owner", target, &reason, &format!("character_id={character_id} name={name}"), now);
                            Ok(format!("Postać **{name}** została przypisana do <@{target}>."))
                        }
                        Err(err) => Err(err),
                    },
                    _ => Err("Podaj ID postaci i ID nowego właściciela.".into()),
                },
                "remove_ownership" => match value.parse::<i64>() {
                    Ok(character_id) => match collection::admin_remove_ownership(&guild_key, character_id, now) {
                        Ok(Some(owner)) => {
                            collection::audit_record_db(&guild_key, &actor, "remove_ownership", &character_id.to_string(), &reason, &format!("previous_owner={owner}"), now);
                            Ok(format!("Usunięto posiadanie postaci `{character_id}` (poprzedni właściciel <@{owner}>)."))
                        }
                        Ok(None) => Err("Ta postać nie ma właściciela.".into()),
                        Err(err) => Err(err),
                    },
                    Err(_) => Err("Podaj poprawne ID postaci.".into()),
                },
                "block_character" => match value.parse::<i64>() {
                    Ok(character_id) => match collection::admin_block_character(character_id, true) {
                        Ok(name) => {
                            collection::audit_record_db(&guild_key, &actor, "block_character", &character_id.to_string(), &reason, &format!("name={name}"), now);
                            Ok(format!("Zablokowano postać **{name}** w losowaniach."))
                        }
                        Err(err) => Err(err),
                    },
                    Err(_) => Err("Podaj poprawne ID postaci.".into()),
                },
                "block_user" => {
                    let blocked = value.trim() != "0";
                    if user_id.is_empty() {
                        Err("Podaj ID użytkownika.".into())
                    } else {
                        let _ = collection::admin_block_user(&guild_key, &user_id, blocked, &reason, now);
                        collection::audit_record_db(&guild_key, &actor, if blocked { "block_user" } else { "unblock_user" }, &user_id, &reason, "", now);
                        Ok(format!("{} użytkownika <@{user_id}> w systemie kolekcjonera.", if blocked { "Zablokowano" } else { "Odblokowano" }))
                    }
                }
                _ => Err("Nieznana operacja administracyjna.".into()),
            };
            let panel = match result {
                Ok(text) => ui::success("Operacja administracyjna zakończona").text(text).footer(),
                Err(err) => ui::error("Operacja nie powiodła się").text(err).footer(),
            };
            modal_reply_panel(ctx, interaction, panel, true).await;
        })
    }
}

inventory::submit! {
    ModalRegistration { key: ADMIN_PREFIX, create: || Box::new(CollectionAdminModal) }
}

// ------------------------------------------------------------------ autocomplete

struct CollectionAutocomplete;

impl AutocompleteHandler for CollectionAutocomplete {
    fn handle<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(focused) = command.data.autocomplete() else { return };
            if !matches!(focused.name, "nazwa" | "postac") {
                respond_autocomplete(ctx, command, Vec::new()).await;
                return;
            }
            let term = autocomplete_query(command);
            let choices = collection::character_name_list(&term, 25)
                .into_iter()
                .map(|(name, id)| (format!("{name} (#{id})"), name))
                .collect();
            respond_autocomplete(ctx, command, choices).await;
        })
    }
}

inventory::submit! {
    AutocompleteRegistration { name: "postac", create: || Box::new(CollectionAutocomplete) as Box<dyn AutocompleteHandler> }
}
inventory::submit! {
    AutocompleteRegistration { name: "wishlist", create: || Box::new(CollectionAutocomplete) as Box<dyn AutocompleteHandler> }
}

#[allow(dead_code)]
fn _unused(_: HashMap<String, String>, _: GenericChannelId, _: Option<LeaderboardRow>) {}
