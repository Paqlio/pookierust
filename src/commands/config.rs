use serenity::all::{CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption};

use crate::core::{
    AutocompleteHandler, AutocompleteRegistration, BoxFuture, CommandRegistration, SlashCommand,
};
use crate::ui;
use crate::utils::interaction::{
    autocomplete_query, is_admin, reply_panel, respond_autocomplete, string_option,
};

#[derive(Clone, Copy)]
enum Kind {
    Channel,
    Role,
    Int,
    Long,
    Time,
}

struct Setting {
    key: &'static str,
    kind: Kind,
    path: &'static str,
    path_minute: Option<&'static str>,
    min: i64,
    max: i64,
    required: bool,
    description: &'static str,
}

const SETTINGS: &[Setting] = &[
    Setting { key: "ticket-channel", kind: Kind::Channel, path: "discord.channels.ticket", path_minute: None, min: 0, max: 0, required: true, description: "kanał panelu zgłoszeń" },
    Setting { key: "ticket-category", kind: Kind::Channel, path: "discord.tickets.category", path_minute: None, min: 0, max: 0, required: true, description: "kategoria nowych ticketów" },
    Setting { key: "support-role", kind: Kind::Role, path: "discord.tickets.support-role", path_minute: None, min: 0, max: 0, required: true, description: "rola obsługi ticketów" },
    Setting { key: "ban-channel", kind: Kind::Channel, path: "discord.channels.ban", path_minute: None, min: 0, max: 0, required: false, description: "kanał logów banów" },
    Setting { key: "report-channel", kind: Kind::Channel, path: "discord.channels.report", path_minute: None, min: 0, max: 0, required: false, description: "kanał raportów" },
    Setting { key: "welcome-channel", kind: Kind::Channel, path: "discord.channels.welcome", path_minute: None, min: 0, max: 0, required: true, description: "kanał powitań" },
    Setting { key: "rules-channel", kind: Kind::Channel, path: "discord.channels.rules", path_minute: None, min: 0, max: 0, required: true, description: "kanał regulaminu" },
    Setting { key: "voice-counter", kind: Kind::Channel, path: "discord.channels.voice-counter", path_minute: None, min: 0, max: 0, required: false, description: "kanał licznika osób na VC" },
    Setting { key: "verify-role", kind: Kind::Role, path: "bot.verify-role", path_minute: None, min: 0, max: 0, required: true, description: "rola weryfikacji" },
    Setting { key: "auto-role", kind: Kind::Role, path: "discord.auto-role", path_minute: None, min: 0, max: 0, required: false, description: "rola nadawana po wejściu" },
    Setting { key: "log-channel", kind: Kind::Channel, path: "bot.log-channel", path_minute: None, min: 0, max: 0, required: false, description: "kanał logów bota" },
    Setting { key: "question-channel", kind: Kind::Channel, path: "discord.questions.channel", path_minute: None, min: 0, max: 0, required: true, description: "kanał pytania dnia" },
    Setting { key: "question-role", kind: Kind::Role, path: "discord.questions.ping-role", path_minute: None, min: 0, max: 0, required: false, description: "rola oznaczana przy pytaniu" },
    Setting { key: "question-time", kind: Kind::Time, path: "discord.questions.hour", path_minute: Some("discord.questions.minute"), min: 0, max: 0, required: true, description: "godzina pytania dnia (HH:MM)" },
    Setting { key: "levelup-channel", kind: Kind::Channel, path: "discord.leveling.level-up-channel", path_minute: None, min: 0, max: 0, required: false, description: "kanał awansów" },
    Setting { key: "voice-min", kind: Kind::Int, path: "discord.leveling.voice-min-members", path_minute: None, min: 1, max: 100, required: true, description: "minimalna liczba osób na VC" },
    Setting { key: "text-xp", kind: Kind::Long, path: "discord.leveling.text-xp", path_minute: None, min: 1, max: i64::MAX, required: true, description: "XP za wiadomość" },
    Setting { key: "voice-xp", kind: Kind::Long, path: "discord.leveling.voice-xp", path_minute: None, min: 1, max: i64::MAX, required: true, description: "XP za minutę na VC" },
    Setting { key: "text-cooldown", kind: Kind::Long, path: "discord.leveling.text-cooldown-seconds", path_minute: None, min: 0, max: i64::MAX, required: true, description: "cooldown XP za wiadomość (s)" },
    Setting { key: "weekly-role", kind: Kind::Role, path: "discord.leveling.weekly-role", path_minute: None, min: 0, max: 0, required: false, description: "rola zwycięzcy tygodnia" },
    Setting { key: "weekly-channel", kind: Kind::Channel, path: "discord.leveling.weekly-channel", path_minute: None, min: 0, max: 0, required: false, description: "kanał rankingu tygodniowego" },
    Setting { key: "voice-hub", kind: Kind::Channel, path: "discord.voice.hub-channel", path_minute: None, min: 0, max: 0, required: true, description: "kanał-hub kanałów tymczasowych" },
    Setting { key: "mod-log", kind: Kind::Channel, path: "discord.moderation.log-channel", path_minute: None, min: 0, max: 0, required: false, description: "kanał logów moderacji" },
    Setting { key: "warn-limit", kind: Kind::Int, path: "discord.moderation.warn-limit", path_minute: None, min: 1, max: 100, required: true, description: "liczba ostrzeżeń do automatycznego wyciszenia" },
    Setting { key: "anime-channel", kind: Kind::Channel, path: "discord.anime.channel", path_minute: None, min: 0, max: 0, required: true, description: "kanał harmonogramu anime" },
    Setting { key: "anime-time", kind: Kind::Time, path: "discord.anime.hour", path_minute: Some("discord.anime.minute"), min: 0, max: 0, required: true, description: "godzina harmonogramu anime (HH:MM)" },
    Setting { key: "invite-log", kind: Kind::Channel, path: "discord.invites.log-channel", path_minute: None, min: 0, max: 0, required: false, description: "kanał logów zaproszeń" },
    Setting { key: "invite-role", kind: Kind::Role, path: "discord.invites.reward-role", path_minute: None, min: 0, max: 0, required: false, description: "rola-nagroda za zaproszenia" },
    Setting { key: "invite-threshold", kind: Kind::Int, path: "discord.invites.reward-threshold", path_minute: None, min: 1, max: 1000, required: true, description: "próg zaproszeń na nagrodę" },
    Setting { key: "invite-xp", kind: Kind::Long, path: "discord.invites.xp-per-invite", path_minute: None, min: 1, max: i64::MAX, required: true, description: "XP za zaproszenie" },
];

struct ConfigCommand;

impl SlashCommand for ConfigCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("ustaw")
            .description("Zmień ustawienie bota bez edycji pliku konfiguracyjnego")
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "klucz",
                    "Nazwa ustawienia (puste = lista)",
                )
                .set_autocomplete(true),
            )
            .add_option(CreateCommandOption::new(CommandOptionType::String, "wartosc", "Nowa wartość: ID, liczba lub HH:MM (puste = wyczyść ID)"))
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if !is_admin(command) {
                reply_panel(ctx, command, ui::error("Brak uprawnień.").footer(), true).await;
                return;
            }
            let key = string_option(command, "klucz").map(|k| normalize(&k));
            let Some(key) = key.filter(|k| !k.is_empty()) else {
                let mut list = String::new();
                for setting in SETTINGS {
                    list.push_str(&format!("- `{}` — {}", setting.key, setting.description));
                    if setting.required {
                        list.push_str(" *(wymagane)*");
                    }
                    list.push('\n');
                }
                let panel = ui::brand("Konfiguracja bota")
                    .text("Zmień ustawienie bez edycji `config.toml`:\n`/ustaw klucz wartosc`")
                    .separator()
                    .field("`🔑`〡Dostępne klucze", list)
                    .separator()
                    .small("Pusta wartość usuwa opcjonalne ID kanału/roli.")
                    .footer();
                reply_panel(ctx, command, panel, true).await;
                return;
            };
            let Some(setting) = SETTINGS.iter().find(|s| s.key == key) else {
                let panel = ui::error(format!("Nieznany klucz: `{key}`"))
                    .text("Wpisz `/ustaw` bez argumentów, aby zobaczyć listę.")
                    .footer();
                reply_panel(ctx, command, panel, true).await;
                return;
            };
            let state = crate::state::state();
            let config = &state.config;
            let raw = string_option(command, "wartosc").map(|v| v.trim().to_string());
            let old_value = read_current(setting, config);
            let error = apply(setting, raw.as_deref(), command, config);
            if let Some(error) = error {
                let panel = ui::error("Nie zapisano ustawienia")
                    .field("`🔑`〡Klucz", format!("`{}`", setting.key))
                    .text(error)
                    .footer();
                reply_panel(ctx, command, panel, true).await;
                return;
            }
            let _ = tokio::task::spawn_blocking(move || {
                state.save_config();
                state.reload_settings();
            })
            .await;
            let new_value = read_current(setting, config);
            let mut panel = ui::success("Ustawienie zapisane")
                .field("`🔑`〡Klucz", format!("`{}`", setting.key))
                .field("`📤`〡Było", code(&old_value))
                .field("`📥`〡Jest", code(&new_value))
                .small(format!("{} • zmiana działa od razu", setting.description));
            if matches!(setting.kind, Kind::Time) {
                panel = panel
                    .separator()
                    .small("Harmonogram jest już zaplanowany — nowa godzina zadziała po restarcie bota.");
            }
            reply_panel(ctx, command, panel.footer(), true).await;
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(ConfigCommand) }
}

struct ConfigAutocomplete;

impl AutocompleteHandler for ConfigAutocomplete {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        command: &'a CommandInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(focused) = command.data.autocomplete() else {
                return;
            };
            if focused.name != "klucz" {
                respond_autocomplete(ctx, command, Vec::new()).await;
                return;
            }
            let term = autocomplete_query(command).to_lowercase();
            let choices = SETTINGS
                .iter()
                .filter(|setting| {
                    term.is_empty()
                        || setting.key.contains(&term)
                        || setting.description.to_lowercase().contains(&term)
                })
                .take(25)
                .map(|setting| {
                    (
                        format!("{} — {}", setting.key, setting.description),
                        setting.key.to_string(),
                    )
                })
                .collect();
            respond_autocomplete(ctx, command, choices).await;
        })
    }
}

inventory::submit! {
    AutocompleteRegistration {
        name: "ustaw",
        create: || Box::new(ConfigAutocomplete) as Box<dyn AutocompleteHandler>,
    }
}

fn normalize(key: &str) -> String {
    key.trim().to_lowercase().replace('_', "-")
}

fn code(value: &str) -> String {
    if value.trim().is_empty() {
        "`(puste)`".into()
    } else {
        format!("`{value}`")
    }
}

fn read_current(setting: &Setting, config: &crate::config::ConfigFile) -> String {
    match setting.kind {
        Kind::Time => {
            let hour = config.get_i32(setting.path, 0);
            let minute = config.get_i32(setting.path_minute.unwrap_or(setting.path), 0);
            format!("{hour:02}:{minute:02}")
        }
        Kind::Int => config.get_i32(setting.path, 0).to_string(),
        Kind::Long => config.get_i64(setting.path, 0).to_string(),
        Kind::Channel | Kind::Role => config.get_string(setting.path, ""),
    }
}

fn valid_id(value: &str) -> bool {
    (15..=19).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit())
}

fn apply(setting: &Setting, raw: Option<&str>, command: &CommandInteraction, config: &crate::config::ConfigFile) -> Option<String> {
    match setting.kind {
        Kind::Channel | Kind::Role => {
            let value = raw.unwrap_or("");
            if value.is_empty() {
                if setting.required {
                    return Some("To ustawienie jest wymagane — podaj ID.".into());
                }
                config.set_string(setting.path, "");
                return None;
            }
            if !valid_id(value) {
                return Some("ID musi składać się z 15-19 cyfr.".into());
            }
            let _ = command;
            config.set_string(setting.path, value);
            None
        }
        Kind::Int => {
            let Some(raw) = raw.filter(|r| !r.is_empty()) else {
                return Some("Podaj liczbę całkowitą.".into());
            };
            let Ok(value) = raw.parse::<i64>() else {
                return Some(format!("`{raw}` nie jest liczbą całkowitą."));
            };
            if value < setting.min || value > setting.max {
                return Some(format!("Dozwolony zakres: {}-{}.", setting.min, setting.max));
            }
            config.set_i64(setting.path, value);
            None
        }
        Kind::Long => {
            let Some(raw) = raw.filter(|r| !r.is_empty()) else {
                return Some("Podaj liczbę.".into());
            };
            let Ok(value) = raw.parse::<i64>() else {
                return Some(format!("`{raw}` nie jest liczbą."));
            };
            if value < setting.min {
                return Some(format!("Wartość musi być większa lub równa {}.", setting.min));
            }
            config.set_i64(setting.path, value);
            None
        }
        Kind::Time => {
            let Some(raw) = raw.filter(|r| !r.is_empty()) else {
                return Some("Podaj godzinę w formacie `HH:MM`, np. `09:30`.".into());
            };
            let parts: Vec<&str> = raw.split(':').collect();
            if parts.len() != 2 {
                return Some("Format godziny to `HH:MM`, np. `09:30`.".into());
            }
            let (Ok(hour), Ok(minute)) = (parts[0].trim().parse::<i64>(), parts[1].trim().parse::<i64>()) else {
                return Some("Format godziny to `HH:MM`, np. `09:30`.".into());
            };
            if !(0..=23).contains(&hour) {
                return Some("Godzina musi być w zakresie 0-23.".into());
            }
            if !(0..=59).contains(&minute) {
                return Some("Minuty muszą być w zakresie 0-59.".into());
            }
            config.set_i64(setting.path, hour);
            if let Some(path_minute) = setting.path_minute {
                config.set_i64(path_minute, minute);
            }
            None
        }
    }
}
