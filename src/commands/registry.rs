use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use serenity::all::{CreateCommand, Permissions};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Community,
    Anime,
    Ranking,
    Tools,
    Settings,
    Moderation,
    Admin,
}

impl Category {
    pub const ALL: [Category; 7] = [
        Category::Community,
        Category::Anime,
        Category::Ranking,
        Category::Tools,
        Category::Settings,
        Category::Moderation,
        Category::Admin,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Category::Community => "community",
            Category::Anime => "anime",
            Category::Ranking => "ranking",
            Category::Tools => "tools",
            Category::Settings => "settings",
            Category::Moderation => "moderation",
            Category::Admin => "admin",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Category::Community => "Społeczność",
            Category::Anime => "Anime",
            Category::Ranking => "Rankingi",
            Category::Tools => "Narzędzia",
            Category::Settings => "Ustawienia",
            Category::Moderation => "Moderacja",
            Category::Admin => "Administracja",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Category::Community => "Propozycje, ankiety, relacje i postacie anime",
            Category::Anime => "Harmonogram, wyszukiwarka i quizy anime",
            Category::Ranking => "Poziomy, rankingi i statystyki aktywności",
            Category::Tools => "Podstawowe narzędzia i informacje o bocie",
            Category::Settings => "Ustawienia i personalizacja",
            Category::Moderation => "Moderacja użytkowników i treści",
            Category::Admin => "Konfiguracja i zarządzanie modułami",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CommandMeta {
    pub name: &'static str,
    pub description: &'static str,
    pub category: Category,
    pub module: &'static str,
    pub permissions: &'static [&'static str],
    pub cooldown_seconds: u64,
    pub example: &'static str,
    pub admin: bool,
}

const ADMIN: &[&str] = &["ADMINISTRATOR"];
const NONE: &[&str] = &[];
const MODERATE: &[&str] = &["MODERATE_MEMBERS"];
const MANAGE_MESSAGES: &[&str] = &["MANAGE_MESSAGES"];
const KICK: &[&str] = &["KICK_MEMBERS"];
const BAN: &[&str] = &["BAN_MEMBERS"];

pub static COMMANDS: &[CommandMeta] = &[
    CommandMeta { name: "anime", description: "Przeglądaj harmonogram premier, wyszukuj serie i sprawdzaj popularne anime", category: Category::Anime, module: "anime", permissions: NONE, cooldown_seconds: 3, example: "/anime premiery dzien:dzisiaj", admin: false },
    CommandMeta { name: "anime-admin", description: "Prywatny panel zarządzania modułem anime", category: Category::Admin, module: "anime", permissions: ADMIN, cooldown_seconds: 2, example: "/anime-admin", admin: true },
    CommandMeta { name: "ankieta", description: "Utwórz ankietę dla społeczności", category: Category::Community, module: "ankiety", permissions: NONE, cooldown_seconds: 10, example: "/ankieta pytanie:Ulubione anime? opcje:Naruto,One Piece", admin: false },
    CommandMeta { name: "ban", description: "Zablokuj użytkownika na serwerze", category: Category::Moderation, module: "moderacja", permissions: BAN, cooldown_seconds: 3, example: "/ban osoba:@uzytkownik powod:Spam", admin: false },
    CommandMeta { name: "dodaj-do-zgloszenia", description: "Dodaj użytkownika do aktywnego zgłoszenia", category: Category::Admin, module: "tickety", permissions: ADMIN, cooldown_seconds: 2, example: "/dodaj-do-zgloszenia osoba:@uzytkownik", admin: true },
    CommandMeta { name: "dodajxp", description: "Dodaj lub odejmij XP użytkownikowi", category: Category::Admin, module: "poziomy", permissions: ADMIN, cooldown_seconds: 2, example: "/dodajxp osoba:@uzytkownik ilosc:100 tryb:oba", admin: true },
    CommandMeta { name: "dodajzaproszenia", description: "Dodaj bonusowe zaproszenia użytkownikowi", category: Category::Admin, module: "zaproszenia", permissions: ADMIN, cooldown_seconds: 2, example: "/dodajzaproszenia osoba:@uzytkownik ilosc:5", admin: true },
    CommandMeta { name: "dopasowanie", description: "Sprawdź, jak bardzo dwie osoby do siebie pasują", category: Category::Community, module: "zabawy", permissions: NONE, cooldown_seconds: 5, example: "/dopasowanie osoba1:@ty osoba2:@kolega", admin: false },
    CommandMeta { name: "buziak", description: "Wyślij buziaka wybranej osobie", category: Category::Community, module: "zabawy", permissions: NONE, cooldown_seconds: 5, example: "/buziak osoba:@uzytkownik", admin: false },
    CommandMeta { name: "portfel", description: "Pokaż portfel, bank, majątek i historię transakcji", category: Category::Tools, module: "ekonomia", permissions: NONE, cooldown_seconds: 2, example: "/portfel uzytkownik:@osoba", admin: false },
    CommandMeta { name: "daily", description: "Odbierz dzienną nagrodę i utrzymaj serię", category: Category::Tools, module: "ekonomia", permissions: NONE, cooldown_seconds: 2, example: "/daily", admin: false },
    CommandMeta { name: "sklep", description: "Przeglądaj wirtualny sklep ekonomii", category: Category::Tools, module: "ekonomia", permissions: NONE, cooldown_seconds: 2, example: "/sklep", admin: false },
    CommandMeta { name: "rynek", description: "Przeglądaj i obsługuj rynek postaci anime", category: Category::Anime, module: "ekonomia", permissions: NONE, cooldown_seconds: 2, example: "/rynek akcja:przegladaj", admin: false },
    CommandMeta { name: "ekwipunek", description: "Ekwipunek przedmiotów: używaj, wyposażaj, przekazuj, sprzedawaj i wystawiaj na aukcji", category: Category::Tools, module: "ekonomia", permissions: NONE, cooldown_seconds: 2, example: "/ekwipunek kategoria:boostery", admin: false },
    CommandMeta { name: "przelew", description: "Przelej monety innemu użytkownikowi", category: Category::Tools, module: "ekonomia", permissions: NONE, cooldown_seconds: 3, example: "/przelew osoba:@osoba kwota:50 powod:Prezent", admin: false },
    CommandMeta { name: "aukcje", description: "Centrum aukcyjne: licytuj, kupuj, obserwuj aukcje postaci i przedmiotów", category: Category::Anime, module: "ekonomia", permissions: NONE, cooldown_seconds: 2, example: "/aukcje zakladka:postacie", admin: false },
    CommandMeta { name: "zadania", description: "Zadania dzienne: postęp, nagrody, bonus za komplet, seria i wymiany", category: Category::Tools, module: "ekonomia", permissions: NONE, cooldown_seconds: 2, example: "/zadania", admin: false },
    CommandMeta { name: "ekonomia-admin", description: "Panel administracyjny ekonomii — pełny audyt, rynek i ustawienia", category: Category::Admin, module: "ekonomia", permissions: ADMIN, cooldown_seconds: 2, example: "/ekonomia-admin", admin: true },
    CommandMeta { name: "eksportpoziomy", description: "Eksportuj poziomy użytkowników do pliku JSON", category: Category::Admin, module: "poziomy", permissions: ADMIN, cooldown_seconds: 10, example: "/eksportpoziomy", admin: true },
    CommandMeta { name: "importlevelsy", description: "Zaimportuj poziomy użytkowników z pliku import-levels.json lub .dat", category: Category::Admin, module: "poziomy", permissions: ADMIN, cooldown_seconds: 10, example: "/importlevelsy", admin: true },
    CommandMeta { name: "komplement", description: "Wyślij komplement sobie lub komuś", category: Category::Community, module: "zabawy", permissions: NONE, cooldown_seconds: 5, example: "/komplement osoba:@uzytkownik", admin: false },
    CommandMeta { name: "losowanie", description: "Rozpocznij losowanie nagrody, podając czas i opis", category: Category::Admin, module: "losowania", permissions: ADMIN, cooldown_seconds: 5, example: "/losowanie czas:2h nagroda:Nitro", admin: true },
    CommandMeta { name: "moneta", description: "Pokaż statystyki rzutów monetą", category: Category::Tools, module: "moneta", permissions: NONE, cooldown_seconds: 3, example: "/moneta uzytkownik:@uzytkownik", admin: false },
    CommandMeta { name: "ogloszenie", description: "Wyślij ogłoszenie administracji na serwerze", category: Category::Admin, module: "ogloszenia", permissions: ADMIN, cooldown_seconds: 10, example: "/ogloszenie wiadomosc:Wazny komunikat", admin: true },
    CommandMeta { name: "ostrzez", description: "Dodaj ostrzeżenie użytkownikowi", category: Category::Moderation, module: "moderacja", permissions: MODERATE, cooldown_seconds: 2, example: "/ostrzez osoba:@uzytkownik powod:Nieprzestrzeganie regulaminu", admin: false },
    CommandMeta { name: "ostrzezenia", description: "Pokaż historię ostrzeżeń użytkownika", category: Category::Moderation, module: "moderacja", permissions: MODERATE, cooldown_seconds: 2, example: "/ostrzezenia osoba:@uzytkownik", admin: false },
    CommandMeta { name: "panel", description: "Otwórz panel publikacji i zarządzania serwerem", category: Category::Admin, module: "panel", permissions: ADMIN, cooldown_seconds: 2, example: "/panel", admin: true },
    CommandMeta { name: "panel-www", description: "Pokaż linki do panelu WWW i najważniejszych stron", category: Category::Tools, module: "panel", permissions: NONE, cooldown_seconds: 2, example: "/panel-www", admin: false },
    CommandMeta { name: "ping", description: "Sprawdź opóźnienie bota i API Discorda", category: Category::Tools, module: "podstawowe", permissions: NONE, cooldown_seconds: 1, example: "/ping", admin: false },
    CommandMeta { name: "pomoc", description: "Przeglądaj funkcje bota w interaktywnym katalogu", category: Category::Tools, module: "pomoc", permissions: NONE, cooldown_seconds: 2, example: "/pomoc", admin: false },
    CommandMeta { name: "losuj", description: "Wylosuj postać anime z wybranej puli i sprawdź limity", category: Category::Anime, module: "kolekcja", permissions: NONE, cooldown_seconds: 3, example: "/losuj typ:wszystkie", admin: false },
    CommandMeta { name: "kolekcja", description: "Pokaż kolekcję postaci, wartość, rzadkości i ulubione", category: Category::Anime, module: "kolekcja", permissions: NONE, cooldown_seconds: 2, example: "/kolekcja uzytkownik:@osoba sortowanie:rarity", admin: false },
    CommandMeta { name: "postac", description: "Pokaż szczegółowy profil postaci anime i jej właściciela", category: Category::Anime, module: "kolekcja", permissions: NONE, cooldown_seconds: 2, example: "/postac nazwa:Satoru Gojou", admin: false },
    CommandMeta { name: "wishlist", description: "Zarządzaj listą wymarzonych postaci i powiadomieniami", category: Category::Anime, module: "kolekcja", permissions: NONE, cooldown_seconds: 2, example: "/wishlist akcja:dodaj postac:Satoru Gojou", admin: false },
    CommandMeta { name: "kolekcjoner", description: "Otwórz centrum kolekcjonera: limity, kolekcja, pity, rankingi", category: Category::Anime, module: "kolekcja", permissions: NONE, cooldown_seconds: 2, example: "/kolekcjoner", admin: false },
    CommandMeta { name: "kolekcja-admin", description: "Panel administracyjny Anime Collection 2.0 — pełna kontrola i audyt", category: Category::Admin, module: "kolekcja", permissions: ADMIN, cooldown_seconds: 2, example: "/kolekcja-admin", admin: true },
    CommandMeta { name: "profil", description: "Pokaż profil użytkownika, poziomy, ranking i statystyki monety", category: Category::Community, module: "profil", permissions: NONE, cooldown_seconds: 2, example: "/profil uzytkownik:@uzytkownik", admin: false },
    CommandMeta { name: "propozycja", description: "Zgłoś propozycję ulepszenia serwera", category: Category::Community, module: "propozycje", permissions: NONE, cooldown_seconds: 10, example: "/propozycja tresc:Nowy kanal na memy", admin: false },
    CommandMeta { name: "ranking", description: "Wyświetl kartę poziomu, ranking serwera i ranking tygodniowy", category: Category::Ranking, module: "poziomy", permissions: NONE, cooldown_seconds: 3, example: "/ranking top", admin: false },
    CommandMeta { name: "resetpoziomy", description: "Wyzeruj poziomy wybranego użytkownika", category: Category::Admin, module: "poziomy", permissions: ADMIN, cooldown_seconds: 3, example: "/resetpoziomy osoba:@uzytkownik", admin: true },
    CommandMeta { name: "resettydzien", description: "Wyzeruj tygodniowy ranking doświadczenia XP", category: Category::Admin, module: "poziomy", permissions: ADMIN, cooldown_seconds: 3, example: "/resettydzien", admin: true },
    CommandMeta { name: "rzut", description: "Rzuć monetą i sprawdź, czy trafiłeś", category: Category::Tools, module: "moneta", permissions: NONE, cooldown_seconds: 5, example: "/rzut wybor:orzel rzuty:1", admin: false },
    CommandMeta { name: "statystyki", description: "Pokaż statystyki serwera i bota", category: Category::Tools, module: "podstawowe", permissions: NONE, cooldown_seconds: 3, example: "/statystyki", admin: false },
    CommandMeta { name: "statystyki-aktywnosci", description: "Pokaż statystyki aktywności całego serwera", category: Category::Ranking, module: "wrapped", permissions: NONE, cooldown_seconds: 5, example: "/statystyki-aktywnosci okres:this_month", admin: false },
    CommandMeta { name: "stopka", description: "Pokaż pięć najwyżej ocenionych propozycji", category: Category::Community, module: "propozycje", permissions: NONE, cooldown_seconds: 3, example: "/stopka", admin: false },
    CommandMeta { name: "top-zaproszen", description: "Ranking osób z największą liczbą zaproszeń", category: Category::Community, module: "zaproszenia", permissions: NONE, cooldown_seconds: 3, example: "/top-zaproszen", admin: false },
    CommandMeta { name: "ustaw", description: "Zmień ustawienie bota bez edycji pliku konfiguracyjnego", category: Category::Settings, module: "konfiguracja", permissions: ADMIN, cooldown_seconds: 2, example: "/ustaw klucz:anime-channel wartosc:123456789012345678", admin: true },
    CommandMeta { name: "ustawpoziom", description: "Ustaw poziom wybranego użytkownika", category: Category::Admin, module: "poziomy", permissions: ADMIN, cooldown_seconds: 2, example: "/ustawpoziom osoba:@uzytkownik poziom:10 tryb:oba", admin: true },
    CommandMeta { name: "wrapped", description: "Silly Wrapped — podsumowanie aktywności użytkownika", category: Category::Community, module: "wrapped", permissions: NONE, cooldown_seconds: 5, example: "/wrapped okres:this_month", admin: false },
    CommandMeta { name: "wrapped-admin", description: "Panel zarządzania systemem Silly Wrapped", category: Category::Admin, module: "wrapped", permissions: ADMIN, cooldown_seconds: 2, example: "/wrapped-admin akcja:status", admin: true },
    CommandMeta { name: "wyczysc", description: "Usuń wybraną liczbę wiadomości z kanału", category: Category::Moderation, module: "moderacja", permissions: MANAGE_MESSAGES, cooldown_seconds: 5, example: "/wyczysc ilosc:20", admin: false },
    CommandMeta { name: "wymiana", description: "Zaproponuj bezpieczną wymianę lub prezent postaci anime", category: Category::Anime, module: "kolekcja", permissions: NONE, cooldown_seconds: 5, example: "/wymiana uzytkownik:@uzytkownik", admin: false },
    CommandMeta { name: "wycisz", description: "Wycisz użytkownika na określony czas", category: Category::Moderation, module: "moderacja", permissions: MODERATE, cooldown_seconds: 2, example: "/wycisz osoba:@uzytkownik czas:10m powod:Spam", admin: false },
    CommandMeta { name: "wyrzuc", description: "Wyrzuć użytkownika z serwera", category: Category::Moderation, module: "moderacja", permissions: KICK, cooldown_seconds: 2, example: "/wyrzuc osoba:@uzytkownik powod:Nieprzestrzeganie regulaminu", admin: false },
    CommandMeta { name: "zapisz", description: "Zapisz wszystkie dane bota, aby nic nie zginęło", category: Category::Admin, module: "podstawowe", permissions: ADMIN, cooldown_seconds: 5, example: "/zapisz", admin: true },
    CommandMeta { name: "zaproszenia", description: "Pokaż statystyki zaproszeń użytkownika", category: Category::Community, module: "zaproszenia", permissions: NONE, cooldown_seconds: 2, example: "/zaproszenia uzytkownik:@uzytkownik", admin: false },
    CommandMeta { name: "Profil użytkownika", description: "Pokaż profil wybranego użytkownika", category: Category::Community, module: "profil", permissions: NONE, cooldown_seconds: 2, example: "Kliknij prawym → Aplikacje → Profil użytkownika", admin: false },
    CommandMeta { name: "Wyświetl ranking", description: "Pokaż kartę poziomu i ranking wybranego użytkownika", category: Category::Ranking, module: "poziomy", permissions: NONE, cooldown_seconds: 2, example: "Kliknij prawym → Aplikacje → Wyświetl ranking", admin: false },
    CommandMeta { name: "Historia moderacji", description: "Pokaż historię ostrzeżeń wybranego użytkownika", category: Category::Moderation, module: "moderacja", permissions: MODERATE, cooldown_seconds: 2, example: "Kliknij prawym → Aplikacje → Historia moderacji", admin: false },
    CommandMeta { name: "Szczegóły wiadomości", description: "Pokaż zapisane szczegóły wiadomości z logów", category: Category::Moderation, module: "logi", permissions: MODERATE, cooldown_seconds: 2, example: "Kliknij prawym na wiadomość → Aplikacje → Szczegóły wiadomości", admin: false },
    CommandMeta { name: "Historia edycji", description: "Pokaż historię edycji zapisanej wiadomości", category: Category::Moderation, module: "logi", permissions: MODERATE, cooldown_seconds: 2, example: "Kliknij prawym na wiadomość → Aplikacje → Historia edycji", admin: false },
];

pub fn meta(name: &str) -> Option<&'static CommandMeta> {
    COMMANDS.iter().find(|item| item.name == name)
}

pub fn permission_flags(names: &[&str]) -> Permissions {
    let mut flags = Permissions::empty();
    for name in names {
        flags |= match *name {
            "ADMINISTRATOR" => Permissions::ADMINISTRATOR,
            "MANAGE_GUILD" => Permissions::MANAGE_GUILD,
            "MANAGE_MESSAGES" => Permissions::MANAGE_MESSAGES,
            "MODERATE_MEMBERS" => Permissions::MODERATE_MEMBERS,
            "KICK_MEMBERS" => Permissions::KICK_MEMBERS,
            "BAN_MEMBERS" => Permissions::BAN_MEMBERS,
            _ => Permissions::empty(),
        };
    }
    flags
}

pub fn decorate(definition: CreateCommand<'static>, name: &str) -> CreateCommand<'static> {
    let Some(meta) = meta(name) else {
        return definition.dm_permission(false);
    };
    let is_context = meta.name.contains(' ') || meta.name.chars().any(|ch| ch.is_uppercase());
    let mut command = if is_context {
        definition.dm_permission(false)
    } else {
        definition.description(meta.description).dm_permission(false)
    };
    let flags = permission_flags(meta.permissions);
    if !flags.is_empty() {
        command = command.default_member_permissions(flags);
    }
    command
}

pub fn can_view(permissions: Permissions, meta: &CommandMeta) -> bool {
    if meta.permissions.is_empty() {
        return true;
    }
    if permissions.contains(Permissions::ADMINISTRATOR) {
        return true;
    }
    permissions.contains(permission_flags(meta.permissions))
}

pub fn permission_label(meta: &CommandMeta) -> String {
    if meta.permissions.is_empty() {
        "Wszyscy".to_string()
    } else {
        meta.permissions
            .iter()
            .map(|flag| match *flag {
                "ADMINISTRATOR" => "Administrator",
                "MANAGE_GUILD" => "Zarządzanie serwerem",
                "MANAGE_MESSAGES" => "Zarządzanie wiadomościami",
                "MODERATE_MEMBERS" => "Moderowanie członków",
                "KICK_MEMBERS" => "Wyrzucanie członków",
                "BAN_MEMBERS" => "Blokowanie członków",
                other => other,
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Clone, Debug)]
pub struct CommandHelp {
    pub name: String,
    pub description: String,
    pub category: Category,
    pub module: &'static str,
    pub example: &'static str,
    pub permissions: String,
    pub admin: bool,
    pub usages: Vec<String>,
}

fn option_hint(option: &Value) -> String {
    let name = option.get("name").and_then(Value::as_str).unwrap_or("opcja");
    let required = option
        .get("required")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let kind = option.get("type").and_then(Value::as_u64).unwrap_or(3);
    let name = match kind {
        4 => "liczba".to_string(),
        5 => "tak/nie".to_string(),
        6 => "użytkownik".to_string(),
        7 => "kanał".to_string(),
        8 => "rola".to_string(),
        _ => name.to_string(),
    };
    if required {
        format!("<{name}>")
    } else {
        format!("[{name}]")
    }
}

fn collect_options(options: &[Value], out: &mut Vec<String>) {
    for option in options {
        let kind = option.get("type").and_then(Value::as_u64).unwrap_or(3);
        if matches!(kind, 1 | 2) {
            if let Some(nested) = option.get("options").and_then(Value::as_array) {
                collect_options(nested, out);
            }
        } else {
            out.push(option_hint(option));
        }
    }
}

fn collect_usages(prefix: &str, options: &[Value], out: &mut Vec<String>) {
    let mut has_sub = false;
    for option in options {
        let kind = option.get("type").and_then(Value::as_u64).unwrap_or(3);
        let name = option.get("name").and_then(Value::as_str).unwrap_or("");
        if kind == 1 {
            has_sub = true;
            let mut params = Vec::new();
            if let Some(nested) = option.get("options").and_then(Value::as_array) {
                collect_options(nested, &mut params);
            }
            let suffix = if params.is_empty() {
                String::new()
            } else {
                format!(" {}", params.join(" "))
            };
            out.push(format!("/{prefix} {name}{suffix}"));
        } else if kind == 2 {
            has_sub = true;
            if let Some(group) = option.get("options").and_then(Value::as_array) {
                for sub in group {
                    let sub_name = sub.get("name").and_then(Value::as_str).unwrap_or("");
                    let mut params = Vec::new();
                    if let Some(nested) = sub.get("options").and_then(Value::as_array) {
                        collect_options(nested, &mut params);
                    }
                    let suffix = if params.is_empty() {
                        String::new()
                    } else {
                        format!(" {}", params.join(" "))
                    };
                    out.push(format!("/{prefix} {name} {sub_name}{suffix}"));
                }
            }
        }
    }
    if !has_sub {
        let mut params = Vec::new();
        collect_options(options, &mut params);
        let suffix = if params.is_empty() {
            String::new()
        } else {
            format!(" {}", params.join(" "))
        };
        out.push(format!("/{prefix}{suffix}"));
    }
}

pub fn help_catalog(definitions: &[CreateCommand<'static>]) -> Vec<CommandHelp> {
    let mut entries = Vec::new();
    for definition in definitions {
        let value = match serde_json::to_value(definition) {
            Ok(value) => value,
            Err(_) => continue,
        };
        let name = value
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if name.is_empty() {
            continue;
        }
        let meta = meta(&name);
        let category = meta.map(|item| item.category).unwrap_or(Category::Tools);
        let options = value
            .get("options")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut usages = Vec::new();
        if name.contains(' ') || name.chars().any(|ch| ch.is_uppercase()) {
            usages.push(format!("Menu kontekstowe: {name}"));
        } else {
            collect_usages(&name, &options, &mut usages);
        }
        let description = meta
            .map(|item| item.description.to_string())
            .or_else(|| {
                value
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        entries.push(CommandHelp {
            name,
            description,
            category,
            module: meta.map(|item| item.module).unwrap_or("ogolne"),
            example: meta
                .map(|item| item.example)
                .unwrap_or("Użyj komendy zgodnie z opisem."),
            permissions: meta
                .map(permission_label)
                .unwrap_or_else(|| "Wszyscy".to_string()),
            admin: meta.is_some_and(|item| item.admin),
            usages,
        });
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    entries
}

#[derive(Clone, Debug, Default)]
pub struct CommandStat {
    pub uses: u64,
    pub total_ms: u64,
    pub last_used: i64,
    pub errors: u64,
    pub denied: u64,
}

fn stats() -> &'static Mutex<HashMap<String, CommandStat>> {
    static STATS: OnceLock<Mutex<HashMap<String, CommandStat>>> = OnceLock::new();
    STATS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn record_command(name: &str, elapsed: Duration, error: bool) {
    let mut guard = stats().lock().unwrap_or_else(|e| e.into_inner());
    let entry = guard.entry(name.to_string()).or_default();
    entry.uses = entry.uses.saturating_add(1);
    entry.total_ms = entry.total_ms.saturating_add(elapsed.as_millis() as u64);
    entry.last_used = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    if error {
        entry.errors = entry.errors.saturating_add(1);
    }
    if guard.len() > 512 {
        guard.retain(|_, item| item.uses > 0);
    }
}

pub fn record_command_denied(name: &str) {
    let mut guard = stats().lock().unwrap_or_else(|e| e.into_inner());
    let entry = guard.entry(name.to_string()).or_default();
    entry.denied = entry.denied.saturating_add(1);
    entry.last_used = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    if guard.len() > 512 {
        guard.retain(|_, item| item.uses > 0 || item.denied > 0);
    }
}

pub fn stats_snapshot() -> HashMap<String, CommandStat> {
    stats()
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}
