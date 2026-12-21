use serenity::all::{
    CommandInteraction, ComponentInteraction, ComponentInteractionDataKind, Context,
    CreateActionRow, CreateButton, CreateCommand, CreateSelectMenu, CreateSelectMenuKind,
    CreateSelectMenuOption,
};

use crate::core::{
    BoxFuture, CommandRegistration, SelectHandler, SelectRegistration, SlashCommand,
};
use crate::ui::{self, Panel, assets};
use crate::utils::interaction::{component_update_panel, reply_panel};

struct HelpCommand;

impl SlashCommand for HelpCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("help").description("Centrum pomocy i lista komend")
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let avatar = ctx.cache.current_user().avatar_url().unwrap_or_else(|| ctx.cache.current_user().face());
            let panel = build_panel("overview", &avatar);
            reply_panel(ctx, command, panel, true).await;
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(HelpCommand) }
}

struct HelpSelect;

impl SelectHandler for HelpSelect {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let selected = match &interaction.data.kind {
                ComponentInteractionDataKind::StringSelect { values } => {
                    values.first().map(|v| v.to_string()).unwrap_or_else(|| "overview".into())
                }
                _ => "overview".into(),
            };
            let avatar = ctx.cache.current_user().avatar_url().unwrap_or_else(|| ctx.cache.current_user().face());
            let panel = build_panel(&selected, &avatar);
            component_update_panel(ctx, interaction, panel).await;
        })
    }
}

inventory::submit! {
    SelectRegistration { key: "help_select", create: || Box::new(HelpSelect) }
}

fn build_panel(category: &str, avatar: &str) -> Panel {
    let panel = match category {
        "community" => ui::brand("Społeczność").text(
            "/rank - Twoja karta poziomu i ranking\n/top - ranking poziomów serwera\n/tydzien - ranking XP z tego tygodnia\n/emoji - zgadnij anime po emoji\n/opening - zgadnij anime po tytule openingu\n/quiztop - ranking zgadywanek\n/polec - losowa propozycja anime\n/topanime - Top 50 anime z AniList\n/ship - sprawdź dopasowanie z drugą osobą\n/kiss - wyślij buziaka\n/komplement - losowy komplement\n/coinflip - rzut monetą\n/moneta - statystyki rzutów monetą\n/suggestion - zgłoś propozycję ulepszenia\n/stopka - pięć najwyżej ocenionych propozycji\n/poll - utwórz ankietę\n/user - profil użytkownika\n/invites - statystyki zaproszeń\n/invitetop - ranking zapraszających\n/ping - opóźnienie bota\n/stats - statystyki serwera\n/dashboard - panel z linkami\n/wrapped - Silly Wrapped\n/serverstats - statystyki aktywności serwera",
        ),
        "admin" => ui::brand("Narzędzia administracyjne").text(
            "/ticket - panel centrum pomocy\n/panel - panel administracyjny\n/ustaw - zmiana ustawień\n/adduser - dodanie użytkownika do zgłoszenia\n/giveaway - losowanie nagrody\n/broadcast - ogłoszenie administracji\n/roles - panel personalizacji ról\n/regulamin - publikacja regulaminu\n/pytanie - publikacja pytania dnia\n/anime - harmonogram anime\n/importlevelsy - import poziomów\n/dodajzaproszenia - bonusowe zaproszenia\n/eksportpoziomy - eksport poziomów\n/ustawpoziom - ustaw poziom użytkownika\n/dodajxp - dodaj/odejmij XP\n/resetpoziomy - zeruj poziomy\n/resettydzien - zeruj ranking tygodniowy\n/zapisz - wymuś zapis danych\n/wrappedadmin - zarządzanie Silly Wrapped\n/clear - usuwanie wiadomości",
        ),
        _ => ui::brand("Centrum pomocy")
            .text("Wybierz kategorię z listy poniżej, aby zobaczyć dostępne komendy.")
            .field("Społeczność", "Poziomy, propozycje, ankiety, profil użytkownika")
            .field("Administracja", "Zgłoszenia, moderacja, losowania, panele, pytanie dnia"),
    };
    let select = CreateSelectMenu::new(
        "help_select",
        CreateSelectMenuKind::String {
            options: vec![
                CreateSelectMenuOption::new("Przegląd", "overview").description("Informacje ogólne o bocie"),
                CreateSelectMenuOption::new("Społeczność", "community").description("Propozycje, ankiety, profil"),
                CreateSelectMenuOption::new("Administracja", "admin").description("Zgłoszenia, moderacja, panele"),
            ].into(),
        },
    )
    .placeholder("Wybierz kategorię");
    let mut panel = panel
        .banner("banner.png", assets::banner())
        .row(CreateActionRow::select_menu(select));
    if !crate::config::LINK.is_empty() {
        panel = panel.row(CreateActionRow::buttons(vec![
            CreateButton::new_link(crate::config::LINK).label("Strona"),
        ]));
    }
    let _ = avatar;
    panel.footer()
}
