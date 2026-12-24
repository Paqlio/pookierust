use serenity::all::{
    ButtonStyle, CommandInteraction, CommandOptionType, ComponentInteraction,
    ComponentInteractionDataKind, Context, CreateActionRow, CreateCommand, CreateCommandOption,
    CreateComponent, CreateInputText, CreateInteractionResponse, CreateLabel, CreateModal,
    CreateModalComponent, CreateSelectMenu, CreateSelectMenuKind, CreateSelectMenuOption,
    InputTextStyle, LabelComponent, ModalComponent, ModalInteraction, Permissions, UserId,
};

use crate::core::{
    AutocompleteRegistration, BoxFuture, ButtonHandler, ButtonRegistration, CommandRegistration,
    ModalHandler, ModalRegistration, SelectHandler, SelectRegistration, SlashCommand,
};
use crate::storage::economy as eco;
use crate::storage::economy::EconomyError;
use crate::ui;
use crate::utils::interaction::{
    actor_id, component_defer, component_reply_panel, component_update_panel, is_admin,
    modal_reply_panel, reply_panel, string_option, user_option,
};

const PREFIX: &str = "eco:";
const ADMIN_PREFIX: &str = "ecoadmin:";

fn error_message(guild: &str, err: &EconomyError) -> String {
    match err {
        EconomyError::InsufficientFunds { balance, required } => {
            let settings = eco::get_settings(guild);
            format!("Brakuje środków: masz {}, potrzeba {} (brakuje {}).", settings.format_money(*balance), settings.format_money(*required), settings.format_money((required - balance).max(0)))
        }
        other => other.to_string(),
    }
}

async fn wallet_panel(guild: &str, target: u64, viewer: u64) -> ui::Panel {
    let settings = eco::get_settings(guild);
    let wallet = eco::get_wallet(guild, &target.to_string()).unwrap_or(eco::Wallet {
        guild_id: guild.to_string(), user_id: target.to_string(), cash: 0, bank: 0, reserved: 0, net_worth: 0, total_earned: 0, total_spent: 0, frozen: false,
    });
    let daily = eco::get_daily_status(guild, &target.to_string());
    let mut panel = ui::brand("Portfel")
        .text(format!(
            "## {} {}\n{}",
            settings.currency_emoji,
            if viewer == target { "Twój portfel".to_string() } else { format!("Portfel <@{target}>") },
            if wallet.frozen { "`🧊`〡**Konto zamrożone** — operacje są zablokowane." } else { "-# Wszystkie wartości są wirtualną walutą serwera." }
        ))
        .field("`💰`〡Gotówka", settings.format_money(wallet.cash))
        .field("`🏦`〡Bank", format!("{}\n-# {}", settings.format_money(wallet.bank), if settings.bank_enabled { "bank włączony" } else { "bank wyłączony" }))
        .field("`🔒`〡Zarezerwowane", settings.format_money(wallet.reserved))
        .field("`📈`〡Majątek łączny", settings.format_money(wallet.net_worth))
        .field("`📥`〡Łącznie zarobione", format!("{}\n-# Łącznie wydane: {}", settings.format_money(wallet.total_earned), settings.format_money(wallet.total_spent)))
        .field("`🔥`〡Seria dzienna", if daily.1 > 0 { format!("dzień **{}** • ostatnio {}", daily.1.min(7), daily.0) } else { "brak".to_string() });
    let mut buttons = Vec::new();
    if viewer == target {
        buttons.push(ui::button(format!("{PREFIX}deposit"), "Wpłać do banku", ButtonStyle::Primary));
        buttons.push(ui::button(format!("{PREFIX}withdraw"), "Wypłać z banku", ButtonStyle::Secondary));
        buttons.push(ui::button(format!("{PREFIX}history"), "Historia transakcji", ButtonStyle::Secondary));
    }
    if !buttons.is_empty() {
        panel = panel.buttons(buttons);
    }
    panel.footer()
}

struct PortfelCommand;

impl SlashCommand for PortfelCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("portfel")
            .description("Pokaż portfel, bank, majątek i historię transakcji")
            .add_option(CreateCommandOption::new(CommandOptionType::User, "uzytkownik", "Czyj portfel pokazać (domyślnie Ty)"))
    }
    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else { return };
            let guild = guild_id.get().to_string();
            let target = user_option(command, "uzytkownik").map(|u| u.id.get()).unwrap_or_else(|| actor_id(command).get());
            let viewer = actor_id(command).get();
            let panel = wallet_panel(&guild, target, viewer).await;
            reply_panel(ctx, command, panel, true).await;
        })
    }
}
inventory::submit! { CommandRegistration { create: || Box::new(PortfelCommand) } }

fn history_panel(guild: &str, user: &str) -> ui::Panel {
    let settings = eco::get_settings(guild);
    let rows = eco::get_transactions(guild, user, 10);
    let mut panel = ui::brand("Historia transakcji").text(format!("`📜`〡Ostatnie {} operacji • {}", rows.len(), settings.currency_name_plural));
    if rows.is_empty() {
        panel = panel.text("Brak transakcji.");
    }
    for row in rows {
        let sign = if row.amount >= 0 { "+" } else { "" };
        panel = panel.field(
            format!("`{}`〡{}", row.kind, row.created_at),
            format!(
                "{} {} • {} • moduł: `{}` • po: {}\n-# <t:{}:F>{}",
                sign,
                settings.format_money(row.amount.abs()),
                row.reason,
                row.module,
                settings.format_money(row.balance_after),
                row.created_at,
                row.counterparty_id.as_ref().map(|id| format!(" • kontrahent: <@{id}>")).unwrap_or_default()
            ),
        );
    }
    panel.footer()
}

struct DailyCommand;
impl SlashCommand for DailyCommand {
    fn build(&self) -> CreateCommand<'static> { CreateCommand::new("daily").description("Odbierz dzienną nagrodę i utrzymaj serię") }
    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else { return };
            let guild = guild_id.get().to_string();
            let settings = eco::get_settings(&guild);
            let user = actor_id(command).get().to_string();
            match eco::claim_daily(&guild, &user, eco::now_epoch()) {
                Ok((reward, streak, bonus)) => {
                    let next = settings.daily_rewards.get(((streak).min(settings.daily_rewards.len() as i64)) as usize).copied().unwrap_or(reward);
                    let panel = ui::success("Nagroda dzienna odebrana")
                        .field("`💰`〡Nagroda", settings.format_money(reward))
                        .field("`🔥`〡Seria", format!("dzień **{streak}**{}", if bonus { " • maksymalny bonus" } else { "" }))
                        .field("`📅`〡Jutro", format!("kolejna nagroda: **{}**", settings.format_money(next)))
                        .small("Seria utrzymuje się przy codziennym odbiorze w strefie Europe/Warsaw.")
                        .footer();
                    reply_panel(ctx, command, panel, false).await;
                }
                Err(err) => reply_panel(ctx, command, ui::warn("Nagroda dzienna").text(error_message(&guild, &err)).footer(), true).await,
            }
        })
    }
}
inventory::submit! { CommandRegistration { create: || Box::new(DailyCommand) } }

struct SklepCommand;
impl SlashCommand for SklepCommand {
    fn build(&self) -> CreateCommand<'static> { CreateCommand::new("sklep").description("Przeglądaj sklep ekonomii") }
    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else { return };
            let guild = guild_id.get().to_string();
            let settings = eco::get_settings(&guild);
            let products = eco::products_list();
            let mut panel = ui::brand("Sklep").text(format!("`🛒`〡Wirtualny sklep • waluta: {} ({})", settings.currency_name_plural, settings.currency_symbol));
            let active: Vec<_> = products.into_iter().filter(|p| p.5).collect();
            if active.is_empty() {
                panel = panel.text("Brak produktów w sklepie. Postacie anime zdobywasz przez `/losuj` i kupujesz z oferty losowania.");
            }
            for (id, kind, name, price, rarity, _, _) in active.into_iter().take(10) {
                panel = panel.field(format!("`🏷️`〡{name}"), format!("typ: `{kind}` • cena: **{}** • rzadkość: {rarity}\n-# ID: `{id}`", settings.format_money(price)));
            }
            panel = panel.small("Fundament sklepu obsługuje rozszerzalne typy produktów; na ten moment aktywna integracja to postacie anime.");
            reply_panel(ctx, command, panel.footer(), true).await;
        })
    }
}
inventory::submit! { CommandRegistration { create: || Box::new(SklepCommand) } }

fn market_panel(guild: &str, search: &str, rarity: &str, page: usize) -> ui::Panel {
    let settings = eco::get_settings(guild);
    let listings = eco::market_listings(guild, search, rarity, 0, page, 8);
    let mut panel = ui::brand("Rynek postaci").text(format!(
        "`🏪`〡Aktywne oferty: **{}** • prowizja: **{}%**\n-# Wystaw: `/rynek akcja:wystaw postac:<nazwa> cena:<kwota>` • Anuluj: `/rynek akcja:anuluj oferta:<id>`",
        listings.len(), settings.marketplace_fee_percent
    ));
    if listings.is_empty() {
        panel = panel.text("Brak ofert spełniających kryteria.");
    } else {
        let options: Vec<CreateSelectMenuOption> = listings.iter().map(|l| {
            CreateSelectMenuOption::new(format!("{} • {}", l.name, settings.format_money(l.price)), l.id.clone()).description(format!("{} • sprzedawca: {}", l.rarity, l.seller_id))
        }).collect();
        for listing in &listings {
            panel = panel.field(
                format!("`🏷️`〡{}", listing.name),
                format!("{} • {} • sprzedawca <@{}>\n-# ID oferty: `{}` • wygasa? nie — aktywne", listing.rarity, settings.format_money(listing.price), listing.seller_id, listing.id),
            );
        }
        let menu = CreateSelectMenu::new("eco:market_pick", CreateSelectMenuKind::String { options: options.into() }).placeholder("Wybierz ofertę do kupienia");
        panel = panel.row(CreateActionRow::select_menu(menu));
    }
    panel.footer()
}

struct RynekCommand;
impl SlashCommand for RynekCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("rynek")
            .description("Rynek postaci: przeglądaj, wystawiaj, kupuj i anuluj oferty")
            .add_option(CreateCommandOption::new(CommandOptionType::String, "akcja", "Operacja na rynku")
                .add_string_choice("Przeglądaj oferty", "przegladaj")
                .add_string_choice("Wystaw postać", "wystaw")
                .add_string_choice("Anuluj ofertę", "anuluj")
                .add_string_choice("Kup ofertę", "kup"))
            .add_option(CreateCommandOption::new(CommandOptionType::String, "postac", "Nazwa posiadanej postaci (do wystawienia)").set_autocomplete(true))
            .add_option(CreateCommandOption::new(CommandOptionType::Integer, "cena", "Cena wystawienia").min_int_value(1))
            .add_option(CreateCommandOption::new(CommandOptionType::String, "oferta", "ID oferty rynku"))
            .add_option(CreateCommandOption::new(CommandOptionType::String, "szukaj", "Szukaj po nazwie lub serii"))
            .add_option(CreateCommandOption::new(CommandOptionType::String, "rzadkosc", "Filtr rzadkości")
                .add_string_choice("Common", "common").add_string_choice("Uncommon", "uncommon").add_string_choice("Rare", "rare").add_string_choice("Epic", "epic").add_string_choice("Legendary", "legendary"))
    }
    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else { return };
            let guild = guild_id.get().to_string();
            let user = actor_id(command).get();
            let settings = eco::get_settings(&guild);
            let action = string_option(command, "akcja").unwrap_or_else(|| "przegladaj".into());
            let search = string_option(command, "szukaj").unwrap_or_default();
            let rarity = string_option(command, "rzadkosc").unwrap_or_default();
            match action.as_str() {
                "wystaw" => {
                    if !settings.marketplace_enabled { reply_panel(ctx, command, ui::warn("Rynek wyłączony").footer(), true).await; return; }
                    let Some(price) = crate::utils::interaction::integer_option(command, "cena").filter(|p| *p > 0) else { reply_panel(ctx, command, ui::warn("Podaj cenę większą od zera").footer(), true).await; return; };
                    let term = string_option(command, "postac").unwrap_or_default();
                    let (entries, _) = crate::storage::collection::collection_entries(&guild, &user.to_string(), "value", &term);
                    let Some(entry) = entries.into_iter().find(|e| e.character.name.eq_ignore_ascii_case(term.trim())) else { reply_panel(ctx, command, ui::warn("Nie posiadasz takiej postaci").text("Użyj autocomplete i wybierz posiadaną postać.").footer(), true).await; return; };
                    match eco::market_list(&guild, &user.to_string(), entry.character.character_id, price, eco::now_epoch()) {
                        Ok(listing) => reply_panel(ctx, command, ui::success("Postać wystawiona").text(format!("**{}** za **{}** na rynku.

ID oferty: `{}`", listing.name, settings.format_money(listing.price), listing.id)).footer(), true).await,
                        Err(err) => reply_panel(ctx, command, ui::error("Nie udało się wystawić").text(error_message(&guild, &err)).footer(), true).await,
                    }
                }
                "anuluj" => {
                    let Some(offer) = string_option(command, "oferta") else { reply_panel(ctx, command, ui::warn("Podaj ID oferty").footer(), true).await; return; };
                    match eco::market_cancel(&guild, &user.to_string(), &offer) {
                        Ok(()) => reply_panel(ctx, command, ui::success("Oferta anulowana").footer(), true).await,
                        Err(err) => reply_panel(ctx, command, ui::error("Nie udało się anulować").text(error_message(&guild, &err)).footer(), true).await,
                    }
                }
                "kup" => {
                    let Some(offer) = string_option(command, "oferta") else { reply_panel(ctx, command, ui::warn("Podaj ID oferty").footer(), true).await; return; };
                    match eco::market_buy(&guild, &user.to_string(), &offer, eco::now_epoch()) {
                        Ok((seller, price, seller_amount)) => reply_panel(ctx, command, ui::success("Zakup zakończony").text(format!("Kupiono postać za **{}**. Sprzedawca <@{seller}> otrzymał **{}** (prowizja **{}**).", settings.format_money(price), settings.format_money(seller_amount), settings.format_money(price - seller_amount))).footer(), true).await,
                        Err(err) => reply_panel(ctx, command, ui::error("Zakup nie powiódł się").text(error_message(&guild, &err)).footer(), true).await,
                    }
                }
                _ => reply_panel(ctx, command, market_panel(&guild, &search, &rarity, 0), true).await,
            }
        })
    }
}
inventory::submit! { CommandRegistration { create: || Box::new(RynekCommand) } }

struct EkwipunekCommand;
impl SlashCommand for EkwipunekCommand {
    fn build(&self) -> CreateCommand<'static> { CreateCommand::new("ekwipunek").description("Pokaż swój ekwipunek przedmiotów") }
    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else { return };
            let guild = guild_id.get().to_string();
            let user = actor_id(command).get().to_string();
            let items = eco::inventory_items(&guild, &user);
            let mut panel = ui::brand("Ekwipunek").text("`🎒`〡Przedmioty z przyszłych sklepów i nagród pojawią się tutaj.");
            if items.is_empty() { panel = panel.text("Ekwipunek jest pusty."); }
            for (product, kind, quantity, expires, equipped) in items {
                panel = panel.field(format!("`📦`〡{product}"), format!("typ: `{kind}` • ilość: **{quantity}**{}", if expires > 0 { format!(" • wygasa <t:{expires}:R>") } else { String::new() }) + if equipped { " • założone" } else { "" });
            }
            reply_panel(ctx, command, panel.footer(), true).await;
        })
    }
}
inventory::submit! { CommandRegistration { create: || Box::new(EkwipunekCommand) } }

struct PrzelewCommand;
impl SlashCommand for PrzelewCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("przelew")
            .description("Przelej monety innemu użytkownikowi")
            .add_option(CreateCommandOption::new(CommandOptionType::User, "osoba", "Odbiorca przelewu").required(true))
            .add_option(CreateCommandOption::new(CommandOptionType::Integer, "kwota", "Kwota przelewu").required(true).min_int_value(1))
            .add_option(CreateCommandOption::new(CommandOptionType::String, "powod", "Powód przelewu"))
    }
    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else { return };
            let guild = guild_id.get().to_string();
            let from = actor_id(command).get();
            let Some(target) = user_option(command, "osoba") else { return };
            let to = target.id;
            if to.get() == from || to.get().to_string() == ctx.cache.current_user().id.to_string() {
                reply_panel(ctx, command, ui::warn("Nieprawidłowy odbiorca").footer(), true).await;
                return;
            }
            let Some(amount) = crate::utils::interaction::integer_option(command, "kwota") else { return };
            let reason = string_option(command, "powod").unwrap_or_default();
            let settings = eco::get_settings(&guild);
            let account_age = (eco::now_epoch() - UserId::new(from).created_at().unix_timestamp()).max(0) / 86400;
            if account_age < settings.transfer_min_account_age_days {
                reply_panel(ctx, command, ui::warn("Konto zbyt młode").text(format!("Przelewy są dostępne od {} dni wieku konta.", settings.transfer_min_account_age_days)).footer(), true).await;
                return;
            }
            if let Some(member) = command.member.as_ref() {
                let guild_age = member.joined_at.map(|t| (eco::now_epoch() - t.unix_timestamp()).max(0) / 86400).unwrap_or(0);
                if guild_age < settings.transfer_min_guild_age_days {
                    reply_panel(ctx, command, ui::warn("Zbyt krótki staż na serwerze").text(format!("Przelewy są dostępne po {} dniach na serwerze.", settings.transfer_min_guild_age_days)).footer(), true).await;
                    return;
                }
                if member.user.bot() {
                    reply_panel(ctx, command, ui::warn("Boty nie mogą otrzymywać przelewów").footer(), true).await;
                    return;
                }
            }
            match eco::transfer(&guild, &from.to_string(), &to.to_string(), amount, "economy", if reason.trim().is_empty() { "Przelew" } else { reason.trim() }, &format!("transfer:{}:{}:{}", from, to.get(), uuid::Uuid::new_v4().simple())) {
                Ok(row) => {
                    let panel = ui::success("Przelew wykonany").text(format!("<@{from}> przelał(a) **{}** dla <@{to}>.

Saldo po operacji: **{}**", settings.format_money(row.amount.abs()), settings.format_money(row.balance_after))).footer();
                    reply_panel(ctx, command, panel, false).await;
                }
                Err(err) => reply_panel(ctx, command, ui::error("Przelew nie powiódł się").text(error_message(&guild, &err)).footer(), true).await,
            }
        })
    }
}
inventory::submit! { CommandRegistration { create: || Box::new(PrzelewCommand) } }

fn admin_panel(guild: &str) -> ui::Panel {
    let data = eco::dashboard_data(guild);
    let s = data.get("stats").cloned().unwrap_or(serde_json::Value::Null);
    let n = |k: &str| s.get(k).and_then(serde_json::Value::as_i64).unwrap_or(0);
    let settings = eco::get_settings(guild);
    ui::brand("Ekonomia-admin")
        .text("## `🛠️`〡Administracja ekonomią\nOperacje administracyjne wymagają podania powodu i są zapisywane w audycie.")
        .field("`📊`〡Przegląd", format!("podaż **{}** • konta **{}** • transakcje **{}**\n-# wygenerowano dziś **{}** • usunięto dziś **{}** • rynek **{}**", settings.format_money(n("totalSupply")), n("activeAccounts"), n("transactionCount"), settings.format_money(n("generatedToday")), settings.format_money(n("removedToday")), settings.format_money(n("marketValue"))))
        .buttons(vec![
            ui::button(format!("{ADMIN_PREFIX}export"), "Eksport JSON", ButtonStyle::Secondary),
            ui::button(format!("{ADMIN_PREFIX}audit"), "Historia audytu", ButtonStyle::Secondary),
            ui::button(format!("{ADMIN_PREFIX}cancel"), "Anuluj oferty rynku", ButtonStyle::Danger),
            ui::button(format!("{ADMIN_PREFIX}modal:grant"), "Przyznaj monety", ButtonStyle::Primary),
            ui::button(format!("{ADMIN_PREFIX}modal:remove"), "Odbierz monety", ButtonStyle::Danger),
            ui::button(format!("{ADMIN_PREFIX}modal:freeze"), "Zamroź / odmroź", ButtonStyle::Secondary),
            ui::button(format!("{ADMIN_PREFIX}modal:reset"), "Reset limitów", ButtonStyle::Secondary),
        ])
        .footer()
}

struct EkonomiaAdminCommand;
impl SlashCommand for EkonomiaAdminCommand {
    fn build(&self) -> CreateCommand<'static> { CreateCommand::new("ekonomia-admin").description("Panel administracyjny ekonomii serwera") }
    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else { return };
            if !is_admin(command) { reply_panel(ctx, command, ui::no_permission_panel(Some("Administrator")), true).await; return; }
            reply_panel(ctx, command, admin_panel(&guild_id.get().to_string()), true).await;
        })
    }
}
inventory::submit! { CommandRegistration { create: || Box::new(EkonomiaAdminCommand) } }

// components

struct EconomyButton;
impl ButtonHandler for EconomyButton {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(rest) = id.strip_prefix(PREFIX) else { return };
            let Some(guild_id) = interaction.guild_id else { return };
            let guild = guild_id.get().to_string();
            match rest {
                "history" => component_reply_panel(ctx, interaction, history_panel(&guild, &interaction.user.id.get().to_string()), true).await,
                "deposit" | "withdraw" => {
                    let action = if rest == "deposit" { "deposit" } else { "withdraw" };
                    let title = if action == "deposit" { "Wpłata do banku" } else { "Wypłata z banku" };
                    let input = CreateInputText::new(InputTextStyle::Short, "amount").placeholder("Kwota").required(true).max_length(20);
                    let modal = CreateModal::new(format!("eco:modal:{action}"), title).components(vec![CreateModalComponent::Label(CreateLabel::input_text("Kwota", input))]);
                    let _ = interaction.create_response(&ctx.http, CreateInteractionResponse::Modal(modal)).await;
                }
                _ => component_defer(ctx, interaction).await,
            }
        })
    }
}
inventory::submit! { ButtonRegistration { key: PREFIX, create: || Box::new(EconomyButton) } }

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

struct EconomyModal;
impl ModalHandler for EconomyModal {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ModalInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(rest) = id.strip_prefix("eco:modal:") else { return };
            let Some(guild_id) = interaction.guild_id else { return };
            let guild = guild_id.get().to_string();
            let user = interaction.user.id.get().to_string();
            let amount = modal_value(interaction, "amount").parse::<i64>().unwrap_or(0);
            let panel = match rest {
                "deposit" => match eco::bank_deposit(&guild, &user, amount, &format!("bank:deposit:{}:{}", user, uuid::Uuid::new_v4().simple())) {
                    Ok(wallet) => ui::success("Wpłacono do banku").text(format!("Gotówka: **{}** • Bank: **{}**", eco::get_settings(&guild).format_money(wallet.cash), eco::get_settings(&guild).format_money(wallet.bank))).footer(),
                    Err(err) => ui::error("Wpłata nie powiodła się").text(error_message(&guild, &err)).footer(),
                },
                "withdraw" => match eco::bank_withdraw(&guild, &user, amount, &format!("bank:withdraw:{}:{}", user, uuid::Uuid::new_v4().simple())) {
                    Ok(wallet) => ui::success("Wypłacono z banku").text(format!("Gotówka: **{}** • Bank: **{}**", eco::get_settings(&guild).format_money(wallet.cash), eco::get_settings(&guild).format_money(wallet.bank))).footer(),
                    Err(err) => ui::error("Wypłata nie powiodła się").text(error_message(&guild, &err)).footer(),
                },
                _ => ui::error("Nieznana operacja").footer(),
            };
            modal_reply_panel(ctx, interaction, panel, true).await;
        })
    }
}
inventory::submit! { ModalRegistration { key: "eco:modal:", create: || Box::new(EconomyModal) } }

struct MarketSelect;
impl SelectHandler for MarketSelect {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if interaction.data.custom_id.as_str() != "eco:market_pick" { return; }
            let Some(guild_id) = interaction.guild_id else { return };
            let guild = guild_id.get().to_string();
            let listing = match &interaction.data.kind {
                ComponentInteractionDataKind::StringSelect { values } => values.first().cloned().unwrap_or_default(),
                _ => String::new(),
            };
            let user = interaction.user.id.get().to_string();
            match eco::market_buy(&guild, &user, &listing, eco::now_epoch()) {
                Ok((seller, price, seller_amount)) => {
                    let settings = eco::get_settings(&guild);
                    let panel = ui::success("Zakup zakończony").text(format!("Kupiono postać za **{}**. Sprzedawca <@{seller}> otrzymał **{}** (prowizja **{}**).", settings.format_money(price), settings.format_money(seller_amount), settings.format_money(price - seller_amount))).footer();
                    component_reply_panel(ctx, interaction, panel, true).await;
                }
                Err(err) => component_reply_panel(ctx, interaction, ui::error("Zakup nie powiódł się").text(error_message(&guild, &err)).footer(), true).await,
            }
        })
    }
}
inventory::submit! { SelectRegistration { key: "eco:market_pick", create: || Box::new(MarketSelect) } }

struct EconomyAdminButton;
impl ButtonHandler for EconomyAdminButton {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(rest) = id.strip_prefix(ADMIN_PREFIX) else { return };
            let perms = interaction.member.as_ref().and_then(|m| m.permissions).unwrap_or(interaction.app_permissions);
            if !perms.contains(Permissions::ADMINISTRATOR) { component_reply_panel(ctx, interaction, ui::no_permission_panel(Some("Administrator")), true).await; return; }
            let Some(guild_id) = interaction.guild_id else { return };
            let guild = guild_id.get().to_string();
            let actor = interaction.user.id.get().to_string();
            if let Some(action) = rest.strip_prefix("modal:") {
                let fields: Vec<(&str, &str, &str)> = match action {
                    "grant" => vec![("user", "ID użytkownika", "123456789012345678"), ("amount", "Kwota", "100"), ("reason", "Powód", "Nagroda")],
                    "remove" => vec![("user", "ID użytkownika", "123456789012345678"), ("amount", "Kwota", "100"), ("reason", "Powód", "Korekta")],
                    "freeze" => vec![("user", "ID użytkownika", "123456789012345678"), ("value", "1 = zamroź, 0 = odmroź", "1"), ("reason", "Powód", "Weryfikacja")],
                    _ => vec![("user", "ID użytkownika", "123456789012345678"), ("reason", "Powód", "Reset")],
                };
                let mut comps = Vec::new();
                for (key, label, placeholder) in fields {
                    let input = CreateInputText::new(InputTextStyle::Short, key.to_string()).placeholder(placeholder).required(true).max_length(200);
                    comps.push(CreateModalComponent::Label(CreateLabel::input_text(label.to_string(), input)));
                }
                let modal = CreateModal::new(format!("ecoadmin:modal:{action}"), "Ekonomia — operacja administracyjna").components(comps);
                let _ = interaction.create_response(&ctx.http, CreateInteractionResponse::Modal(modal)).await;
                return;
            }
            component_defer(ctx, interaction).await;
            let panel = match rest {
                "export" => match eco::export_json(&guild) { Ok(path) => ui::success("Eksport zakończony").text(format!("Zapisano do `{path}`.")).footer(), Err(err) => ui::error("Błąd eksportu").text(err.to_string()).footer() },
                "audit" => {
                    let rows = eco::audit_list(&guild, 15);
                    let mut panel = ui::brand("Audyt ekonomii");
                    if rows.is_empty() { panel = panel.text("Brak wpisów audytu."); }
                    for (actor_id, action, target, reason, detail, created) in rows {
                        panel = panel.field(format!("`{action}`〡<@{}>", actor_id), format!("cel: `{target}` • powód: {reason}\n-# <t:{created}:F> • {detail}"));
                    }
                    panel.footer()
                }
                "cancel" => {
                    let count = eco::cancel_all_listings(&guild, &actor, "Anulowanie z panelu administracyjnego", eco::now_epoch());
                    ui::success("Oferty anulowane").text(format!("Anulowano **{count}** aktywnych ofert rynku.")).footer()
                }
                _ => admin_panel(&guild),
            };
            component_update_panel(ctx, interaction, panel).await;
        })
    }
}
inventory::submit! { ButtonRegistration { key: ADMIN_PREFIX, create: || Box::new(EconomyAdminButton) } }

struct EconomyAdminModal;
impl ModalHandler for EconomyAdminModal {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ModalInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(action) = id.strip_prefix("ecoadmin:modal:") else { return };
            let perms = interaction.member.as_ref().and_then(|m| m.permissions).unwrap_or(interaction.app_permissions);
            if !perms.contains(Permissions::ADMINISTRATOR) { modal_reply_panel(ctx, interaction, ui::no_permission_panel(Some("Administrator")), true).await; return; }
            let Some(guild_id) = interaction.guild_id else { return };
            let guild = guild_id.get().to_string();
            let actor = interaction.user.id.get().to_string();
            let now = eco::now_epoch();
            let user = modal_value(interaction, "user");
            let reason = modal_value(interaction, "reason");
            if reason.trim().is_empty() { modal_reply_panel(ctx, interaction, ui::warn("Podaj powód").footer(), true).await; return; }
            let result = match action {
                "grant" | "remove" => {
                    let amount = modal_value(interaction, "amount").parse::<i64>().unwrap_or(0);
                    if amount <= 0 || user.is_empty() { Err("Podaj ID użytkownika i kwotę > 0.".into()) }
                    else { eco::admin_adjust(&guild, &actor, &user, if action == "remove" { -amount } else { amount }, &reason, now).map(|row| format!("Wykonano operację. Nowe saldo: **{}**.", eco::get_settings(&guild).format_money(row.balance_after))).map_err(|e| error_message(&guild, &e)) }
                }
                "freeze" => {
                    let frozen = modal_value(interaction, "value").trim() != "0";
                    if user.is_empty() { Err("Podaj ID użytkownika.".into()) }
                    else { eco::set_frozen(&guild, &actor, &user, frozen, &reason, now).map(|()| if frozen { format!("Zamrożono konto <@{user}>.") } else { format!("Odmrożono konto <@{user}>.") }).map_err(|e| error_message(&guild, &e)) }
                }
                "reset" => {
                    if user.is_empty() { Err("Podaj ID użytkownika.".into()) }
                    else { eco::reset_reward_limits(&guild, &actor, &user, &reason, now); Ok(format!("Zresetowano limity nagród użytkownika <@{user}>.")) }
                }
                _ => Err("Nieznana operacja.".into()),
            };
            let panel = match result { Ok(text) => ui::success("Operacja zakończona").text(text).footer(), Err(text) => ui::error("Operacja nie powiodła się").text(text).footer() };
            modal_reply_panel(ctx, interaction, panel, true).await;
        })
    }
}
inventory::submit! { ModalRegistration { key: "ecoadmin:modal:", create: || Box::new(EconomyAdminModal) } }

pub(crate) fn rank_panel(guild: &str, period: &str) -> ui::Panel {
    let settings = eco::get_settings(guild);
    let rows = eco::leaderboard(guild, period);
    let mut panel = ui::brand("Ranking majątku").text(format!("`🏆`〡Okres: **{}** • {}", match period { "weekly" => "tydzień", "monthly" => "miesiąc", _ => "ogólny" }, settings.currency_name_plural));
    if rows.is_empty() { panel = panel.text("Brak danych rankingu."); }
    for (index, (user, worth)) in rows.iter().take(10).enumerate() {
        panel = panel.field(format!("`#{:02}`〡<@{user}>", index + 1), format!("**{}**", settings.format_money(*worth)));
    }
    panel.footer()
}

pub(crate) struct EcoAutocomplete;
impl crate::core::AutocompleteHandler for EcoAutocomplete {
    fn handle<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(_focused) = command.data.autocomplete() else { return };
            let term = crate::utils::interaction::autocomplete_query(command);
            let Some(guild_id) = command.guild_id else { let _ = ctx; return; };
            let (entries, _) = crate::storage::collection::collection_entries(&guild_id.get().to_string(), &actor_id(command).get().to_string(), "value", &term);
            let choices = entries.into_iter().take(25).map(|e| (e.character.name.clone(), e.character.name)).collect();
            crate::utils::interaction::respond_autocomplete(ctx, command, choices).await;
        })
    }
}
inventory::submit! { AutocompleteRegistration { name: "rynek", create: || Box::new(EcoAutocomplete) as Box<dyn crate::core::AutocompleteHandler> } }

#[allow(dead_code)]
fn _unused(_: UserId, _: CreateComponent) {}
