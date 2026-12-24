use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use serenity::all::{
    ButtonStyle, CommandInteraction, CommandOptionType, ComponentInteraction, Context,
    CreateCommand, CreateCommandOption,
};

use crate::core::{
    BoxFuture, ButtonHandler, ButtonRegistration, CommandRegistration, SlashCommand,
};
use crate::models::PostacClaim;
use crate::state::state;
use crate::ui::{self, card};
use crate::utils::anilist;
use crate::utils::interaction::{
    actor_id, component_defer, component_reply_panel, component_update_panel, defer, edit_panel,
    reply_panel, user_option,
};

const CHARACTER_QUERY: &str = r#"
query ($page: Int) {
  Page(page: $page, perPage: 25) {
    pageInfo { lastPage }
    characters(sort: FAVOURITES_DESC) {
      id
      name { full native }
      image { large }
      favourites
      siteUrl
      media(perPage: 3, sort: POPULARITY_DESC) {
        nodes { type isAdult title { romaji english native } }
      }
    }
  }
}
"#;

const PENDING_TTL: Duration = Duration::from_secs(30 * 60);
const TRADE_TTL: Duration = Duration::from_secs(5 * 60);
const ROLL_COOLDOWN: Duration = Duration::from_secs(10);
const MAX_PENDING: usize = 2048;
const MAX_TRADES: usize = 1024;

#[derive(Clone, Debug)]
struct Character {
    id: u64,
    name: String,
    native_name: String,
    anime: String,
    image: String,
    site_url: String,
    favourites: u64,
}

#[derive(Clone)]
struct PendingRoll {
    owner_id: u64,
    character: Character,
    created_at: Instant,
}

fn pending_rolls() -> &'static Mutex<HashMap<String, PendingRoll>> {
    static PENDING: OnceLock<Mutex<HashMap<String, PendingRoll>>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(HashMap::new()))
}

fn pending_insert(roll_id: String, roll: PendingRoll) {
    let mut guard = pending_rolls()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    guard.retain(|_, item| now.duration_since(item.created_at) < PENDING_TTL);
    if guard.len() >= MAX_PENDING
        && let Some(oldest) = guard
            .iter()
            .min_by_key(|(_, item)| item.created_at)
            .map(|(key, _)| key.clone())
    {
        guard.remove(&oldest);
    }
    guard.insert(roll_id, roll);
}

fn pending_get(roll_id: &str) -> Option<PendingRoll> {
    let mut guard = pending_rolls()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    guard.retain(|_, item| now.duration_since(item.created_at) < PENDING_TTL);
    guard.get(roll_id).cloned()
}

fn pending_remove(roll_id: &str) {
    if let Ok(mut guard) = pending_rolls().lock() {
        guard.remove(roll_id);
    }
}

#[derive(Clone)]
struct PendingTrade {
    from_id: u64,
    to_id: u64,
    from_claim: PostacClaim,
    to_claim: PostacClaim,
    created_at: Instant,
}

fn pending_trades() -> &'static Mutex<HashMap<String, PendingTrade>> {
    static TRADES: OnceLock<Mutex<HashMap<String, PendingTrade>>> = OnceLock::new();
    TRADES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn trade_insert(trade_id: String, trade: PendingTrade) {
    let mut guard = pending_trades().lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    guard.retain(|_, item| now.duration_since(item.created_at) < TRADE_TTL);
    if guard.len() >= MAX_TRADES
        && let Some(oldest) = guard
            .iter()
            .min_by_key(|(_, item)| item.created_at)
            .map(|(key, _)| key.clone())
    {
        guard.remove(&oldest);
    }
    guard.insert(trade_id, trade);
}

fn trade_get(trade_id: &str) -> Option<PendingTrade> {
    let mut guard = pending_trades().lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    guard.retain(|_, item| now.duration_since(item.created_at) < TRADE_TTL);
    guard.get(trade_id).cloned()
}

fn trade_remove(trade_id: &str) {
    if let Ok(mut guard) = pending_trades().lock() {
        guard.remove(trade_id);
    }
}

fn cooldowns() -> &'static Mutex<HashMap<u64, Instant>> {
    static COOLDOWNS: OnceLock<Mutex<HashMap<u64, Instant>>> = OnceLock::new();
    COOLDOWNS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cooldown_remaining(user_id: u64) -> Option<u64> {
    let mut guard = cooldowns().lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    if guard.len() > 4096 {
        guard.retain(|_, last| now.duration_since(*last) < Duration::from_secs(300));
    }
    if let Some(last) = guard.get(&user_id) {
        let elapsed = now.duration_since(*last);
        if elapsed < ROLL_COOLDOWN {
            return Some((ROLL_COOLDOWN - elapsed).as_secs().max(1));
        }
    }
    guard.insert(user_id, now);
    None
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn text_field(value: &Value, key: &str) -> Option<String> {
    let text = value.get(key)?.as_str()?.trim();
    if text.is_empty() {
        None
    } else {
        Some(text.replace(['\r', '\n'], " "))
    }
}

fn clean_display(value: &str) -> String {
    value
        .replace(['\r', '\n'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_character(item: &Value) -> Option<Character> {
    let id = item.get("id")?.as_u64()?;
    let names = item.get("name")?;
    let name = text_field(names, "full").or_else(|| text_field(names, "native"))?;
    let native_name = text_field(names, "native").unwrap_or_default();
    let image = text_field(item.get("image")?, "large")?;
    let nodes = item.get("media")?.get("nodes")?.as_array()?;
    let mut anime = String::new();
    for node in nodes {
        if node.get("type").and_then(Value::as_str) != Some("ANIME") {
            continue;
        }
        if node
            .get("isAdult")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        if let Some(title) = node.get("title")
            && let Some(value) = text_field(title, "english")
                .or_else(|| text_field(title, "romaji"))
                .or_else(|| text_field(title, "native"))
        {
            anime = clean_display(&value);
            break;
        }
    }
    if anime.is_empty() {
        return None;
    }
    let site_url = text_field(item, "siteUrl")
        .unwrap_or_else(|| format!("https://anilist.co/character/{id}"));
    let favourites = item.get("favourites").and_then(Value::as_u64).unwrap_or(0);
    Some(Character {
        id,
        name: clean_display(&name),
        native_name: clean_display(&native_name),
        anime,
        image,
        site_url,
        favourites,
    })
}

async fn random_character() -> Option<Character> {
    let mut max_page = 100i32;
    for _ in 0..3 {
        let page = rand::random_range(1..=max_page.clamp(1, 1000));
        let data = anilist::query(CHARACTER_QUERY, json!({ "page": page }), 1800).await?;
        let page_value = data.get("Page")?;
        let last_page = page_value
            .get("pageInfo")
            .and_then(|value| value.get("lastPage"))
            .and_then(Value::as_u64)
            .unwrap_or(100) as i32;
        max_page = last_page.clamp(1, 100);
        let mut candidates = Vec::new();
        if let Some(items) = page_value.get("characters").and_then(Value::as_array) {
            for item in items {
                if let Some(character) = parse_character(item) {
                    candidates.push(character);
                }
            }
        }
        if !candidates.is_empty() {
            let index = rand::random_range(0..candidates.len());
            return candidates.into_iter().nth(index);
        }
    }
    None
}

async fn render_character_image(character: &Character) -> Option<Vec<u8>> {
    let image = crate::utils::images::load(&character.image).await;
    let name = character.name.clone();
    let native_name = character.native_name.clone();
    let anime = character.anime.clone();
    let favourites = character.favourites;
    let character_id = character.id;
    crate::utils::runtime::render(move || {
        card::render_postac_card(
            &name,
            &native_name,
            &anime,
            favourites,
            character_id,
            image.as_ref(),
        )
    })
    .await
}

fn role_label(role: &str) -> &'static str {
    match role {
        "waifu" => "Waifu ❤️",
        "husbando" => "Mąż 💙",
        _ => "Postać 💫",
    }
}

#[derive(Clone)]
enum RollStatus {
    Free,
    Mine(String),
    Taken { owner_id: String, role: String },
}

fn roll_status(character_id: u64, user_id: u64) -> RollStatus {
    let user_key = user_id.to_string();
    state().postacie.read(|map| {
        for (owner_id, claim) in map {
            if claim.character_id != character_id {
                continue;
            }
            if owner_id == &user_key {
                return RollStatus::Mine(claim.role.clone());
            }
            return RollStatus::Taken {
                owner_id: owner_id.clone(),
                role: claim.role.clone(),
            };
        }
        RollStatus::Free
    })
}

fn build_roll_panel(
    character: &Character,
    roll_id: &str,
    png: Option<Vec<u8>>,
    status: &RollStatus,
) -> ui::Panel {
    let mut panel = ui::brand("Losowa postać")
        .text("`🎲`〡Wylosowano postać anime! Możesz wziąć ją jako **waifu** albo **męża**.");
    panel = match status {
        RollStatus::Free => panel,
        RollStatus::Mine(role) => panel.field(
            "`💞`〡Status",
            format!("To już Twoja postać jako **{}**!", role_label(role)),
        ),
        RollStatus::Taken { owner_id, role } => panel.field(
            "`💔`〡Status",
            format!(
                "Zajęta przez <@{owner_id}> jako **{}**!",
                role_label(role)
            ),
        ),
    };
    if let Some(png) = png {
        panel = panel.gallery_bytes("postac.png", png);
    } else if !character.image.is_empty() {
        panel = panel.image(character.image.clone());
    }
    let can_take = matches!(status, RollStatus::Free);
    let take_hint = if can_take {
        "Kliknij przycisk poniżej, aby wybrać rolę. Losowanie wygasa po 30 minutach."
    } else {
        "Ta postać jest już zajęta — użyj przycisku „Losuj ponownie”, aby wylosować inną."
    };
    panel
        .field("`📺`〡Anime", &character.anime)
        .field("`❤️`〡Ulubione", character.favourites.to_string())
        .small(take_hint)
        .buttons(vec![
            ui::button(
                format!("postac:take:waifu:{roll_id}"),
                "❤️ Weź jako waifu",
                ButtonStyle::Primary,
            )
            .disabled(!can_take),
            ui::button(
                format!("postac:take:husbando:{roll_id}"),
                "💙 Weź jako męża",
                ButtonStyle::Secondary,
            )
            .disabled(!can_take),
            ui::button(
                format!("postac:reroll:{roll_id}"),
                "🔄 Losuj ponownie",
                ButtonStyle::Secondary,
            ),
            ui::link_button(character.site_url.clone(), "🔗 AniList"),
        ])
        .footer()
}

async fn handle_postac(ctx: &Context, command: &CommandInteraction) {
    let user_id = actor_id(command).get();
    if let Some(remaining) = cooldown_remaining(user_id) {
        let panel = ui::warn("Chwilkę!")
            .text(format!(
                "Kolejną postać możesz wylosować za **{remaining} s**."
            ))
            .footer();
        reply_panel(ctx, command, panel, true).await;
        return;
    }
    defer(ctx, command, false).await;
    let Some(character) = random_character().await else {
        let panel = ui::error("Nie udało się wylosować postaci")
            .text("AniList nie odpowiedział poprawnie. Spróbuj ponownie za chwilę.")
            .footer();
        edit_panel(ctx, command, panel).await;
        return;
    };
    let png = render_character_image(&character).await;
    let roll_id = uuid::Uuid::new_v4().simple().to_string();
    pending_insert(
        roll_id.clone(),
        PendingRoll {
            owner_id: user_id,
            character: character.clone(),
            created_at: Instant::now(),
        },
    );
    let status = roll_status(character.id, user_id);
    let panel = build_roll_panel(&character, &roll_id, png, &status);
    edit_panel(ctx, command, panel).await;
}

fn build_claim_panel(claim: &PostacClaim, mention: Option<&str>, previous: Option<&PostacClaim>) -> ui::Panel {
    let mut panel = if mention.is_some() {
        ui::success("Postać przypisana!").text(format!(
            "{} wziął/wzięła **{}** jako **{}**!",
            mention.unwrap_or_default(),
            claim.name,
            role_label(&claim.role)
        ))
    } else {
        ui::brand("Moja postać")
            .text(format!("`💞`〡Twoja przypisana postać to **{}**.", claim.name))
    };
    let subtitle = if claim.native_name.trim().is_empty() {
        format!("## {}\n{}", claim.name, role_label(&claim.role))
    } else {
        format!(
            "## {}\n-# {} • {}",
            claim.name,
            claim.native_name,
            role_label(&claim.role)
        )
    };
    if !claim.image.is_empty() {
        panel = panel.section(&claim.image, subtitle);
    }
    panel = panel
        .field("`📺`〡Anime", &claim.anime)
        .field("`💞`〡Rola", role_label(&claim.role))
        .field("`📅`〡Przypisano", format!("<t:{}:R>", claim.claimed_at));
    if let Some(previous) = previous
        && previous.character_id != claim.character_id
    {
        panel = panel.field("`🔁`〡Poprzednio", &previous.name);
    }
    if mention.is_some() {
        panel = panel.small(
            "Możesz wylosować kolejną postać komendą `/postac` lub usunąć wybór komendą `/rozwod`.",
        );
    }
    if !claim.site_url.is_empty() {
        panel = panel.buttons(vec![ui::link_button(claim.site_url.clone(), "🔗 AniList")]);
    }
    panel.footer()
}

async fn handle_moja_postac(ctx: &Context, command: &CommandInteraction) {
    let user_id = actor_id(command).get().to_string();
    let claim = state().postacie.read(|map| map.get(&user_id).cloned());
    let panel = match claim {
        Some(claim) => build_claim_panel(&claim, None, None),
        None => ui::warn("Brak przypisanej postaci")
            .text("Użyj komendy `/postac`, aby wylosować swoją postać anime.")
            .footer(),
    };
    reply_panel(ctx, command, panel, false).await;
}

async fn handle_rozwod(ctx: &Context, command: &CommandInteraction) {
    let user_id = actor_id(command).get().to_string();
    let removed = state().postacie.write(|map| map.remove(&user_id));
    if let Some(claim) = removed {
        state().postacie.save();
        let panel = ui::success("Rozwód zakończony")
            .text(format!(
                "`💔`〡<@{}> rozstał(a) się z **{}** ({}).",
                user_id,
                claim.name,
                role_label(&claim.role)
            ))
            .small("Możesz wylosować nową postać komendą `/postac`.")
            .footer();
        reply_panel(ctx, command, panel, false).await;
    } else {
        let panel = ui::warn("Nie masz przypisanej postaci")
            .text("Najpierw wylosuj kogoś komendą `/postac`.")
            .footer();
        reply_panel(ctx, command, panel, true).await;
    }
}

fn build_trade_offer_panel(
    from_id: u64,
    to_id: u64,
    from_claim: &PostacClaim,
    to_claim: &PostacClaim,
    trade_id: &str,
) -> ui::Panel {
    ui::brand("Wymiana postaci")
        .text(format!(
            "<@{from_id}> proponuje <@{to_id}> wymianę postaci anime!"
        ))
        .field(
            format!("`🎁`〡<@{from_id}> oddaje"),
            format!("**{}**\n{}", from_claim.name, role_label(&from_claim.role)),
        )
        .field(
            format!("`🎁`〡<@{to_id}> oddaje"),
            format!("**{}**\n{}", to_claim.name, role_label(&to_claim.role)),
        )
        .small(format!(
            "Oferta wygasa po 5 minutach. <@{to_id}>, zaakceptuj lub odrzuć wymianę."
        ))
        .buttons(vec![
            ui::button(
                format!("wymiana:accept:{trade_id}"),
                "✅ Akceptuj",
                ButtonStyle::Primary,
            ),
            ui::button(
                format!("wymiana:decline:{trade_id}"),
                "❌ Odrzuć",
                ButtonStyle::Secondary,
            ),
        ])
        .footer()
}

fn build_trade_done_panel(trade: &PendingTrade, accepted: bool) -> ui::Panel {
    if !accepted {
        return ui::warn("Wymiana odrzucona")
            .text(format!(
                "Wymiana między <@{}> i <@{}> została odrzucona lub anulowana.",
                trade.from_id, trade.to_id
            ))
            .footer();
    }
    ui::success("Wymiana zakończona!")
        .text(format!(
            "<@{0}> i <@{1}> wymienili się postaciami!",
            trade.from_id, trade.to_id
        ))
        .field(
            format!("`💞`〡<@{}> otrzymuje", trade.from_id),
            format!("**{}**\n{}", trade.to_claim.name, role_label(&trade.to_claim.role)),
        )
        .field(
            format!("`💞`〡<@{}> otrzymuje", trade.to_id),
            format!("**{}**\n{}", trade.from_claim.name, role_label(&trade.from_claim.role)),
        )
        .small("Możesz sprawdzić swoją postać komendą `/moja-postac`.")
        .footer()
}

async fn handle_wymiana(ctx: &Context, command: &CommandInteraction) {
    let from_id = actor_id(command).get();
    let Some(target) = user_option(command, "osoba") else {
        let panel = ui::error("Nie znaleziono użytkownika")
            .text("Wskaż osobę, z którą chcesz się wymienić.")
            .footer();
        reply_panel(ctx, command, panel, true).await;
        return;
    };
    let to_id = target.id.get();
    if to_id == from_id {
        let panel = ui::warn("Nie możesz wymienić się z samym sobą")
            .text("Wskaż innego użytkownika.")
            .footer();
        reply_panel(ctx, command, panel, true).await;
        return;
    }
    if target.bot() {
        let panel = ui::warn("Boty nie mają postaci")
            .text("Wskaż człowieka, z którym chcesz się wymienić.")
            .footer();
        reply_panel(ctx, command, panel, true).await;
        return;
    }
    let from_key = from_id.to_string();
    let to_key = to_id.to_string();
    let (from_claim, to_claim) = state().postacie.read(|map| {
        (
            map.get(&from_key).cloned(),
            map.get(&to_key).cloned(),
        )
    });
    let Some(from_claim) = from_claim else {
        let panel = ui::warn("Nie masz przypisanej postaci")
            .text("Najpierw wylosuj kogoś komendą `/postac`.")
            .footer();
        reply_panel(ctx, command, panel, true).await;
        return;
    };
    let Some(to_claim) = to_claim else {
        let panel = ui::warn(format!("<@{to_id}> nie ma przypisanej postaci"))
            .text("Wymiana jest możliwa tylko wtedy, gdy obie osoby mają swoją postać.")
            .footer();
        reply_panel(ctx, command, panel, true).await;
        return;
    };
    let trade_id = uuid::Uuid::new_v4().simple().to_string();
    trade_insert(
        trade_id.clone(),
        PendingTrade {
            from_id,
            to_id,
            from_claim: from_claim.clone(),
            to_claim: to_claim.clone(),
            created_at: Instant::now(),
        },
    );
    let panel = build_trade_offer_panel(from_id, to_id, &from_claim, &to_claim, &trade_id);
    reply_panel(ctx, command, panel, false).await;
}

struct PostacCommand;
struct MojaPostacCommand;
struct RozwodCommand;
struct WymianaCommand;

impl SlashCommand for PostacCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("postac")
            .description("Wylosuj postać anime i weź ją jako waifu lub męża")
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            handle_postac(ctx, command).await;
        })
    }
}

impl SlashCommand for MojaPostacCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("moja-postac").description("Pokaż swoją przypisaną postać anime")
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            handle_moja_postac(ctx, command).await;
        })
    }
}

impl SlashCommand for RozwodCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("rozwod").description("Usuń swoją przypisaną postać anime")
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            handle_rozwod(ctx, command).await;
        })
    }
}

impl SlashCommand for WymianaCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("wymiana")
            .description("Zaproponuj wymianę postaci anime z innym użytkownikiem")
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::User,
                    "osoba",
                    "Z kim chcesz się wymienić?",
                )
                .required(true),
            )
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            handle_wymiana(ctx, command).await;
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(PostacCommand) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(MojaPostacCommand) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(RozwodCommand) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(WymianaCommand) }
}

struct PostacButton;

impl ButtonHandler for PostacButton {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(rest) = id.strip_prefix("postac:") else {
                return;
            };
            let (action, role, roll_id) = if let Some(rest) = rest.strip_prefix("take:") {
                let Some((role, roll_id)) = rest.split_once(':') else {
                    return;
                };
                ("take", Some(role), roll_id)
            } else if let Some(roll_id) = rest.strip_prefix("reroll:") {
                ("reroll", None, roll_id)
            } else {
                return;
            };
            let Some(pending) = pending_get(roll_id) else {
                let panel = ui::error("Losowanie wygasło")
                    .text("Użyj komendy `/postac`, aby wylosować nową postać.")
                    .footer();
                component_reply_panel(ctx, interaction, panel, true).await;
                return;
            };
            if pending.owner_id != interaction.user.id.get() {
                let panel = ui::warn("To nie Twoje losowanie")
                    .text("Użyj własnej komendy `/postac`, aby wylosować postać.")
                    .footer();
                component_reply_panel(ctx, interaction, panel, true).await;
                return;
            }
            if action == "take" {
                let Some(role) = role.filter(|role| matches!(*role, "waifu" | "husbando"))
                else {
                    return;
                };
                match roll_status(pending.character.id, interaction.user.id.get()) {
                    RollStatus::Free => {}
                    RollStatus::Mine(existing) => {
                        let panel = ui::warn("Masz już tę postać")
                            .text(format!(
                                "**{}** jest już Twoja jako **{}**.",
                                pending.character.name,
                                role_label(&existing)
                            ))
                            .footer();
                        component_reply_panel(ctx, interaction, panel, true).await;
                        return;
                    }
                    RollStatus::Taken { owner_id, role } => {
                        let panel = ui::warn("Postać jest już zajęta")
                            .text(format!(
                                "**{}** należy już do <@{}> jako **{}**. Użyj „Losuj ponownie”.",
                                pending.character.name,
                                owner_id,
                                role_label(&role)
                            ))
                            .footer();
                        component_reply_panel(ctx, interaction, panel, true).await;
                        return;
                    }
                }
                component_defer(ctx, interaction).await;
                let user_id = interaction.user.id.get().to_string();
                let claim = PostacClaim {
                    character_id: pending.character.id,
                    name: pending.character.name.clone(),
                    native_name: pending.character.native_name.clone(),
                    anime: pending.character.anime.clone(),
                    image: pending.character.image.clone(),
                    site_url: pending.character.site_url.clone(),
                    role: role.to_string(),
                    claimed_at: unix_now(),
                };
                let previous = state().postacie.write(|map| map.insert(user_id, claim.clone()));
                state().postacie.save();
                pending_remove(roll_id);
                let mention = format!("<@{}>", interaction.user.id);
                let panel = build_claim_panel(&claim, Some(&mention), previous.as_ref());
                component_update_panel(ctx, interaction, panel).await;
                return;
            }
            component_defer(ctx, interaction).await;
            let Some(character) = random_character().await else {
                let panel = ui::error("Nie udało się wylosować postaci")
                    .text("AniList nie odpowiedział poprawnie. Spróbuj ponownie za chwilę.")
                    .footer();
                component_update_panel(ctx, interaction, panel).await;
                return;
            };
            let png = render_character_image(&character).await;
            pending_insert(
                roll_id.to_string(),
                PendingRoll {
                    owner_id: pending.owner_id,
                    character: character.clone(),
                    created_at: Instant::now(),
                },
            );
            let status = roll_status(character.id, pending.owner_id);
            let panel = build_roll_panel(&character, roll_id, png, &status);
            component_update_panel(ctx, interaction, panel).await;
        })
    }
}

inventory::submit! {
    ButtonRegistration { key: "postac:", create: || Box::new(PostacButton) }
}

struct WymianaButton;

impl ButtonHandler for WymianaButton {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(rest) = id.strip_prefix("wymiana:") else {
                return;
            };
            let Some((action, trade_id)) = rest.split_once(':') else {
                return;
            };
            let Some(trade) = trade_get(trade_id) else {
                let panel = ui::error("Oferta wymiany wygasła")
                    .text("Użyj komendy `/wymiana`, aby zaproponować nową wymianę.")
                    .footer();
                component_reply_panel(ctx, interaction, panel, true).await;
                return;
            };
            let actor = interaction.user.id.get();
            if action == "accept" {
                if actor != trade.to_id {
                    let panel = ui::warn("To nie Twoja oferta")
                        .text(format!(
                            "Ta propozycja wymiany jest skierowana do <@{}>.",
                            trade.to_id
                        ))
                        .footer();
                    component_reply_panel(ctx, interaction, panel, true).await;
                    return;
                }
                component_defer(ctx, interaction).await;
                let from_key = trade.from_id.to_string();
                let to_key = trade.to_id.to_string();
                let (current_from, current_to) = state().postacie.read(|map| {
                    (
                        map.get(&from_key).cloned(),
                        map.get(&to_key).cloned(),
                    )
                });
                let valid = current_from.as_ref().is_some_and(|claim| {
                    claim.character_id == trade.from_claim.character_id
                }) && current_to
                    .as_ref()
                    .is_some_and(|claim| claim.character_id == trade.to_claim.character_id);
                if !valid {
                    trade_remove(trade_id);
                    let panel = ui::error("Wymiana nieaktualna")
                        .text("Jedna z osób zmieniła postać przed akceptacją. Zaproponuj wymianę ponownie.")
                        .footer();
                    component_update_panel(ctx, interaction, panel).await;
                    return;
                }
                state().postacie.write(|map| {
                    map.insert(from_key, trade.to_claim.clone());
                    map.insert(to_key, trade.from_claim.clone());
                });
                state().postacie.save();
                trade_remove(trade_id);
                let panel = build_trade_done_panel(&trade, true);
                component_update_panel(ctx, interaction, panel).await;
                return;
            }
            if action == "decline" {
                if actor != trade.to_id && actor != trade.from_id {
                    let panel = ui::warn("Brak dostępu")
                        .text("Tylko osoby biorące udział w wymianie mogą ją anulować.")
                        .footer();
                    component_reply_panel(ctx, interaction, panel, true).await;
                    return;
                }
                component_defer(ctx, interaction).await;
                trade_remove(trade_id);
                let panel = build_trade_done_panel(&trade, false);
                component_update_panel(ctx, interaction, panel).await;
            }
        })
    }
}

inventory::submit! {
    ButtonRegistration { key: "wymiana:", create: || Box::new(WymianaButton) }
}
