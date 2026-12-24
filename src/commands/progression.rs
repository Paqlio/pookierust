#![allow(clippy::too_many_arguments, clippy::unnecessary_sort_by, clippy::collapsible_if, clippy::if_same_then_else, clippy::drain_collect)]
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serenity::all::{
    ButtonStyle, CommandInteraction, CommandOptionType, ComponentInteraction,
    ComponentInteractionDataKind, Context, CreateActionRow, CreateCommand, CreateCommandOption,
    CreateInputText, CreateInteractionResponse, CreateLabel, CreateModal, CreateModalComponent,
    CreateSelectMenu, CreateSelectMenuKind, CreateSelectMenuOption, InputTextStyle, LabelComponent,
    ModalComponent, ModalInteraction, Permissions,
};

use crate::core::{
    BoxFuture, ButtonHandler, ButtonRegistration, CommandRegistration, ModalHandler,
    ModalRegistration, SelectHandler, SelectRegistration, SlashCommand,
};
use crate::storage::economy as eco;
use crate::storage::progression as prog;
use crate::ui;
use crate::utils::interaction::{
    actor_id, component_defer, component_reply_panel, component_update_panel, is_admin,
    modal_reply_panel, reply_panel, string_option,
};

const PREFIX: &str = "prog:";

#[derive(Clone)]
struct PendingAuction {
    guild: String,
    user: String,
    source_type: String,
    source_id: String,
    quantity: i64,
    start: i64,
    reserve: i64,
    buy_now: i64,
    duration_minutes: i64,
    created_at: i64,
}

fn pending() -> &'static Mutex<HashMap<String, PendingAuction>> {
    static P: OnceLock<Mutex<HashMap<String, PendingAuction>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(HashMap::new()))
}

fn short_token() -> String {
    uuid::Uuid::new_v4().simple().to_string().chars().take(12).collect()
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


fn parse_i64(value: &str, fallback: i64) -> i64 {
    value.trim().replace([' ', '\u{00a0}'], "").parse::<i64>().unwrap_or(fallback)
}

fn effect_label(effect_type: &str) -> &'static str {
    match effect_type {
        "GRANT_XP_BOOST" => "Bonus XP",
        "GRANT_MONEY_BOOST" => "Bonus monet",
        "GRANT_EXTRA_ROLLS" => "Dodatkowe losowania",
        "GRANT_QUEST_REROLL" => "Wymiana zadania",
        "GRANT_AUCTION_SLOT" => "Dodatkowy slot aukcji",
        "EQUIP_PROFILE_FRAME" => "Ramka profilu",
        "EQUIP_PROFILE_BACKGROUND" => "Tło profilu",
        "GRANT_CURRENCY" => "Monety",
        "GRANT_XP" => "XP",
        "GRANT_ITEM" => "Przedmiot",
        "AUCTION_SLOT" => "Slot aukcji",
        "PROFILE_FRAME" => "Ramka profilu",
        "PROFILE_BACKGROUND" => "Tło profilu",
        "TITLE" => "Tytuł",
        "BADGE" => "Odznaka",
        _ => "Inny efekt",
    }
}

fn effect_bonus_label(effect_type: &str, value: f64) -> String {
    match effect_type {
        "GRANT_XP_BOOST" | "GRANT_MONEY_BOOST" => format!("+{}% ", (value * 100.0).round() as i64),
        "GRANT_EXTRA_ROLLS" => format!("+{} losowań", value as i64),
        "GRANT_QUEST_REROLL" => format!("+{} wymian", value as i64),
        "GRANT_AUCTION_SLOT" | "AUCTION_SLOT" => format!("+{} slot", value as i64),
        "GRANT_CURRENCY" => format!("+{} monet", value as i64),
        "GRANT_XP" => format!("+{} XP", value as i64),
        _ => String::new(),
    }
}

fn effects_text(effects: &serde_json::Value) -> String {
    let mut parts = Vec::new();
    if let Some(list) = effects.as_array() {
        for e in list {
            let kind = e.get("type").and_then(serde_json::Value::as_str).unwrap_or("");
            let value = e.get("value").and_then(serde_json::Value::as_f64).unwrap_or(0.0);
            let bonus = effect_bonus_label(kind, value);
            let duration = e.get("duration").and_then(serde_json::Value::as_i64).unwrap_or(0);
            parts.push(format!("`{kind}` {} — {}{}{}", effect_label(kind), bonus, if duration > 0 { format!("na {} min", duration / 60) } else { String::new() }, if kind == "GRANT_ITEM" { format!(" • {}", e.get("item").and_then(serde_json::Value::as_str).unwrap_or("")) } else { String::new() }));
        }
    }
    if parts.is_empty() { "Brak efektów.".to_string() } else { parts.join("\n") }
}

fn summarize_rewards(rewards: &serde_json::Value) -> String {
    let mut parts = Vec::new();
    if let Some(list) = rewards.as_array() {
        for r in list {
            let kind = r.get("type").and_then(serde_json::Value::as_str).unwrap_or("");
            let amount = r.get("amount").and_then(serde_json::Value::as_i64).unwrap_or(0);
            let qty = r.get("quantity").and_then(serde_json::Value::as_i64).unwrap_or(1);
            let item = r.get("item").or_else(|| r.get("definitionId")).and_then(serde_json::Value::as_str).unwrap_or("");
            let label = match kind {
                "coins" | "currency" | "money" => format!("{amount} monet"),
                "xp" => format!("{amount} XP"),
                "rolls" => format!("{amount} losowań"),
                "item" | "booster" | "cosmetic" => format!("{item} x{qty}"),
                "title" | "badge" => r.get("name").and_then(serde_json::Value::as_str).unwrap_or(if kind == "title" { "tytuł" } else { "odznaka" }).to_string(),
                other => format!("{other} {amount}"),
            };
            parts.push(label);
        }
    }
    if parts.is_empty() { "brak".into() } else { parts.join(", ") }
}

fn difficulty_label(d: &str) -> &'static str {
    match d {
        "easy" => "🟢 Łatwe",
        "medium" => "🟡 Średnie",
        "hard" => "🔴 Trudne",
        "optional" => "⚪ Opcjonalne",
        _ => "⚪ Inne",
    }
}

fn inventory_categories() -> [(&'static str, &'static str); 6] {
    [("all", "Wszystkie"), ("booster", "Boostery"), ("ticket", "Bilety"), ("cosmetic", "Kosmetyki"), ("material", "Materiały"), ("other", "Inne")]
}

fn category_matches(item_type: &str, category: &str) -> bool {
    match category {
        "all" | "" => true,
        "booster" => item_type == "booster",
        "ticket" => item_type == "ticket",
        "cosmetic" => item_type == "cosmetic",
        "material" => item_type == "material",
        "other" => !matches!(item_type, "booster" | "ticket" | "cosmetic" | "material"),
        other => item_type == other,
    }
}

fn inventory_panel(guild: &str, user: &str, detail: Option<&str>, category: &str, search: &str, sort: &str, page: usize, notice: Option<&str>) -> ui::Panel {
    let all = prog::inventory(guild, user);
    let mut items: Vec<_> = all.iter().filter(|i| category_matches(&i.item_type, category) && (search.trim().is_empty() || i.name.to_lowercase().contains(&search.to_lowercase()) || i.id.to_lowercase().contains(&search.to_lowercase()))).cloned().collect();
    match sort {
        "name" => items.sort_by(|a, b| a.name.cmp(&b.name)),
        "qty" => items.sort_by(|a, b| b.quantity.cmp(&a.quantity)),
        "type" => items.sort_by(|a, b| a.item_type.cmp(&b.item_type).then(a.name.cmp(&b.name))),
        _ => {}
    }
    let page_size = 6usize;
    let pages = items.len().div_ceil(page_size).max(1);
    let current_page = page.min(pages.saturating_sub(1));
    let effects = prog::active_effects(guild, user);
    let mut panel = ui::brand("Ekwipunek")
        .text(format!("## `🎒`〡Ekwipunek\n`📦`〡Przedmioty: **{}** • aktywne efekty: **{}** • strona **{}/{}**\n-# Kategoria: **{}** • sortowanie: `{}`{}", all.len(), effects.len(), current_page + 1, pages, inventory_categories().iter().find(|(k, _)| k == &category).map(|(_, l)| *l).unwrap_or("Wszystkie"), sort, if search.is_empty() { String::new() } else { format!(" • wyszukiwanie: **{}**", search) }));
    if let Some(notice) = notice {
        panel = panel.text(format!("`ℹ️`〡{notice}"));
    }
    if let Some(detail_id) = detail {
        if let Some(item) = all.iter().find(|i| i.id == detail_id) {
            panel = panel
                .color(prog::rarity_color(&item.rarity))
                .separator()
                .field(format!("{} `{}`〡{}", item.emoji, item.id, item.name), format!("{}\n-# Typ: `{}` • kategoria: `{}` • rzadkość: **{}**\n-# Ilość: **{}** • dostępne: **{}** • zarezerwowane: **{}**{}", item.description, item.item_type, item.category, prog::rarity_label(&item.rarity), item.quantity, item.available, item.reserved, if item.expires_seconds > 0 { format!(" • ważność: {} min", item.expires_seconds / 60) } else { String::new() }))
                .field("`✨`〡Efekty", effects_text(&item.effects))
                .small(format!("Cena bazowa: {} monet • sprzedaż: {} • przekazanie: {} • aukcja: {}", item.base_price, if item.sellable { "tak" } else { "nie" }, if item.tradeable { "tak" } else { "nie" }, if item.auctionable { "tak" } else { "nie" }));
            let mut action_buttons = Vec::new();
            if item.usable && item.available > 0 {
                action_buttons.push(ui::button(format!("{PREFIX}inv_use:{detail_id}"), "Użyj", ButtonStyle::Primary));
            }
            if item.equippable && item.available > 0 {
                action_buttons.push(ui::button(format!("{PREFIX}inv_equip:{detail_id}"), "Wyposaż", ButtonStyle::Success));
                action_buttons.push(ui::button(format!("{PREFIX}inv_unequip:{detail_id}"), "Zdejmij", ButtonStyle::Secondary));
            }
            if item.tradeable && item.available > 0 {
                action_buttons.push(ui::button(format!("{PREFIX}inv_transfer:{detail_id}"), "Przekaż", ButtonStyle::Secondary));
            }
            if item.sellable && item.available > 0 {
                action_buttons.push(ui::button(format!("{PREFIX}inv_sell:{detail_id}"), "Sprzedaj", ButtonStyle::Secondary));
            }
            if item.auctionable && item.available > 0 {
                action_buttons.push(ui::button(format!("{PREFIX}auc_new_item:{detail_id}"), "Wystaw na aukcji", ButtonStyle::Primary));
            }
            if item.removable && item.available > 0 {
                action_buttons.push(ui::button(format!("{PREFIX}inv_remove_ask:{detail_id}"), "Usuń", ButtonStyle::Danger));
            }
            action_buttons.push(ui::button(format!("{PREFIX}inv_back"), "Wróć do listy", ButtonStyle::Secondary));
            if action_buttons.len() > 1 {
                panel = panel.buttons(action_buttons);
            }
            return panel.footer();
        }
    }
    if items.is_empty() {
        panel = panel.text("Brak przedmiotów spełniających kryteria. Przedmioty zdobywasz w zadaniach, na aukcjach i od administracji.");
    } else {
        let start = current_page * page_size;
        for item in items.iter().skip(start).take(page_size) {
            panel = panel.field(format!("{} `{}`〡{}", item.emoji, item.id, item.name), format!("{} • dostępne **{}/{}**{}\n-# {}", prog::rarity_label(&item.rarity), item.available, item.quantity, if item.reserved > 0 { format!(" • zarezerwowane **{}**", item.reserved) } else { String::new() }, effects_text(&item.effects).replace('\n', " • ")));
        }
        let options: Vec<CreateSelectMenuOption> = items.iter().take(25).map(|item| {
            CreateSelectMenuOption::new(format!("{} {} (x{})", item.emoji, item.name, item.available), item.id.clone()).description(format!("{} • {}", prog::rarity_label(&item.rarity), item.item_type))
        }).collect();
        let menu = CreateSelectMenu::new("prog:inv_pick", CreateSelectMenuKind::String { options: options.into() }).placeholder("Wybierz przedmiot, aby zobaczyć szczegóły");
        panel = panel.row(CreateActionRow::select_menu(menu));
    }
    let mut nav = Vec::new();
    if current_page > 0 {
        nav.push(ui::button(format!("{PREFIX}inv_page:{}:{category}:{sort}", current_page - 1), "◀ Poprzednia", ButtonStyle::Secondary));
    }
    if current_page + 1 < pages {
        nav.push(ui::button(format!("{PREFIX}inv_page:{}:{category}:{sort}", current_page + 1), "Następna ▶", ButtonStyle::Secondary));
    }
    nav.push(ui::button(format!("{PREFIX}inv_sort:{}:{category}", match sort { "rarity" => "name", "name" => "qty", _ => "rarity" }), "Zmień sortowanie", ButtonStyle::Secondary));
    nav.push(ui::button(format!("{PREFIX}inv_cat:{}:{sort}", next_category(category)), "Następna kategoria", ButtonStyle::Secondary));
    nav.push(ui::button(format!("{PREFIX}inv_search"), "Szukaj", ButtonStyle::Secondary));
    nav.push(ui::button(format!("{PREFIX}inv_effects"), "Aktywne efekty", ButtonStyle::Primary));
    panel = panel.buttons(nav);
    panel.footer()
}

fn next_category(current: &str) -> &'static str {
    let cats = ["all", "booster", "ticket", "cosmetic", "material", "other"];
    let idx = cats.iter().position(|c| *c == current).unwrap_or(0);
    cats[(idx + 1) % cats.len()]
}

fn effects_panel(guild: &str, user: &str) -> ui::Panel {
    let effects = prog::active_effects(guild, user);
    let rules = prog::effect_settings(guild);
    let mut panel = ui::brand("Aktywne efekty").text(format!("## `✨`〡Aktywne efekty\n`📊`〡Liczba aktywnych efektów: **{}**\n-# Zasada łączenia: `{}` • maksymalny bonus: `{:.0}%` • maksymalny czas: `{} min`", effects.len(), rules.merge_mode, rules.max_bonus * 100.0, rules.max_duration_seconds / 60));
    if effects.is_empty() {
        panel = panel.text("Brak aktywnych efektów. Użyj przedmiotu z ekwipunku, aby aktywować booster.");
    }
    let now = prog::now();
    for (_, effect_type, value, source, started_at, expires_at) in effects {
        let remaining = if expires_at > 0 { format!("<t:{expires_at}:R>") } else { "bezterminowo".into() };
        panel = panel.field(format!("`{}`〡{}", "⚡", effect_label(&effect_type)), format!("Wartość: **{}{}{}** • źródło: **{}**\n-# Start: <t:{started_at}:F> • wygasa: {} • pozostało: {}", effect_bonus_label(&effect_type, value), if effect_bonus_label(&effect_type, value).is_empty() { "" } else { "" }, if matches!(effect_type.as_str(), "GRANT_XP_BOOST" | "GRANT_MONEY_BOOST") { "" } else { "" }, source, if expires_at > 0 { format!("<t:{expires_at}:F>") } else { "—".into() }, remaining));
    }
    let _ = now;
    panel.buttons(vec![ui::button(format!("{PREFIX}inv_back"), "◀ Wróć do ekwipunku", ButtonStyle::Secondary)]).footer()
}

struct EkwipunekCommand;
impl SlashCommand for EkwipunekCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("ekwipunek")
            .description("Ekwipunek przedmiotów: przeglądaj, używaj, wyposażaj, przekazuj i sprzedawaj")
            .add_option(CreateCommandOption::new(CommandOptionType::String, "szukaj", "Wyszukaj przedmiot po nazwie lub ID"))
            .add_option(CreateCommandOption::new(CommandOptionType::String, "kategoria", "Filtr kategorii")
                .add_string_choice("Wszystkie", "all").add_string_choice("Boostery", "booster").add_string_choice("Bilety", "ticket").add_string_choice("Kosmetyki", "cosmetic").add_string_choice("Materiały", "material").add_string_choice("Inne", "other"))
            .add_option(CreateCommandOption::new(CommandOptionType::String, "sortowanie", "Sortowanie listy")
                .add_string_choice("Rzadkość", "rarity").add_string_choice("Nazwa", "name").add_string_choice("Ilość", "qty").add_string_choice("Typ", "type"))
    }
    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else { return };
            let guild = guild_id.get().to_string();
            let user = actor_id(command).get().to_string();
            let search = string_option(command, "szukaj").unwrap_or_default();
            let category = string_option(command, "kategoria").unwrap_or_else(|| "all".into());
            let sort = string_option(command, "sortowanie").unwrap_or_else(|| "rarity".into());
            let panel = inventory_panel(&guild, &user, None, &category, &search, &sort, 0, None);
            reply_panel(ctx, command, panel, true).await;
        })
    }
}
inventory::submit! { CommandRegistration { create: || Box::new(EkwipunekCommand) } }

// ---------------------------------------------------------------- auction UI

fn tab_label(tab: &str) -> &'static str {
    match tab {
        "characters" => "Postacie anime", "items" => "Przedmioty", "mine" => "Moje aukcje",
        "bids" => "Moje oferty", "watchlist" => "Obserwowane", "history" => "Historia", _ => "Wszystkie",
    }
}

fn auction_panel(guild: &str, user: &str, tab: &str, sort: &str, notice: Option<&str>) -> ui::Panel {
    let settings = prog::auction_settings(guild);
    let eco_settings = eco::get_settings(guild);
    let filter = serde_json::json!({"tab": tab, "sort": sort});
    let items = prog::auctions_query(guild, &filter, Some(user));
    let mut panel = ui::brand(format!("Aukcje — {}", tab_label(tab)))
        .text(format!("## `🔨`〡Centrum aukcyjne\n`📊`〡Znaleziono: **{}** • prowizja: **{}%** • przebicie min.: **{}%** (min. {} monet)\n-# Aktywne aukcje: `{}/{}` • anti-sniping: **{}** • automatyczne licytowanie: **{}**", items.len(), settings.fee_percent, settings.min_increment_percent, settings.min_increment_flat, prog::auctions_query(guild, &serde_json::json!({"tab":"mine"}), Some(user)).iter().filter(|a| a.status == "ACTIVE").count(), settings.max_active_per_user, if settings.anti_sniping { "wł." } else { "wył." }, if settings.auto_bid_enabled { "wł." } else { "wył." }));
    if let Some(notice) = notice {
        panel = panel.text(format!("`ℹ️`〡{notice}"));
    }
    if !settings.enabled {
        panel = panel.text("`⛔`〡Aukcje są wyłączone przez administrację.");
    }
    if items.is_empty() {
        panel = panel.text("Brak aukcji spełniających kryteria. Wystaw przedmiot lub postać przyciskami poniżej.");
    } else {
        for a in items.iter().take(8) {
            let end = if a.status == "ACTIVE" { format!("<t:{}:R>", a.ends_at) } else { a.status.clone() };
            panel = panel.field(format!("`{}`〡{}", if a.source_type == "character" { "🃏" } else { "📦" }, a.item_name), format!("{} • cena: **{}** • ofert: **{}**{} • kończy się: {}\n-# Sprzedawca: <@{}> • ID: `{}`", prog::rarity_label(&a.rarity), eco_settings.format_money(a.current_price), a.bid_count, if a.buy_now > 0 { format!(" • Kup teraz: **{}**", eco_settings.format_money(a.buy_now)) } else { String::new() }, end, a.seller_id, a.id));
        }
        let options: Vec<CreateSelectMenuOption> = items.iter().take(25).map(|a| {
            CreateSelectMenuOption::new(format!("{} — {}", a.item_name, eco_settings.format_money(a.current_price)), a.id.clone()).description(format!("{} • {} • ofert: {}", prog::rarity_label(&a.rarity), a.status, a.bid_count))
        }).collect();
        let menu = CreateSelectMenu::new("prog:auc_pick", CreateSelectMenuKind::String { options: options.into() }).placeholder("Wybierz aukcję, aby zobaczyć szczegóły");
        panel = panel.row(CreateActionRow::select_menu(menu));
    }
    let tab_ids = ["all", "characters", "items", "mine", "bids", "watchlist", "history"];
    let tab_buttons: Vec<_> = tab_ids.iter().map(|t| ui::button(format!("{PREFIX}auc_tab:{t}:{sort}"), tab_label(t), if *t == tab { ButtonStyle::Primary } else { ButtonStyle::Secondary })).collect();
    panel = panel.buttons(tab_buttons);
    panel = panel.buttons(vec![
        ui::button(format!("{PREFIX}auc_sort:{}:{tab}", match sort { "newest" => "ending", "ending" => "cheap", "cheap" => "expensive", "expensive" => "bids", _ => "newest" }), format!("Sortuj: {}", match sort { "ending" => "kończące się", "cheap" => "najtańsze", "expensive" => "najdroższe", "bids" => "najwięcej ofert", _ => "najnowsze" }), ButtonStyle::Secondary),
        ui::button(format!("{PREFIX}auc_new_item"), "Wystaw przedmiot", ButtonStyle::Success),
        ui::button(format!("{PREFIX}auc_new_char"), "Wystaw postać", ButtonStyle::Success),
    ]);
    panel.footer()
}

fn auction_detail_panel(guild: &str, user: &str, auction_id: &str, notice: Option<&str>) -> ui::Panel {
    let details = prog::auction_details(auction_id);
    if details.is_null() {
        return ui::warn("Nie znaleziono aukcji").text("Aukcja mogła zostać usunięta.").footer();
    }
    let eco_settings = eco::get_settings(guild);
    let auction: prog::AuctionView = match serde_json::from_value(details.clone()) {
        Ok(a) => a,
        Err(_) => return ui::warn("Błąd danych aukcji").footer(),
    };
    let settings = prog::auction_settings(guild);
    let next_bid = auction.current_price + (auction.current_price as f64 * settings.min_increment_percent / 100.0).ceil().max(settings.min_increment_flat as f64) as i64;
    let mut panel = ui::brand(format!("Aukcja — {}", auction.item_name))
        .color(prog::rarity_color(&auction.rarity))
        .text(format!("## `🔨`〡{}\n{} • status: **{}** • ofert: **{}**", auction.item_name, prog::rarity_label(&auction.rarity), auction.status, auction.bid_count));
    if !auction.image.is_empty() && (auction.image.starts_with("https://") || auction.image.starts_with("http://")) {
        panel = panel.image(auction.image.clone());
    }
    panel = panel
        .field("`👤`〡Sprzedawca", format!("<@{}>\n-# ID aukcji: `{}`", auction.seller_id, auction.id))
        .field("`💰`〡Cena", format!("Aktualna: **{}** • startowa: **{}** • następne min. przebicie: **{}**{}\n-# Cena minimalna: {}", eco_settings.format_money(auction.current_price), eco_settings.format_money(auction.starting_price), eco_settings.format_money(next_bid), if auction.buy_now > 0 { format!(" • Kup teraz: **{}**", eco_settings.format_money(auction.buy_now)) } else { String::new() }, if auction.starting_price == 0 { "—".into() } else { eco_settings.format_money(auction.starting_price) }))
        .field("`⏰`〡Czas", format!("Zakończenie: <t:{}:F> (<t:{}:R>){}", auction.ends_at, auction.ends_at, if auction.extended_seconds > 0 { format!(" • przedłużono o {} s", auction.extended_seconds) } else { String::new() }))
        .field("`📈`〡Prowadzący", match &auction.current_bidder_id { Some(id) => format!("<@{id}>"), None => "brak ofert".into() });
    if let Some(notice) = notice {
        panel = panel.text(format!("`ℹ️`〡{notice}"));
    }
    if let Some(bids) = details.get("bids").and_then(serde_json::Value::as_array) {
        if !bids.is_empty() {
            let lines: Vec<String> = bids.iter().take(5).map(|b| format!("<@{}> — **{}** (<t:{}:R>)", b.get("userId").and_then(serde_json::Value::as_str).unwrap_or("?"), eco_settings.format_money(b.get("amount").and_then(serde_json::Value::as_i64).unwrap_or(0)), b.get("createdAt").and_then(serde_json::Value::as_i64).unwrap_or(0))).collect();
            panel = panel.field("`📜`〡Ostatnie oferty", lines.join("\n"));
        }
    }
    if let Some(history) = details.get("statusHistory").and_then(serde_json::Value::as_array) {
        if !history.is_empty() {
            let lines: Vec<String> = history.iter().rev().take(5).map(|h| format!("{} → **{}**{} (<t:{}:R>)", h.get("from").and_then(serde_json::Value::as_str).filter(|s| !s.is_empty()).unwrap_or("—"), h.get("to").and_then(serde_json::Value::as_str).unwrap_or("?"), h.get("reason").and_then(serde_json::Value::as_str).filter(|s| !s.is_empty()).map(|r| format!(" • {r}")).unwrap_or_default(), h.get("createdAt").and_then(serde_json::Value::as_i64).unwrap_or(0))).collect();
            panel = panel.field("`🗂️`〡Historia statusów", lines.join("\n"));
        }
    }
    let watched = details.get("watchers").and_then(serde_json::Value::as_i64).unwrap_or(0);
    panel = panel.small(format!("Obserwujących: {} • automatyczne licytowanie: {}", watched, if auction.auto_bid_enabled { "włączone" } else { "wyłączone" }));
    let mut buttons = Vec::new();
    if auction.status == "ACTIVE" {
        if auction.seller_id != user {
            buttons.push(ui::button(format!("{PREFIX}auc_bid:{auction_id}"), "Licytuj", ButtonStyle::Primary));
            if auction.buy_now > 0 && settings.buy_now_enabled {
                buttons.push(ui::button(format!("{PREFIX}auc_buy_ask:{auction_id}"), format!("Kup teraz ({})", eco_settings.format_money(auction.buy_now)), ButtonStyle::Success));
            }
        } else if auction.bid_count == 0 {
            buttons.push(ui::button(format!("{PREFIX}auc_cancel:{auction_id}"), "Anuluj aukcję", ButtonStyle::Danger));
        }
        buttons.push(ui::button(format!("{PREFIX}auc_watch:{auction_id}"), "Obserwuj / przestań", ButtonStyle::Secondary));
    }
    buttons.push(ui::button(format!("{PREFIX}auc_tab:all:newest"), "◀ Wróć do listy", ButtonStyle::Secondary));
    panel.buttons(buttons).footer()
}

struct AukcjeCommand;
impl SlashCommand for AukcjeCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("aukcje")
            .description("Centrum aukcyjne: aukcje postaci i przedmiotów, licytowanie, Kup teraz, obserwowane")
            .add_option(CreateCommandOption::new(CommandOptionType::String, "zakladka", "Zakładka")
                .add_string_choice("Wszystkie", "all").add_string_choice("Postacie anime", "characters").add_string_choice("Przedmioty", "items").add_string_choice("Moje aukcje", "mine").add_string_choice("Moje oferty", "bids").add_string_choice("Obserwowane", "watchlist").add_string_choice("Historia", "history"))
            .add_option(CreateCommandOption::new(CommandOptionType::String, "sortowanie", "Sortowanie")
                .add_string_choice("Najnowsze", "newest").add_string_choice("Kończące się najwcześniej", "ending").add_string_choice("Najtańsze", "cheap").add_string_choice("Najdroższe", "expensive").add_string_choice("Najwięcej ofert", "bids"))
    }
    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else { return };
            let guild = guild_id.get().to_string();
            let user = actor_id(command).get().to_string();
            let tab = string_option(command, "zakladka").unwrap_or_else(|| "all".into());
            let sort = string_option(command, "sortowanie").unwrap_or_else(|| "newest".into());
            let panel = auction_panel(&guild, &user, &tab, &sort, None);
            reply_panel(ctx, command, panel, true).await;
        })
    }
}
inventory::submit! { CommandRegistration { create: || Box::new(AukcjeCommand) } }

// ---------------------------------------------------------------- quest UI

fn assignment_progress_text(a: &serde_json::Value) -> String {
    let objectives = a.get("objectives").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
    let progress = a.get("progress").cloned().unwrap_or(serde_json::json!({}));
    if objectives.is_empty() { return "Brak celów.".into(); }
    let mut lines = Vec::new();
    for (i, obj) in objectives.iter().enumerate() {
        let kind = obj.get("type").and_then(serde_json::Value::as_str).unwrap_or("");
        let target = obj.get("target").and_then(serde_json::Value::as_f64).unwrap_or(1.0);
        let current = progress.get(format!("{i}:{kind}")).and_then(serde_json::Value::as_f64).unwrap_or(0.0).min(target);
        let ratio = if target > 0.0 { current / target } else { 0.0 };
        lines.push(format!("`{}` {}  ({:.0}/{:.0})", kind, ui::bar(ratio), current, target));
    }
    lines.join("\n")
}

fn difficulty_label_pub(d: &str) -> &'static str { difficulty_label(d) }

fn quest_panel(guild: &str, user: &str, notice: Option<&str>) -> ui::Panel {
    let now = prog::now();
    let data = prog::quest_panel_data(guild, user, now);
    let settings = prog::quest_settings(guild);
    let assignments = data.get("assignments").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
    let mandatory: Vec<_> = assignments.iter().filter(|a| a.get("mandatory").and_then(serde_json::Value::as_bool).unwrap_or(true)).collect();
    let completed_count = mandatory.iter().filter(|a| matches!(a.get("status").and_then(serde_json::Value::as_str), Some("completed" | "claimed"))).count();
    let claimable: Vec<_> = assignments.iter().filter(|a| a.get("status").and_then(serde_json::Value::as_str) == Some("completed")).collect();
    let streak = data.get("streak").and_then(serde_json::Value::as_i64).unwrap_or(0);
    let longest = data.get("longestStreak").and_then(serde_json::Value::as_i64).unwrap_or(0);
    let total_days = data.get("totalDays").and_then(serde_json::Value::as_i64).unwrap_or(0);
    let free_left = data.get("freeRerollsLeft").and_then(serde_json::Value::as_i64).unwrap_or(0);
    let extra = data.get("extraRerolls").and_then(serde_json::Value::as_i64).unwrap_or(0);
    let reset_at = data.get("resetAt").and_then(serde_json::Value::as_i64).unwrap_or(now + 3600);
    let mut panel = ui::brand("Zadania dzienne")
        .text(format!("## `📜`〡Zadania dzienne\n`✅`〡Ukończone obowiązkowe: **{}/{}** • do odebrania: **{}** • reset: <t:{reset_at}:R>\n-# Seria: **{}** dni (najdłuższa **{}** • łącznie **{}**) • darmowe wymiany: **{}** • bilety wymiany: **{}**", completed_count, mandatory.len(), claimable.len(), streak, longest, total_days, free_left, extra));
    if let Some(notice) = notice {
        panel = panel.text(format!("`ℹ️`〡{notice}"));
    }
    if assignments.is_empty() {
        panel = panel.text("Brak przypisanych zadań na dzisiaj.");
    }
    for a in assignments.iter().take(7) {
        let status = a.get("status").and_then(serde_json::Value::as_str).unwrap_or("active");
        let icon = a.get("icon").and_then(serde_json::Value::as_str).unwrap_or("📜");
        let name = a.get("name").and_then(serde_json::Value::as_str).unwrap_or("Zadanie");
        let difficulty = a.get("difficulty").and_then(serde_json::Value::as_str).unwrap_or("easy");
        let mandatory_flag = a.get("mandatory").and_then(serde_json::Value::as_bool).unwrap_or(true);
        let rewards = a.get("rewards").cloned().unwrap_or(serde_json::json!([]));
        let status_label = match status { "completed" => "✅ ukończone — odbierz nagrodę", "claimed" => "🏁 odebrane", "cancelled" => "⛔ anulowane", _ => "⏳ w trakcie" };
        panel = panel.field(format!("{} `{}`〡{}", icon, difficulty_label(difficulty), name), format!("{}\nNagrody: **{}**\n-# {} • {} • status: {}", assignment_progress_text(a), summarize_rewards(&rewards), if mandatory_flag { "obowiązkowe" } else { "opcjonalne" }, a.get("description").and_then(serde_json::Value::as_str).unwrap_or(""), status_label));
    }
    panel = panel.field("`🎁`〡Bonus za komplet", summarize_rewards(&serde_json::json!(settings.completion_bonus)));
    let mut claim_buttons = Vec::new();
    for a in claimable.iter().take(4) {
        let id = a.get("id").and_then(serde_json::Value::as_str).unwrap_or("");
        let name = a.get("name").and_then(serde_json::Value::as_str).unwrap_or("Zadanie");
        let short: String = name.chars().take(18).collect();
        claim_buttons.push(ui::button(format!("{PREFIX}quest_claim:{id}"), format!("Odbierz: {short}"), ButtonStyle::Success));
    }
    if !claim_buttons.is_empty() {
        panel = panel.buttons(claim_buttons);
    }
    let mut action_buttons = vec![ui::button(format!("{PREFIX}quest_claim_all"), "Odbierz wszystkie", ButtonStyle::Primary), ui::button(format!("{PREFIX}quest_history"), "Historia", ButtonStyle::Secondary), ui::button(format!("{PREFIX}quest_back"), "Odśwież", ButtonStyle::Secondary)];
    panel = panel.buttons(action_buttons.drain(..).collect());
    let reroll_options: Vec<CreateSelectMenuOption> = assignments.iter().filter(|a| a.get("status").and_then(serde_json::Value::as_str) == Some("active")).map(|a| {
        let id = a.get("id").and_then(serde_json::Value::as_str).unwrap_or("");
        let name = a.get("name").and_then(serde_json::Value::as_str).unwrap_or("Zadanie").to_string();
        let diff = difficulty_label_pub(a.get("difficulty").and_then(serde_json::Value::as_str).unwrap_or("easy")).to_string();
        CreateSelectMenuOption::new(format!("{name} ({diff})"), id.to_string()).description("Wybierz, aby wymienić to zadanie".to_string())
    }).collect();
    if !reroll_options.is_empty() {
        let menu = CreateSelectMenu::new("prog:quest_reroll_pick", CreateSelectMenuKind::String { options: reroll_options.into() }).placeholder("Wymień niewykonane zadanie");
        panel = panel.row(CreateActionRow::select_menu(menu));
    }
    let detail_options: Vec<CreateSelectMenuOption> = assignments.iter().map(|a| {
        let id = a.get("id").and_then(serde_json::Value::as_str).unwrap_or("");
        let name = a.get("name").and_then(serde_json::Value::as_str).unwrap_or("Zadanie").to_string();
        CreateSelectMenuOption::new(name, id.to_string()).description("Pokaż szczegóły zadania".to_string())
    }).collect();
    if !detail_options.is_empty() {
        let menu = CreateSelectMenu::new("prog:quest_detail_pick", CreateSelectMenuKind::String { options: detail_options.into() }).placeholder("Szczegóły zadania");
        panel = panel.row(CreateActionRow::select_menu(menu));
    }
    panel.footer()
}

fn quest_detail_panel(guild: &str, user: &str, assignment_id: &str) -> ui::Panel {
    let data = prog::quest_panel_data(guild, user, prog::now());
    let assignments = data.get("assignments").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
    let Some(a) = assignments.iter().find(|a| a.get("id").and_then(serde_json::Value::as_str) == Some(assignment_id)) else {
        return ui::warn("Nie znaleziono zadania").footer();
    };
    let name = a.get("name").and_then(serde_json::Value::as_str).unwrap_or("Zadanie");
    let icon = a.get("icon").and_then(serde_json::Value::as_str).unwrap_or("📜");
    let difficulty = a.get("difficulty").and_then(serde_json::Value::as_str).unwrap_or("easy");
    let status = a.get("status").and_then(serde_json::Value::as_str).unwrap_or("active");
    let description = a.get("description").and_then(serde_json::Value::as_str).unwrap_or("");
    let rewards = a.get("rewards").cloned().unwrap_or(serde_json::json!([]));
    let objectives = a.get("objectives").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
    let mut objective_lines = Vec::new();
    for o in &objectives {
        let kind = o.get("type").and_then(serde_json::Value::as_str).unwrap_or("");
        let target = o.get("target").and_then(serde_json::Value::as_f64).unwrap_or(1.0);
        objective_lines.push(format!("`{}` — cel: **{:.0}**", kind, target));
    }
    let mut panel = ui::brand(format!("Zadanie — {name}"))
        .text(format!("## {} `{}`〡{}\n{}", icon, difficulty_label(difficulty), name, description))
        .field("`🎯`〡Cele", objective_lines.join("\n"))
        .field("`📊`〡Postęp", assignment_progress_text(a))
        .field("`🎁`〡Nagrody", summarize_rewards(&rewards))
        .field("`ℹ️`〡Informacje", format!("Status: **{}** • obowiązkowe: **{}** • wersja definicji: **{}**\n-# Przypisano: <t:{}:F> • wygasa nagroda: <t:{}:R>", status, if a.get("mandatory").and_then(serde_json::Value::as_bool).unwrap_or(true) { "tak" } else { "nie" }, a.get("definitionVersion").and_then(serde_json::Value::as_i64).unwrap_or(1), a.get("assignedAt").and_then(serde_json::Value::as_i64).unwrap_or(0), a.get("rewardExpiresAt").and_then(serde_json::Value::as_i64).unwrap_or(0)));
    if status == "completed" {
        panel = panel.buttons(vec![ui::button(format!("{PREFIX}quest_claim:{assignment_id}"), "Odbierz nagrodę", ButtonStyle::Success)]);
    }
    panel.buttons(vec![ui::button(format!("{PREFIX}quest_back"), "◀ Wróć do zadań", ButtonStyle::Secondary)]).footer()
}

fn quest_history_panel(guild: &str, user: &str) -> ui::Panel {
    let data = prog::user_progression_data(guild, user);
    let history = data.get("history").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
    let streak = data.get("streak").cloned().unwrap_or(serde_json::json!({}));
    let events = data.get("events").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
    let mut panel = ui::brand("Historia zadań").text(format!("## `🗂️`〡Historia zadań\n`🔥`〡Seria: **{}** • najdłuższa: **{}** • łącznie dni: **{}**\n-# Zdarzeń domenowych: **{}** (ostatnie 100)", streak.get("current").and_then(serde_json::Value::as_i64).unwrap_or(0), streak.get("longest").and_then(serde_json::Value::as_i64).unwrap_or(0), streak.get("totalDays").and_then(serde_json::Value::as_i64).unwrap_or(0), events.len()));
    if history.is_empty() {
        panel = panel.text("Brak historycznych zadań.");
    }
    for h in history.iter().take(10) {
        let name = h.get("name").and_then(serde_json::Value::as_str).unwrap_or("Zadanie");
        let period = h.get("periodKey").and_then(serde_json::Value::as_str).unwrap_or("");
        let status = h.get("status").and_then(serde_json::Value::as_str).unwrap_or("");
        let claimed = h.get("claimedAt").and_then(serde_json::Value::as_i64).unwrap_or(0);
        panel = panel.field(format!("`{}`〡{}", period, name), format!("{} • status: `{}` • nagroda: {}", difficulty_label_pub(h.get("difficulty").and_then(serde_json::Value::as_str).unwrap_or("easy")), status, if claimed > 0 { format!("odebrana <t:{claimed}:R>") } else { "nieodebrana".into() }));
    }
    panel.buttons(vec![ui::button(format!("{PREFIX}quest_back"), "◀ Wróć do zadań", ButtonStyle::Secondary)]).footer()
}

struct ZadaniaCommand;
impl SlashCommand for ZadaniaCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("zadania").description("Zadania dzienne: postęp, nagrody, bonus za komplet, seria i wymiany")
    }
    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else { return };
            let guild = guild_id.get().to_string();
            let user = actor_id(command).get().to_string();
            let panel = quest_panel(&guild, &user, None);
            reply_panel(ctx, command, panel, true).await;
        })
    }
}
inventory::submit! { CommandRegistration { create: || Box::new(ZadaniaCommand) } }

// ---------------------------------------------------------------- interactions

struct ProgressionButton;
impl ButtonHandler for ProgressionButton {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str().to_string();
            let Some(rest) = id.strip_prefix(PREFIX) else { return };
            let Some(guild_id) = interaction.guild_id else { return };
            let guild = guild_id.get().to_string();
            let user = interaction.user.id.get().to_string();
            let now = prog::now();

            if let Some(item_id) = rest.strip_prefix("inv_use:") {
                let input = CreateInputText::new(InputTextStyle::Short, "quantity").placeholder("1").required(true).max_length(10).value("1");
                let modal = CreateModal::new(format!("{PREFIX}modal:use:{item_id}"), "Użycie przedmiotu").components(vec![CreateModalComponent::Label(CreateLabel::input_text("Ilość (potwierdź użycie)", input))]);
                let _ = interaction.create_response(&ctx.http, CreateInteractionResponse::Modal(modal)).await;
                return;
            }
            if let Some(item_id) = rest.strip_prefix("inv_transfer:") {
                let user_input = CreateInputText::new(InputTextStyle::Short, "target").placeholder("ID użytkownika lub @wzmianka").required(true).max_length(40);
                let qty_input = CreateInputText::new(InputTextStyle::Short, "quantity").placeholder("1").required(true).max_length(10).value("1");
                let modal = CreateModal::new(format!("{PREFIX}modal:transfer:{item_id}"), "Przekazanie przedmiotu").components(vec![CreateModalComponent::Label(CreateLabel::input_text("Odbiorca", user_input)), CreateModalComponent::Label(CreateLabel::input_text("Ilość", qty_input))]);
                let _ = interaction.create_response(&ctx.http, CreateInteractionResponse::Modal(modal)).await;
                return;
            }
            if let Some(item_id) = rest.strip_prefix("inv_sell:") {
                let input = CreateInputText::new(InputTextStyle::Short, "quantity").placeholder("1").required(true).max_length(10).value("1");
                let modal = CreateModal::new(format!("{PREFIX}modal:sell:{item_id}"), "Sprzedaż przedmiotu systemowi").components(vec![CreateModalComponent::Label(CreateLabel::input_text("Ilość (potwierdź sprzedaż)", input))]);
                let _ = interaction.create_response(&ctx.http, CreateInteractionResponse::Modal(modal)).await;
                return;
            }
            if let Some(item_id) = rest.strip_prefix("inv_equip:") {
                let result = prog::equip_item(&guild, &user, item_id, true, now);
                let panel = match result { Ok(msg) => inventory_panel(&guild, &user, Some(item_id), "all", "", "rarity", 0, Some(&msg)), Err(err) => inventory_panel(&guild, &user, Some(item_id), "all", "", "rarity", 0, Some(&format!("Błąd: {err}"))) };
                component_update_panel(ctx, interaction, panel).await;
                return;
            }
            if let Some(item_id) = rest.strip_prefix("inv_unequip:") {
                let result = prog::equip_item(&guild, &user, item_id, false, now);
                let panel = match result { Ok(msg) => inventory_panel(&guild, &user, Some(item_id), "all", "", "rarity", 0, Some(&msg)), Err(err) => inventory_panel(&guild, &user, Some(item_id), "all", "", "rarity", 0, Some(&format!("Błąd: {err}"))) };
                component_update_panel(ctx, interaction, panel).await;
                return;
            }
            if let Some(item_id) = rest.strip_prefix("inv_remove_ask:") {
                let Some(item) = prog::inventory(&guild, &user).into_iter().find(|i| i.id == item_id) else { component_reply_panel(ctx, interaction, ui::warn("Nie masz tego przedmiotu").footer(), true).await; return; };
                let panel = ui::warn("Potwierdź usunięcie").text(format!("Czy na pewno chcesz usunąć **{}** {} x1? Tej operacji nie można cofnąć. Dostępne: **{}**.", item.emoji, item.name, item.available)).buttons(vec![
                    ui::button(format!("{PREFIX}inv_remove_do:{item_id}"), "Tak, usuń 1 sztukę", ButtonStyle::Danger),
                    ui::button(format!("{PREFIX}inv_back"), "Anuluj", ButtonStyle::Secondary),
                ]).footer();
                component_reply_panel(ctx, interaction, panel, true).await;
                return;
            }
            if let Some(item_id) = rest.strip_prefix("inv_remove_do:") {
                let Some(item) = prog::inventory(&guild, &user).into_iter().find(|i| i.id == item_id) else { component_reply_panel(ctx, interaction, ui::warn("Nie masz tego przedmiotu").footer(), true).await; return; };
                if !item.removable { component_reply_panel(ctx, interaction, ui::warn("Tego przedmiotu nie można usunąć").footer(), true).await; return; }
                let result = prog::remove_item(&guild, &user, item_id, 1, "inventory", "Ręczne usunięcie przez użytkownika", &user, now);
                let panel = match result { Ok(()) => inventory_panel(&guild, &user, None, "all", "", "rarity", 0, Some("Usunięto 1 sztukę przedmiotu.")), Err(err) => inventory_panel(&guild, &user, Some(item_id), "all", "", "rarity", 0, Some(&format!("Błąd: {err}"))) };
                component_update_panel(ctx, interaction, panel).await;
                return;
            }
            if let Some(rest) = rest.strip_prefix("inv_page:") {
                let parts: Vec<&str> = rest.split(':').collect();
                let page = parts.first().and_then(|p| p.parse::<usize>().ok()).unwrap_or(0);
                let cat = parts.get(1).copied().unwrap_or("all");
                let sort = parts.get(2).copied().unwrap_or("rarity");
                component_update_panel(ctx, interaction, inventory_panel(&guild, &user, None, cat, "", sort, page, None)).await;
                return;
            }
            if let Some(rest) = rest.strip_prefix("inv_cat:") {
                let parts: Vec<&str> = rest.split(':').collect();
                let cat = parts.first().copied().unwrap_or("all");
                let sort = parts.get(1).copied().unwrap_or("rarity");
                component_update_panel(ctx, interaction, inventory_panel(&guild, &user, None, cat, "", sort, 0, None)).await;
                return;
            }
            if let Some(rest) = rest.strip_prefix("inv_sort:") {
                let parts: Vec<&str> = rest.split(':').collect();
                let sort = parts.first().copied().unwrap_or("rarity");
                let cat = parts.get(1).copied().unwrap_or("all");
                component_update_panel(ctx, interaction, inventory_panel(&guild, &user, None, cat, "", sort, 0, None)).await;
                return;
            }
            if rest == "inv_search" {
                let input = CreateInputText::new(InputTextStyle::Short, "query").placeholder("Nazwa lub ID przedmiotu").required(false).max_length(60);
                let modal = CreateModal::new(format!("{PREFIX}modal:search"), "Wyszukiwanie w ekwipunku").components(vec![CreateModalComponent::Label(CreateLabel::input_text("Szukaj", input))]);
                let _ = interaction.create_response(&ctx.http, CreateInteractionResponse::Modal(modal)).await;
                return;
            }
            if rest == "inv_back" {
                component_update_panel(ctx, interaction, inventory_panel(&guild, &user, None, "all", "", "rarity", 0, None)).await;
                return;
            }
            if rest == "inv_effects" {
                component_update_panel(ctx, interaction, effects_panel(&guild, &user)).await;
                return;
            }

            if let Some(rest) = rest.strip_prefix("auc_tab:") {
                let parts: Vec<&str> = rest.split(':').collect();
                let tab = parts.first().copied().unwrap_or("all");
                let sort = parts.get(1).copied().unwrap_or("newest");
                component_update_panel(ctx, interaction, auction_panel(&guild, &user, tab, sort, None)).await;
                return;
            }
            if let Some(rest) = rest.strip_prefix("auc_sort:") {
                let parts: Vec<&str> = rest.split(':').collect();
                let sort = parts.first().copied().unwrap_or("newest");
                let tab = parts.get(1).copied().unwrap_or("all");
                component_update_panel(ctx, interaction, auction_panel(&guild, &user, tab, sort, None)).await;
                return;
            }
            if rest == "auc_new_item" {
                let msg = "";
                let _ = msg;
                let defaults = [("item", "ID przedmiotu", "np. xp_booster", ""), ("quantity", "Ilość", "1", "1"), ("starting", "Cena startowa (monety)", "100", ""), ("reserve", "Cena minimalna sprzedaży (0 = brak)", "0", "0"), ("buy_now", "Kup teraz (0 = brak)", "0", "0")];
                let mut comps = Vec::new();
                for (key, label, placeholder, value) in defaults {
                    let mut input = CreateInputText::new(InputTextStyle::Short, key.to_string()).placeholder(placeholder).required(key == "item" || key == "quantity" || key == "starting").max_length(20);
                    if !value.is_empty() { input = input.value(value); }
                    comps.push(CreateModalComponent::Label(CreateLabel::input_text(label.to_string(), input)));
                }
                let modal = CreateModal::new(format!("{PREFIX}modal:auc_item"), "Aukcja przedmiotu — krok 1/2").components(comps);
                let _ = interaction.create_response(&ctx.http, CreateInteractionResponse::Modal(modal)).await;
                return;
            }
            if rest == "auc_new_char" {
                let mut comps = Vec::new();
                for (key, label, placeholder, value) in [("character", "ID postaci anime", "np. 12345", ""), ("starting", "Cena startowa (monety)", "500", ""), ("reserve", "Cena minimalna sprzedaży (0 = brak)", "0", "0"), ("buy_now", "Kup teraz (0 = brak)", "0", "0")] {
                    let mut input = CreateInputText::new(InputTextStyle::Short, key.to_string()).placeholder(placeholder).required(key == "character" || key == "starting").max_length(20);
                    if !value.is_empty() { input = input.value(value); }
                    comps.push(CreateModalComponent::Label(CreateLabel::input_text(label.to_string(), input)));
                }
                let modal = CreateModal::new(format!("{PREFIX}modal:auc_char"), "Aukcja postaci — krok 1/2").components(comps);
                let _ = interaction.create_response(&ctx.http, CreateInteractionResponse::Modal(modal)).await;
                return;
            }
            if let Some(rest) = rest.strip_prefix("auc_new_item:") {
                let item_id = rest.to_string();
                let defaults = [("quantity", "Ilość", "1", "1"), ("starting", "Cena startowa (monety)", "100", ""), ("reserve", "Cena minimalna sprzedaży (0 = brak)", "0", "0"), ("buy_now", "Kup teraz (0 = brak)", "0", "0")];
                let mut comps = Vec::new();
                for (key, label, placeholder, value) in defaults {
                    let mut input = CreateInputText::new(InputTextStyle::Short, key.to_string()).placeholder(placeholder).required(key != "reserve" && key != "buy_now").max_length(20);
                    if !value.is_empty() { input = input.value(value); }
                    comps.push(CreateModalComponent::Label(CreateLabel::input_text(label.to_string(), input)));
                }
                let modal = CreateModal::new(format!("{PREFIX}modal:auc_item_id:{item_id}"), "Aukcja przedmiotu — krok 1/2").components(comps);
                let _ = interaction.create_response(&ctx.http, CreateInteractionResponse::Modal(modal)).await;
                return;
            }
            if let Some(token) = rest.strip_prefix("auc_create_cancel:") {
                pending().lock().map(|mut map| { map.remove(token); }).ok();
                component_update_panel(ctx, interaction, auction_panel(&guild, &user, "all", "newest", Some("Anulowano tworzenie aukcji."))).await;
                return;
            }
            if let Some(token) = rest.strip_prefix("auc_create_confirm:") {
                let draft = pending().lock().ok().and_then(|mut map| map.remove(token));
                let Some(draft) = draft else { component_reply_panel(ctx, interaction, ui::warn("Sesja tworzenia aukcji wygasła").footer(), true).await; return; };
                if draft.guild != guild || draft.user != user { component_reply_panel(ctx, interaction, ui::warn("To nie Twoja operacja").footer(), true).await; return; }
                let settings = prog::auction_settings(&guild);
                if !settings.excluded_roles.is_empty() {
                    let member_roles: Vec<String> = interaction.member.as_ref().map(|m| m.roles.iter().map(|r| r.get().to_string()).collect()).unwrap_or_default();
                    if member_roles.iter().any(|r| settings.excluded_roles.contains(r)) {
                        component_reply_panel(ctx, interaction, ui::warn("Nie możesz wystawić aukcji").text("Twoja rola jest wykluczona z aukcji.").footer(), true).await;
                        return;
                    }
                }
                if !settings.allowed_channels.is_empty() && !settings.allowed_channels.contains(&interaction.channel_id.get().to_string()) {
                    component_reply_panel(ctx, interaction, ui::warn("Aukcje niedostępne na tym kanale").footer(), true).await;
                    return;
                }
                let result = if draft.source_type == "item" {
                    prog::create_auction_item(&guild, &user, &draft.source_id, draft.quantity, draft.start, draft.reserve, draft.buy_now, draft.duration_minutes, now)
                } else {
                    match draft.source_id.parse::<i64>() {
                        Ok(char_id) => prog::create_auction_character(&guild, &user, char_id, draft.start, draft.reserve, draft.buy_now, draft.duration_minutes, now),
                        Err(_) => Err("Nieprawidłowe ID postaci.".into()),
                    }
                };
                match result {
                    Ok(view) => {
                        let eco_settings = eco::get_settings(&guild);
                        let panel = ui::success("Aukcja opublikowana").text(format!("Wystawiono **{}** za **{}** na **{} min**.\nID aukcji: `{}` • kończy się <t:{}:R>", view.item_name, eco_settings.format_money(view.starting_price), draft.duration_minutes, view.id, view.ends_at)).buttons(vec![ui::button(format!("{PREFIX}auc_view:{}", view.id), "Zobacz aukcję", ButtonStyle::Primary), ui::button(format!("{PREFIX}auc_tab:mine:newest"), "Moje aukcje", ButtonStyle::Secondary)]).footer();
                        component_update_panel(ctx, interaction, panel).await;
                    }
                    Err(err) => component_update_panel(ctx, interaction, auction_panel(&guild, &user, "all", "newest", Some(&format!("Nie udało się utworzyć aukcji: {err}")))).await,
                }
                return;
            }
            if let Some(auction_id) = rest.strip_prefix("auc_view:") {
                component_update_panel(ctx, interaction, auction_detail_panel(&guild, &user, auction_id, None)).await;
                return;
            }
            if let Some(auction_id) = rest.strip_prefix("auc_bid:") {
                let reserve = CreateInputText::new(InputTextStyle::Short, "amount").placeholder("Kwota oferty").required(true).max_length(18);
                let auto = CreateInputText::new(InputTextStyle::Short, "auto_max").placeholder("Maksymalna kwota auto-licytacji (0 = wyłącz)").required(false).max_length(18).value("0");
                let modal = CreateModal::new(format!("{PREFIX}modal:bid:{auction_id}"), "Złożenie oferty").components(vec![CreateModalComponent::Label(CreateLabel::input_text("Kwota oferty", reserve)), CreateModalComponent::Label(CreateLabel::input_text("Maksymalna kwota automatycznej licytacji", auto))]);
                let _ = interaction.create_response(&ctx.http, CreateInteractionResponse::Modal(modal)).await;
                return;
            }
            if let Some(auction_id) = rest.strip_prefix("auc_buy_ask:") {
                let details = prog::auction_details(auction_id);
                let Some(view) = auction_view_from_details(&details) else { component_reply_panel(ctx, interaction, ui::warn("Nie znaleziono aukcji").footer(), true).await; return; };
                if view.seller_id == user { component_reply_panel(ctx, interaction, ui::warn("Nie możesz kupić własnej aukcji").footer(), true).await; return; }
                let eco_settings = eco::get_settings(&guild);
                let panel = ui::warn("Potwierdź kupno").text(format!("Czy na pewno chcesz kupić **{}** za **{}** (Kup teraz)? Operacja jest nieodwracalna.", view.item_name, eco_settings.format_money(view.buy_now))).buttons(vec![
                    ui::button(format!("{PREFIX}auc_buy_do:{auction_id}"), "Potwierdź zakup", ButtonStyle::Success),
                    ui::button(format!("{PREFIX}auc_view:{auction_id}"), "Anuluj", ButtonStyle::Secondary),
                ]).footer();
                component_reply_panel(ctx, interaction, panel, true).await;
                return;
            }
            if let Some(auction_id) = rest.strip_prefix("auc_buy_do:") {
                component_defer(ctx, interaction).await;
                match prog::buy_now(auction_id, &user, now) {
                    Ok((seller, price, seller_amount)) => {
                        let eco_settings = eco::get_settings(&guild);
                        let panel = ui::success("Zakup zakończony").text(format!("Kupiono przedmiot z aukcji za **{}**. Sprzedawca <@{seller}> otrzymał **{}** (prowizja **{}**).", eco_settings.format_money(price), eco_settings.format_money(seller_amount), eco_settings.format_money(price - seller_amount))).footer();
                        component_update_panel(ctx, interaction, panel).await;
                    }
                    Err(err) => component_update_panel(ctx, interaction, auction_panel(&guild, &user, "all", "newest", Some(&format!("Zakup nie powiódł się: {err}")))).await,
                }
                return;
            }
            if let Some(auction_id) = rest.strip_prefix("auc_watch:") {
                let watching = prog::watch_auction(&guild, &user, auction_id, now);
                component_update_panel(ctx, interaction, auction_detail_panel(&guild, &user, auction_id, Some(if watching { "Dodano aukcję do obserwowanych." } else { "Usunięto aukcję z obserwowanych." }))).await;
                return;
            }
            if let Some(auction_id) = rest.strip_prefix("auc_cancel:") {
                match prog::cancel_auction(auction_id, &user, false, "Anulowanie przez sprzedającego", now) {
                    Ok(()) => component_update_panel(ctx, interaction, auction_panel(&guild, &user, "mine", "newest", Some("Aukcja została anulowana."))).await,
                    Err(err) => component_reply_panel(ctx, interaction, ui::warn("Nie udało się anulować aukcji").text(err).footer(), true).await,
                }
                return;
            }

            if rest == "quest_back" {
                component_update_panel(ctx, interaction, quest_panel(&guild, &user, None)).await;
                return;
            }
            if rest == "quest_history" {
                component_update_panel(ctx, interaction, quest_history_panel(&guild, &user)).await;
                return;
            }
            if let Some(assignment_id) = rest.strip_prefix("quest_claim:") {
                let result = prog::claim_quest(&guild, &user, assignment_id, now);
                let panel = match result { Ok(msg) => quest_panel(&guild, &user, Some(&msg)), Err(err) => quest_panel(&guild, &user, Some(&format!("Nie udało się odebrać nagrody: {err}"))) };
                component_update_panel(ctx, interaction, panel).await;
                return;
            }
            if rest == "quest_claim_all" {
                let data = prog::quest_panel_data(&guild, &user, now);
                let assignments = data.get("assignments").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
                let mut messages = Vec::new();
                for a in assignments {
                    if a.get("status").and_then(serde_json::Value::as_str) == Some("completed") {
                        if let Some(id) = a.get("id").and_then(serde_json::Value::as_str) {
                            match prog::claim_quest(&guild, &user, id, now) {
                                Ok(msg) => messages.push(msg),
                                Err(err) => messages.push(format!("Błąd: {err}")),
                            }
                        }
                    }
                }
                let notice = if messages.is_empty() { "Brak zadań do odebrania.".to_string() } else { messages.join(" | ") };
                component_update_panel(ctx, interaction, quest_panel(&guild, &user, Some(&notice))).await;
                return;
            }
            component_defer(ctx, interaction).await;
        })
    }
}
inventory::submit! { ButtonRegistration { key: PREFIX, create: || Box::new(ProgressionButton) } }

fn auction_view_from_details(details: &serde_json::Value) -> Option<prog::AuctionView> {
    serde_json::from_value(details.clone()).ok()
}

struct ProgressionSelect;
impl SelectHandler for ProgressionSelect {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str().to_string();
            let selected = match &interaction.data.kind {
                ComponentInteractionDataKind::StringSelect { values } => values.first().cloned().unwrap_or_default(),
                _ => return,
            };
            let Some(guild_id) = interaction.guild_id else { return };
            let guild = guild_id.get().to_string();
            let user = interaction.user.id.get().to_string();
            let now = prog::now();
            if id == "prog:inv_pick" {
                component_update_panel(ctx, interaction, inventory_panel(&guild, &user, Some(&selected), "all", "", "rarity", 0, None)).await;
            } else if id == "prog:auc_pick" {
                component_update_panel(ctx, interaction, auction_detail_panel(&guild, &user, &selected, None)).await;
            } else if id.starts_with("prog:auc_dur:") {
                let token = id.trim_start_matches("prog:auc_dur:");
                let Some(minutes) = selected.strip_suffix('h').and_then(|h| h.parse::<i64>().ok()).map(|h| h * 60) else { return; };
                let settings = prog::auction_settings(&guild);
                if minutes < settings.min_duration_minutes || minutes > settings.max_duration_minutes {
                    component_reply_panel(ctx, interaction, ui::warn("Nieprawidłowy czas trwania").footer(), true).await;
                    return;
                }
                let updated = pending().lock().ok().and_then(|mut map| map.get_mut(token).map(|p| { p.duration_minutes = minutes; p.clone() }));
                let Some(draft) = updated else { component_reply_panel(ctx, interaction, ui::warn("Sesja wygasła").footer(), true).await; return; };
                component_update_panel(ctx, interaction, auction_summary_panel(&guild, token, &draft)).await;
            } else if id == "prog:quest_reroll_pick" {
                let result = prog::reroll_quest(&guild, &user, &selected, now);
                let panel = match result { Ok(msg) => quest_panel(&guild, &user, Some(&msg)), Err(err) => quest_panel(&guild, &user, Some(&format!("Nie udało się wymienić: {err}"))) };
                component_update_panel(ctx, interaction, panel).await;
            } else if id == "prog:quest_detail_pick" {
                component_update_panel(ctx, interaction, quest_detail_panel(&guild, &user, &selected)).await;
            }
        })
    }
}
inventory::submit! { SelectRegistration { key: PREFIX, create: || Box::new(ProgressionSelect) } }

fn auction_summary_panel(guild: &str, token: &str, draft: &PendingAuction) -> ui::Panel {
    let settings = prog::auction_settings(guild);
    let eco_settings = eco::get_settings(guild);
    let fee = ((draft.start as f64) * settings.fee_percent / 100.0).floor() as i64;
    let mut options = Vec::new();
    for hours in [1i64, 6, 12, 24, 48, 72, 168] {
        let minutes = hours * 60;
        if minutes >= settings.min_duration_minutes && minutes <= settings.max_duration_minutes {
            options.push(CreateSelectMenuOption::new(format!("{hours} h"), format!("{hours}h")));
        }
    }
    let mut panel = ui::brand("Podsumowanie aukcji").text("## `🧾`〡Potwierdź wystawienie aukcji")
        .field("`📦`〡Przedmiot", format!("{} `{}` • ilość: **{}**", if draft.source_type == "character" { "Postać anime" } else { "Przedmiot" }, draft.source_id, draft.quantity))
        .field("`💰`〡Ceny", format!("Startowa: **{}** • minimalna: **{}** • Kup teraz: **{}**\n-# Szacowana prowizja od ceny startowej: {} ({}%). Sprzedający otrzyma resztę po zakończeniu sprzedaży.", eco_settings.format_money(draft.start), if draft.reserve > 0 { eco_settings.format_money(draft.reserve) } else { "brak".into() }, if draft.buy_now > 0 { eco_settings.format_money(draft.buy_now) } else { "brak".into() }, eco_settings.format_money(fee), settings.fee_percent))
        .field("`⏰`〡Czas trwania", format!("**{} min** ({} h) • anti-sniping: {} s", draft.duration_minutes, draft.duration_minutes / 60, if settings.anti_sniping { settings.anti_sniping_seconds.to_string() } else { "wyłączony".into() }))
        .small(format!("Opłata za wystawienie: {} monet. Przedmiot zostanie zarezerwowany do zakończenia aukcji.", settings.listing_fee));
    if !options.is_empty() {
        let menu = CreateSelectMenu::new(format!("{PREFIX}auc_dur:{token}"), CreateSelectMenuKind::String { options: options.into() }).placeholder("Zmień czas trwania aukcji");
        panel = panel.row(CreateActionRow::select_menu(menu));
    }
    panel.buttons(vec![
        ui::button(format!("{PREFIX}auc_create_confirm:{token}"), "Potwierdź i wystaw", ButtonStyle::Success),
        ui::button(format!("{PREFIX}auc_create_cancel:{token}"), "Anuluj", ButtonStyle::Danger),
    ]).footer()
}

struct ProgressionModal;
impl ModalHandler for ProgressionModal {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ModalInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str().to_string();
            let Some(rest) = id.strip_prefix("prog:modal:") else { return };
            let Some(guild_id) = interaction.guild_id else { return };
            let guild = guild_id.get().to_string();
            let user = interaction.user.id.get().to_string();
            let now = prog::now();
            if rest == "search" {
                let query = modal_value(interaction, "query");
                modal_reply_panel(ctx, interaction, inventory_panel(&guild, &user, None, "all", &query, "rarity", 0, Some(&format!("Wyniki wyszukiwania: {}", if query.is_empty() { "wszystkie" } else { &query }))), true).await;
                return;
            }
            if let Some(item_id) = rest.strip_prefix("use:") {
                let qty = parse_i64(&modal_value(interaction, "quantity"), 1).clamp(1, 100);
                let result = prog::use_item(&guild, &user, item_id, qty, now);
                let panel = match result { Ok(msg) => inventory_panel(&guild, &user, None, "all", "", "rarity", 0, Some(&msg)), Err(err) => inventory_panel(&guild, &user, Some(item_id), "all", "", "rarity", 0, Some(&format!("Błąd: {err}"))) };
                modal_reply_panel(ctx, interaction, panel, true).await;
                return;
            }
            if let Some(item_id) = rest.strip_prefix("transfer:") {
                let raw_target = modal_value(interaction, "target");
                let target: String = raw_target.chars().filter(|c| c.is_ascii_digit()).collect();
                let qty = parse_i64(&modal_value(interaction, "quantity"), 1).clamp(1, 100);
                if target.is_empty() || target == user || target == ctx.cache.current_user().id.to_string() {
                    modal_reply_panel(ctx, interaction, ui::warn("Nieprawidłowy odbiorca").footer(), true).await;
                    return;
                }
                let result = prog::transfer_item(&guild, &user, &target, item_id, qty, now);
                let panel = match result { Ok(msg) => inventory_panel(&guild, &user, None, "all", "", "rarity", 0, Some(&msg)), Err(err) => inventory_panel(&guild, &user, Some(item_id), "all", "", "rarity", 0, Some(&format!("Błąd: {err}"))) };
                modal_reply_panel(ctx, interaction, panel, true).await;
                return;
            }
            if let Some(item_id) = rest.strip_prefix("sell:") {
                let qty = parse_i64(&modal_value(interaction, "quantity"), 1).clamp(1, 100);
                let result = prog::sell_item(&guild, &user, item_id, qty, now);
                let panel = match result { Ok((name, price)) => inventory_panel(&guild, &user, None, "all", "", "rarity", 0, Some(&format!("Sprzedano **{name}** x{qty} za **{price}** monet."))), Err(err) => inventory_panel(&guild, &user, Some(item_id), "all", "", "rarity", 0, Some(&format!("Błąd: {err}"))) };
                modal_reply_panel(ctx, interaction, panel, true).await;
                return;
            }
            if rest == "auc_item" || rest.starts_with("auc_item_id:") {
                let item_id = if let Some(item_id) = rest.strip_prefix("auc_item_id:") { item_id.to_string() } else { modal_value(interaction, "item") };
                let has_id_field = !rest.starts_with("auc_item_id:");
                let quantity = if has_id_field { parse_i64(&modal_value(interaction, "quantity"), 1) } else { parse_i64(&modal_value(interaction, "quantity"), 1) };
                let start = parse_i64(&modal_value(interaction, "starting"), 0);
                let reserve = parse_i64(&modal_value(interaction, "reserve"), 0);
                let buy_now = parse_i64(&modal_value(interaction, "buy_now"), 0);
                let Some(def) = prog::definition(&guild, &item_id) else { modal_reply_panel(ctx, interaction, ui::warn("Nie znaleziono przedmiotu").text("Sprawdź ID przedmiotu w ekwipunku.").footer(), true).await; return; };
                let draft = PendingAuction { guild: guild.clone(), user: user.clone(), source_type: "item".into(), source_id: def.id.clone(), quantity: quantity.clamp(1, 1_000_000), start, reserve: reserve.max(0), buy_now: buy_now.max(0), duration_minutes: 1440, created_at: now };
                let token = short_token();
                if let Ok(mut map) = pending().lock() { map.retain(|_, p| now - p.created_at < 900); map.insert(token.clone(), draft.clone()); }
                modal_reply_panel(ctx, interaction, auction_summary_panel(&guild, &token, &draft), true).await;
                return;
            }
            if rest == "auc_char" {
                let character = modal_value(interaction, "character");
                let start = parse_i64(&modal_value(interaction, "starting"), 0);
                let reserve = parse_i64(&modal_value(interaction, "reserve"), 0);
                let buy_now = parse_i64(&modal_value(interaction, "buy_now"), 0);
                let Ok(char_id) = character.parse::<i64>() else { modal_reply_panel(ctx, interaction, ui::warn("Podaj numeryczne ID postaci").footer(), true).await; return; };
                let Some(ch) = crate::storage::collection::get_character(char_id) else { modal_reply_panel(ctx, interaction, ui::warn("Nie znaleziono postaci").footer(), true).await; return; };
                let draft = PendingAuction { guild: guild.clone(), user: user.clone(), source_type: "character".into(), source_id: char_id.to_string(), quantity: 1, start, reserve: reserve.max(0), buy_now: buy_now.max(0), duration_minutes: 1440, created_at: now };
                let token = short_token();
                if let Ok(mut map) = pending().lock() { map.retain(|_, p| now - p.created_at < 900); map.insert(token.clone(), draft.clone()); }
                let _ = ch;
                modal_reply_panel(ctx, interaction, auction_summary_panel(&guild, &token, &draft), true).await;
                return;
            }
            if let Some(auction_id) = rest.strip_prefix("bid:") {
                let amount = parse_i64(&modal_value(interaction, "amount"), 0);
                let auto_max = parse_i64(&modal_value(interaction, "auto_max"), 0);
                match prog::place_bid(auction_id, &user, amount, auto_max, now) {
                    prog::BidOutcome::Placed { price, leader, auto_countered } => {
                        let eco_settings = eco::get_settings(&guild);
                        let panel = ui::success("Oferta złożona").text(format!("Aktualna cena: **{}** • prowadzący: <@{leader}>{}", eco_settings.format_money(price), if auto_countered { " • automatyczna licytacja przebiła ofertę" } else { "" })).buttons(vec![ui::button(format!("{PREFIX}auc_view:{auction_id}"), "Zobacz aukcję", ButtonStyle::Secondary)]).footer();
                        modal_reply_panel(ctx, interaction, panel, true).await;
                    }
                    prog::BidOutcome::BoughtNow { price } => modal_reply_panel(ctx, interaction, ui::success("Kupiono").text(format!("Zakupiono za **{}**.", eco::get_settings(&guild).format_money(price))).footer(), true).await,
                    prog::BidOutcome::Error(err) => modal_reply_panel(ctx, interaction, ui::warn("Oferta odrzucona").text(err).footer(), true).await,
                }
                return;
            }
            modal_reply_panel(ctx, interaction, ui::warn("Nieznana operacja").footer(), true).await;
        })
    }
}
inventory::submit! { ModalRegistration { key: PREFIX, create: || Box::new(ProgressionModal) } }

#[allow(dead_code)]
fn _unused(_: Permissions, _: isize, _: CreateActionRow<'static>) {
    let _ = is_admin;
}
