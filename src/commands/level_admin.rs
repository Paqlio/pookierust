use serenity::all::{
    CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption, UserId,
};

use crate::core::{BoxFuture, CommandRegistration, SlashCommand};
use crate::storage::xp_needed;
use crate::ui;
use crate::utils::interaction::{
    defer, edit_panel, integer_option, is_admin, reply_panel, string_option, user_option, user_option_id,
};

struct LevelAdminCommand {
    name: &'static str,
}

fn tryb_option() -> CreateCommandOption<'static> {
    CreateCommandOption::new(CommandOptionType::String, "tryb", "Ścieżka: czat / voice / oba")
        .add_string_choice("Czat", "CZAT")
        .add_string_choice("Voice", "VOICE")
        .add_string_choice("Oba", "OBA")
}

impl SlashCommand for LevelAdminCommand {
    fn build(&self) -> CreateCommand<'static> {
        match self.name {
            "ustawpoziom" => CreateCommand::new("ustawpoziom")
                .description("Ustaw poziom wybranego użytkownika")
                .add_option(CreateCommandOption::new(CommandOptionType::User, "osoba", "Użytkownik").required(true))
                .add_option(CreateCommandOption::new(CommandOptionType::Integer, "poziom", "Nowy poziom (1-500)").required(true))
                .add_option(tryb_option()),
            "dodajxp" => CreateCommand::new("dodajxp")
                .description("Dodaj lub odejmij XP użytkownikowi")
                .add_option(CreateCommandOption::new(CommandOptionType::User, "osoba", "Użytkownik").required(true))
                .add_option(CreateCommandOption::new(CommandOptionType::Integer, "ilosc", "Ilość XP (wartość ujemna odejmuje)").required(true))
                .add_option(tryb_option()),
            "resetpoziomy" => CreateCommand::new("resetpoziomy")
                .description("Wyzeruj poziomy wybranego użytkownika")
                .add_option(CreateCommandOption::new(CommandOptionType::User, "osoba", "Użytkownik").required(true)),
            "resettydzien" => CreateCommand::new("resettydzien").description("Wyzeruj tygodniowy ranking doświadczenia XP"),
            _ => CreateCommand::new("eksportpoziomy").description("Eksportuj poziomy użytkowników do pliku JSON"),
        }
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if !is_admin(command) {
                reply_panel(ctx, command, ui::error("Brak uprawnień.").footer(), true).await;
                return;
            }
            let state = crate::state::state();
            match self.name {
                "ustawpoziom" => {
                    let Some(user_id) = user_option_id(command, "osoba") else { return };
                    let Some(level) = integer_option(command, "poziom") else { return };
                    let level = level.clamp(1, 500) as i32;
                    let mode = string_option(command, "tryb").unwrap_or_else(|| "CZAT".into());
                    let id = user_id.get().to_string();
                    if mode != "VOICE" {
                        state.levels.set_level(&id, true, level);
                    }
                    if mode != "CZAT" {
                        state.levels.set_level(&id, false, level);
                    }
                    state.levels.save();
                    let entry = state.levels.snapshot(&id).unwrap_or_default();
                    let panel = ui::success("Poziom ustawiony")
                        .field("`👤`〡Użytkownik", format!("<@{user_id}>"))
                        .field("`🎯`〡Tryb", mode_label(&mode))
                        .field("`🏅`〡Poziomy", format!("`💬` **{}** • `🔊` **{}**", entry.text_level, entry.voice_level))
                        .footer();
                    reply_panel(ctx, command, panel, true).await;
                }
                "dodajxp" => {
                    let Some(user_id) = user_option_id(command, "osoba") else { return };
                    let Some(amount) = integer_option(command, "ilosc") else { return };
                    let amount = amount.clamp(-1_000_000, 1_000_000);
                    let mode = string_option(command, "tryb").unwrap_or_else(|| "CZAT".into());
                    let id = user_id.get().to_string();
                    if mode != "VOICE" {
                        state.levels.add_xp(&id, true, amount);
                    }
                    if mode != "CZAT" {
                        state.levels.add_xp(&id, false, amount);
                    }
                    state.levels.save();
                    let entry = state.levels.snapshot(&id).unwrap_or_default();
                    let panel = ui::success("XP zaktualizowane")
                        .field("`👤`〡Użytkownik", format!("<@{user_id}>"))
                        .field("`🎯`〡Tryb", mode_label(&mode))
                        .field(
                            format!("`{}`〡Zmiana", if amount >= 0 { "➕" } else { "➖" }),
                            format!("{}{amount} XP", if amount >= 0 { "+" } else { "" }),
                        )
                        .field("`💬`〡Czat", format!("poziom **{}** — `{} / {} XP`", entry.text_level, entry.text_xp, xp_needed(entry.text_level)))
                        .field("`🔊`〡Voice", format!("poziom **{}** — `{} / {} XP`", entry.voice_level, entry.voice_xp, xp_needed(entry.voice_level)))
                        .footer();
                    reply_panel(ctx, command, panel, true).await;
                }
                "resetpoziomy" => {
                    let Some(user_id) = user_option_id(command, "osoba") else { return };
                    let id = user_id.get().to_string();
                    state.levels.reset_levels(&id);
                    state.levels.save();
                    let panel = ui::success("Poziomy wyzerowane")
                        .text(format!("`👤`〡<@{user_id}> — obie ścieżki wrócą do poziomu **1** z **0 XP**."))
                        .footer();
                    reply_panel(ctx, command, panel, true).await;
                }
                "resettydzien" => {
                    state.weekly.reset_week();
                    let panel = ui::success("Ranking tygodniowy wyzerowany")
                        .text("`🗓️`〡Wszystkie punkty tygodnia zostały usunięte. Nowy tydzień liczy się od teraz.")
                        .footer();
                    reply_panel(ctx, command, panel, true).await;
                }
                "eksportpoziomy" => {
                    defer(ctx, command, true).await;
                    let path = crate::data_dir().join("levels-export.json");
                    let result = state.levels.export_to(&path);
                    let panel = match result {
                        Ok(count) => ui::success("Poziomy wyeksportowane")
                            .field("`👥`〡Użytkownicy", format!("**{count}**"))
                            .field("`📄`〡Plik", "`data/levels-export.json`")
                            .text("-# Aby przywrócić: zmień nazwę na `import-levels.json` i użyj `/importlevelsy`.")
                            .footer(),
                        Err(_) => ui::error("Eksport nie udał się").text("Nie udało się zapisać pliku. Sprawdź konsolę.").footer(),
                    };
                    edit_panel(ctx, command, panel).await;
                }
                _ => {}
            }
            let _ = (user_option, UserId::new(0));
        })
    }
}

fn mode_label(mode: &str) -> &'static str {
    match mode {
        "VOICE" => "voice",
        "OBA" => "czat + voice",
        _ => "czat",
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(LevelAdminCommand { name: "ustawpoziom" }) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(LevelAdminCommand { name: "dodajxp" }) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(LevelAdminCommand { name: "resetpoziomy" }) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(LevelAdminCommand { name: "resettydzien" }) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(LevelAdminCommand { name: "eksportpoziomy" }) }
}
