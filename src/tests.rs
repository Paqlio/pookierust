use std::path::PathBuf;

use serde_json::json;

use crate::config::ConfigFile;
use crate::storage::levels::{LevelData, LevelEntry, xp_needed};
use crate::ui::{bar, parse_color, trim, trim_utf16};
use crate::utils::ship::{SPECIAL_PERCENT, is_special_pair, random_percent, ship_name};

fn temp_dir(label: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("pookierust-test-{label}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn ship_special_pair_detection() {
    let a = vec!["paqlio".to_string(), "Paqlio".to_string()];
    let b = vec!["maqio".to_string()];
    assert!(is_special_pair(&a, &b));
    assert!(is_special_pair(&b, &a));
    assert!(!is_special_pair(&["ala".to_string()], &["ola".to_string()]));
    assert_eq!(SPECIAL_PERCENT, 1000);
}

#[test]
fn ship_percent_in_range() {
    for _ in 0..1000 {
        let percent = random_percent();
        assert!((0..=100).contains(&percent));
    }
}

#[test]
fn ship_name_merges_halves() {
    assert_eq!(ship_name("Ala", "Ola"), "Alla");
    assert_eq!(ship_name("", "Ola"), "Ola");
    assert_eq!(ship_name("Ala", ""), "Ala");
    let name = ship_name("BardzoDlugieImieUzytkownika", "DrugieBardzoDlugieImie");
    assert!(name.chars().count() <= 24);
}

#[test]
fn level_math_and_level_up() {
    assert_eq!(xp_needed(1), 200);
    assert_eq!(xp_needed(10), 2000);
    let entry = LevelEntry::default();
    assert_eq!(entry.total(), 0);
    let dir = temp_dir("levels");
    let data = LevelData::new(dir.clone());
    assert_eq!(data.add_xp("123456789012345678", true, 250), 2);
    let entry = data.snapshot("123456789012345678").expect("entry");
    assert_eq!(entry.text_level, 2);
    assert_eq!(entry.text_xp, 50);
    assert_eq!(data.rank("123456789012345678"), [1, 1, 1]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn levels_binary_roundtrip() {
    let dir = temp_dir("levels-bin");
    let data = LevelData::new(dir.clone());
    data.add_xp("123456789012345678", true, 1000);
    data.add_xp("123456789012345678", false, 450);
    data.save();
    assert!(dir.join("levels.dat").exists());
    let loaded = LevelData::new(dir.clone());
    loaded.load();
    let entry = loaded.snapshot("123456789012345678").expect("loaded entry");
    assert_eq!(entry.text_level, 3);
    assert_eq!(entry.text_xp, 400);
    assert_eq!(entry.voice_level, 2);
    assert_eq!(entry.voice_xp, 250);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn levels_import_keeps_higher_values() {
    let dir = temp_dir("levels-import");
    let data = LevelData::new(dir.clone());
    data.set_state("123456789012345678", true, 5, 100);
    let mut incoming = std::collections::HashMap::new();
    incoming.insert(
        "123456789012345678".to_string(),
        LevelEntry {
            text_level: 3,
            text_xp: 999,
            voice_level: 10,
            voice_xp: 10,
        },
    );
    incoming.insert(
        "not-a-discord-id".to_string(),
        LevelEntry {
            text_level: 20,
            ..Default::default()
        },
    );
    assert_eq!(data.import_entries(incoming), 1);
    let entry = data.snapshot("123456789012345678").expect("entry");
    assert_eq!(entry.text_level, 5);
    assert_eq!(entry.voice_level, 10);
    assert!(data.has_any_xp());
    data.reset_levels("123456789012345678");
    assert_eq!(
        data.snapshot("123456789012345678")
            .expect("entry")
            .text_level,
        1
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn config_nested_get_set_and_save() {
    let dir = temp_dir("config");
    let path = dir.join("config.toml");
    let config = ConfigFile::new(path.clone());
    config.set_string("bot.status", "test");
    config.set_i64("web.port", 8085);
    config.set_bool("wrapped.enabled", false);
    config.set_string("branding.name", "Pookie");
    config.set_string("message-logs.channels.delete", "123456789012345678");
    config.save();
    let text = std::fs::read_to_string(&path).expect("read config.toml");
    assert!(text.contains("#  Pookie-chan"));
    assert!(text.contains("[discord.leveling]"));
    assert!(text.contains("delete = \"123456789012345678\""));
    let loaded = ConfigFile::new(path);
    assert_eq!(loaded.get_string("bot.status", ""), "test");
    assert_eq!(loaded.get_i32("web.port", 0), 8085);
    assert!(!loaded.get_bool("wrapped.enabled", true));
    assert_eq!(loaded.get_string("branding.name", ""), "Pookie");
    assert_eq!(
        loaded.get_string("message-logs.channels.delete", ""),
        "123456789012345678"
    );
    assert_eq!(loaded.get_string("missing.path", "fallback"), "fallback");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn config_migrates_legacy_yaml() {
    let dir = temp_dir("config-yaml");
    let yaml = "bot:\n  status: watching\n  log-channel: \"123456789012345678\"\ndiscord:\n  leveling:\n    text-xp: 7\nwrapped:\n  enabled: false\n  tracking:\n    ignored-channels:\n      - '111111111111111111'\n      - 222222222222222222\n";
    std::fs::write(dir.join("config.yml"), yaml).expect("write legacy");
    let config = ConfigFile::new(dir.join("config.toml"));
    assert_eq!(config.get_string("bot.status", ""), "watching");
    assert_eq!(
        config.get_string("bot.log-channel", ""),
        "123456789012345678"
    );
    assert_eq!(config.get_i32("discord.leveling.text-xp", 0), 7);
    assert!(!config.get_bool("wrapped.enabled", true));
    assert_eq!(
        config
            .get_string_list("wrapped.tracking.ignored-channels")
            .len(),
        2
    );
    assert!(dir.join("config.toml").exists());
    assert!(dir.join("config.yml.migrated").exists());
    assert!(!dir.join("config.yml").exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn config_migrates_legacy_json_and_merges_defaults() {
    let dir = temp_dir("config-json");
    let legacy = json!({
        "bot": { "status": "old-status", "verify-role": "1495723874564964432" },
        "discord": { "questions": { "hour": 15 } },
        "branding": { "name": "Stara Nazwa" },
        "extra-section": { "enabled": true }
    });
    std::fs::write(
        dir.join("config.json"),
        serde_json::to_string_pretty(&legacy).expect("serialize legacy"),
    )
    .expect("write legacy json");
    let config = ConfigFile::new(dir.join("config.toml"));
    assert_eq!(config.get_string("bot.status", ""), "old-status");
    assert_eq!(config.get_i32("discord.questions.hour", 0), 15);
    assert_eq!(config.get_string("branding.name", ""), "Stara Nazwa");
    assert_eq!(config.get_string("branding.primary-color", ""), "#EE266F");
    assert_eq!(config.get_i32("message-logs.max-file-mb", 0), 25);
    assert!(config.get_bool("extra-section.enabled", false));
    assert!(dir.join("config.toml").exists());
    assert!(dir.join("config.json.migrated").exists());
    assert!(!dir.join("config.json").exists());
    let text = std::fs::read_to_string(dir.join("config.toml")).expect("read migrated");
    assert!(text.contains("[bot]"));
    assert!(text.contains("status = \"old-status\""));
    assert!(text.contains(
        "# ============================================================================"
    ));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ui_helpers() {
    assert_eq!(parse_color("#EE266F", 0), 0xEE266F);
    assert_eq!(parse_color("invalid", 0x123456), 0x123456);
    assert_eq!(trim("abcdef", 4), "abc.");
    assert_eq!(trim("abc", 4), "abc");
    assert_eq!(trim_utf16("😀😀😀", 4), "😀.");
    assert!(bar(0.5).starts_with('█'));
    assert!(bar(0.5).ends_with("50%"));
}

#[test]
fn command_registry_matches_catalog() {
    let manager = crate::managers::commands::CommandManager::new();
    let names = manager.names();
    let mut expected = vec![
        "Historia edycji",
        "Historia moderacji",
        "Profil użytkownika",
        "Szczegóły wiadomości",
        "Wyświetl ranking",
        "anime",
        "anime-admin",
        "ankieta",
        "aukcje",
        "ban",
        "buziak",
        "dodaj-do-zgloszenia",
        "daily",
        "ekonomia-admin",
        "ekwipunek",
        "portfel",
        "przelew",
        "rynek",
        "sklep",
        "dodajxp",
        "dodajzaproszenia",
        "dopasowanie",
        "eksportpoziomy",
        "importlevelsy",
        "kolekcja",
        "kolekcja-admin",
        "kolekcjoner",
        "losuj",
        "wishlist",
        "komplement",
        "losowanie",
        "moneta",
        "ogloszenie",
        "ostrzez",
        "ostrzezenia",
        "panel",
        "panel-www",
        "ping",
        "pomoc",
        "postac",
        "profil",
        "propozycja",
        "ranking",
        "resetpoziomy",
        "resettydzien",
        "rzut",
        "statystyki",
        "statystyki-aktywnosci",
        "stopka",
        "top-zaproszen",
        "ustaw",
        "ustawpoziom",
        "wrapped",
        "wrapped-admin",
        "wycisz",
        "wyczysc",
        "wymiana",
        "wyrzuc",
        "zadania",
        "zapisz",
        "zaproszenia",
    ];
    expected.sort_unstable();
    assert_eq!(names, expected);
    assert_eq!(manager.definitions().len(), expected.len());
}

#[test]
fn command_registry_has_metadata_for_every_command() {
    use crate::commands::registry;
    let manager = crate::managers::commands::CommandManager::new();
    let definitions = manager.definitions();
    let catalog = registry::help_catalog(&definitions);
    for name in manager.names() {
        assert!(
            registry::meta(&name).is_some(),
            "brak metadanych w rejestrze dla /{name}"
        );
    }
    for entry in &catalog {
        assert!(
            !entry.description.trim().is_empty(),
            "brak opisu: {}",
            entry.name
        );
        assert!(
            !entry.description.contains("(Admin)"),
            "opis nie powinien zawierać dopisku (Admin): {}",
            entry.name
        );
        assert!(
            entry
                .description
                .chars()
                .any(|ch| "ąćęłńóśźżĄĆĘŁŃÓŚŹŻ".contains(ch)),
            "opis powinien mieć poprawną polszczyznę: {} -> {}",
            entry.name,
            entry.description
        );
    }
    let admin = definitions
        .iter()
        .filter_map(|definition| serde_json::to_value(definition).ok())
        .find(|value| value.get("name").and_then(|name| name.as_str()) == Some("anime-admin"))
        .expect("anime-admin definition");
    assert!(
        admin
            .get("default_member_permissions")
            .and_then(|value| value.as_str())
            .is_some_and(|value| !value.is_empty()),
        "anime-admin musi mieć domyślne uprawnienia Discord"
    );
    assert_eq!(
        definitions
            .iter()
            .filter_map(|definition| serde_json::to_value(definition).ok())
            .filter(|value| {
                value
                    .get("type")
                    .and_then(|kind| kind.as_u64())
                    .is_some_and(|kind| kind == 2 || kind == 3)
            })
            .count(),
        5,
        "oczekiwano 5 komend kontekstowych"
    );
}

#[test]
fn command_permissions_anime_structure_and_help_categories() {
    let manager = crate::managers::commands::CommandManager::new();
    let definitions = manager.definitions();
    let values: Vec<serde_json::Value> = definitions
        .iter()
        .filter_map(|definition| serde_json::to_value(definition).ok())
        .collect();
    let admin_commands = [
        "anime-admin",
        "ekonomia-admin",
        "kolekcja-admin",
        "wrapped-admin",
        "panel",
        "ustaw",
        "zapisz",
        "ustawpoziom",
        "dodajxp",
        "resetpoziomy",
        "resettydzien",
        "eksportpoziomy",
        "importlevelsy",
        "ogloszenie",
        "losowanie",
        "dodajzaproszenia",
        "dodaj-do-zgloszenia",
    ];
    for name in admin_commands {
        let value = values
            .iter()
            .find(|value| value.get("name").and_then(|n| n.as_str()) == Some(name))
            .unwrap_or_else(|| panic!("brak komendy {name}"));
        assert!(
            value
                .get("default_member_permissions")
                .and_then(|p| p.as_str())
                .is_some(),
            "komenda administracyjna /{name} musi mieć default_member_permissions"
        );
    }
    let anime = values
        .iter()
        .find(|value| value.get("name").and_then(|n| n.as_str()) == Some("anime"))
        .expect("anime");
    let options = anime
        .get("options")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let names: Vec<String> = options
        .iter()
        .filter_map(|option| {
            option
                .get("name")
                .and_then(|n| n.as_str())
                .map(str::to_string)
        })
        .collect();
    for expected in [
        "panel",
        "premiery",
        "szukaj",
        "popularne",
        "obserwowane",
        "polec",
    ] {
        assert!(
            names.iter().any(|name| name == expected),
            "brak /anime {expected}"
        );
    }
    assert!(
        !names.iter().any(|name| name == "admin"),
        "/anime nie może zawierać grupy admin"
    );
    fn check_descriptions(value: &serde_json::Value) {
        if let Some(description) = value.get("description").and_then(|v| v.as_str()) {
            assert!(
                !description.contains("(Admin)"),
                "opis z dopiskiem (Admin): {description}"
            );
        }
        if let Some(options) = value.get("options").and_then(|v| v.as_array()) {
            for option in options {
                check_descriptions(option);
            }
        }
    }
    for value in &values {
        check_descriptions(value);
    }
    let catalog = crate::commands::registry::help_catalog(&definitions);
    let categories: std::collections::HashSet<_> =
        catalog.iter().map(|entry| entry.category).collect();
    for category in crate::commands::registry::Category::ALL {
        assert!(
            categories.contains(&category),
            "kategoria pomocy bez komend: {}",
            category.label()
        );
    }
}

#[test]
fn module_registry_has_unique_names_and_expected_core_modules() {
    let manager = crate::managers::modules::ModuleManager::new();
    let names = manager.names();
    let unique: std::collections::HashSet<_> = names.iter().collect();
    assert_eq!(
        names.len(),
        unique.len(),
        "duplicate module names: {names:?}"
    );
    for required in [
        "poziomy",
        "pytanie dnia",
        "panel www",
        "wrapped scheduler",
        "analityka",
        "automod",
    ] {
        assert!(
            names.iter().any(|name| name == required),
            "missing module {required}"
        );
    }
    assert!(names.iter().any(|name| name == "panel www"));
}

#[test]
fn png_renderers_produce_valid_images() {
    let _ = crate::state::init_state(temp_dir("render"));
    let ship = crate::ui::card::render_ship("Ala", "Ola", 87, None, None);
    assert!(ship.starts_with(&[0x89, b'P', b'N', b'G']));
    let rank = crate::ui::card::render_rank("Ala", "ala", 3, 120, 2, 40, 1, 1, 1, None);
    assert!(rank.starts_with(&[0x89, b'P', b'N', b'G']));
    let welcome = crate::ui::card::render_welcome("Ala", "ala", 42, 1_700_000_000, None);
    assert!(welcome.starts_with(&[0x89, b'P', b'N', b'G']));
    let wrapped = crate::ui::card::render_wrapped(
        "Wrapped",
        "Okres",
        &[("Wiadomości".to_string(), "100".to_string())],
        "Stopka",
        640,
        360,
    );
    assert!(wrapped.starts_with(&[0x89, b'P', b'N', b'G']));
    let chart = crate::ui::charts::horizontal_bars("Top", &[("Naruto".to_string(), 10.0)], "XP");
    assert!(chart.starts_with(&[0x89, b'P', b'N', b'G']));
    let season = crate::ui::card::render_season_chart(
        &[
            ("Test Anime".to_string(), 85),
            ("Drugi Tytul".to_string(), 0),
        ],
        "Zima",
        2024,
        &[None, None],
    );
    assert!(season.starts_with(&[0x89, b'P', b'N', b'G']));
    let period =
        crate::storage::analytics::AnalyticsPeriod::resolve(Some("this_month"), None, None);
    let snapshot = crate::storage::analytics::AnalyticsSnapshot::new("1", period, "2026-01-01");
    let user_card =
        crate::ui::wrapped::render_user_card("Ala", None, &snapshot, "Nowy bywalec", "", "");
    assert!(user_card.starts_with(&[0x89, b'P', b'N', b'G']));
    let server_card =
        crate::ui::wrapped::render_server_card("Serwer", None, &snapshot, None, &[], &[], &[]);
    assert!(server_card.starts_with(&[0x89, b'P', b'N', b'G']));
    let channels = crate::ui::wrapped::render_channel_stats_card(
        &[],
        &std::collections::HashMap::new(),
        false,
        900,
        520,
    );
    assert!(channels.starts_with(&[0x89, b'P', b'N', b'G']));
    let top_users = crate::ui::wrapped::render_top_users_card(&[], &[], &[], "Top", 900, 620);
    assert!(top_users.starts_with(&[0x89, b'P', b'N', b'G']));
    let postac = crate::ui::card::render_postac_card(
        "Satoru Gojou",
        "五条 悟",
        "Jujutsu Kaisen",
        40449,
        127691,
        None,
    );
    assert!(postac.starts_with(&[0x89, b'P', b'N', b'G']));
    let collection = crate::ui::card::render_collection_card(
        "Satoru Gojou",
        "五条 悟",
        "Jujutsu Kaisen",
        "legendary",
        5,
        40449,
        8100,
        127691,
        "DOSTĘPNA",
        None,
        None,
        None,
    );
    assert!(collection.starts_with(&[0x89, b'P', b'N', b'G']));
}

#[test]
fn collection_limits_claims_pity_and_trades() {
    use crate::storage::collection as c;
    let _ = crate::state::init_state(temp_dir("collection_test"));
    let guild = "999000111222333444";
    let a = "111000111222333444";
    let b = "222000111222333444";
    let settings = c::CollectionSettings::default();
    assert!(settings.validate().is_empty());
    let chars = vec![
        c::CharacterRow {
            character_id: 900000001,
            name: "Testowa Postać A".into(),
            native_name: String::new(),
            image: String::new(),
            site_url: "https://anilist.co/character/900000001".into(),
            description: "Opis testowy".into(),
            favourites: 25000,
            gender: "Female".into(),
            has_anime: true,
            has_manga: false,
            series: "Testowa Seria".into(),
            series_json: vec!["Testowa Seria".into()],
            rarity: "legendary".into(),
            value: 6500,
            updated_at: 1,
            blocked: false,
        },
        c::CharacterRow {
            character_id: 900000002,
            name: "Testowa Postać B".into(),
            native_name: String::new(),
            image: String::new(),
            site_url: "https://anilist.co/character/900000002".into(),
            description: String::new(),
            favourites: 100,
            gender: "Male".into(),
            has_anime: true,
            has_manga: false,
            series: "Testowa Seria".into(),
            series_json: vec!["Testowa Seria".into()],
            rarity: "common".into(),
            value: 110,
            updated_at: 1,
            blocked: false,
        },
    ];
    let _ = c::upsert_characters(&chars);
    let now = 1_800_000_000;
    let roll1 = "test-roll-1";
    let req = c::CreateRollRequest {
        roll_id: roll1,
        guild_id: guild,
        channel_id: "333000111222333444",
        user_id: a,
        character_id: 900000001,
        rarity: "legendary",
        filter_type: "all",
        settings: &settings,
        replace_roll_id: None,
        price: 500,
        price_version: 1,
    };
    let limits = c::create_roll(req, now).expect("roll");
    assert_eq!(limits.max, 10);
    assert_eq!(limits.remaining, 9);
    let active_blocked = c::create_roll(
        c::CreateRollRequest {
            roll_id: "test-roll-dup",
            guild_id: guild,
            channel_id: "333000111222333444",
            user_id: a,
            character_id: 900000002,
            rarity: "common",
            filter_type: "all",
            settings: &settings,
            replace_roll_id: None,
            price: 100,
            price_version: 1,
        },
        now + 4,
    );
    assert!(active_blocked.is_err());
    // Dwie osoby jednocześnie próbują przejąć tę samą kartę.
    let g1 = guild.to_string();
    let a1 = a.to_string();
    let g2 = guild.to_string();
    let b2 = b.to_string();
    let h1 = std::thread::spawn(move || {
        c::claim_character(
            &g1,
            &a1,
            "test-roll-1",
            &c::CollectionSettings::default(),
            now + 20,
        )
    });
    let h2 = std::thread::spawn(move || {
        c::claim_character(
            &g2,
            &b2,
            "test-roll-1",
            &c::CollectionSettings::default(),
            now + 20,
        )
    });
    let r1 = h1.join().expect("thread 1");
    let r2 = h2.join().expect("thread 2");
    let claimed = matches!(r1, c::ClaimOutcome::Claimed { .. }) as u8
        + matches!(r2, c::ClaimOutcome::Claimed { .. }) as u8;
    assert_eq!(claimed, 1, "dokładnie jedna osoba może przejąć postać");
    let owner = c::owner_of(guild, 900000001).expect("owner");
    assert!(owner.0 == a || owner.0 == b);
    let (entries_a, summary_a) = c::collection_entries(guild, a, "value", "");
    let (entries_b, summary_b) = c::collection_entries(guild, b, "value", "");
    assert_eq!(summary_a.count + summary_b.count, 1);
    assert!(summary_a.total_value + summary_b.total_value >= 110);
    // Pity
    let mut avail = std::collections::HashMap::new();
    for rarity in ["common", "uncommon", "rare", "epic", "legendary"] {
        avail.insert(rarity, 5usize);
    }
    assert!(matches!(
        c::pick_rarity(&settings, 29, 0, &avail),
        Some("epic" | "legendary")
    ));
    assert_eq!(c::pick_rarity(&settings, 0, 99, &avail), Some("legendary"));
    // Wymiana: najpierw druga postać trafia do drugiego użytkownika.
    let _ = c::create_roll(
        c::CreateRollRequest {
            roll_id: "test-roll-2",
            guild_id: guild,
            channel_id: "333000111222333444",
            user_id: b,
            character_id: 900000002,
            rarity: "common",
            filter_type: "all",
            settings: &settings,
            replace_roll_id: None,
            price: 100,
            price_version: 1,
        },
        now + 100,
    )
    .expect("roll 2");
    let owner_a = owner.0.clone();
    let other = if owner_a == a { b } else { a };
    let second_owner = b;
    let _ = second_owner;
    let claim = c::claim_character(guild, other, "test-roll-2", &settings, now + 120);
    assert!(matches!(claim, c::ClaimOutcome::Claimed { .. }));
    let trade = c::trade_create(guild, &owner_a, other, 0, 0, now + 200).expect("trade");
    assert!(c::trade_add_items(&trade.id, &owner_a, "offer", &[900000001]).is_ok());
    assert!(c::trade_add_items(&trade.id, other, "request", &[900000002]).is_ok());
    let sent = c::trade_send(&trade.id, &owner_a, now + 201).expect("send");
    assert_eq!(sent.status, "pending");
    assert!(matches!(
        c::trade_target_accept(&trade.id, other, now + 202),
        c::TradeActionOutcome::Updated(..)
    ));
    let done = c::trade_finalize(&trade.id, &owner_a, now + 203).expect("finalize");
    assert_eq!(done.status, "completed");
    assert_eq!(c::owner_of(guild, 900000001).expect("owner").0, other);
    assert_eq!(c::owner_of(guild, 900000002).expect("owner").0, owner_a);
    let _ = entries_a;
    let _ = entries_b;
    let _ = summary_b;
}

#[test]
fn analytics_period_resolution_and_previous() {
    use crate::storage::analytics::AnalyticsPeriod;
    use chrono::Datelike;
    let today = AnalyticsPeriod::resolve(Some("today"), None, None);
    assert_eq!(today.start, crate::storage::analytics::warsaw_today());
    assert!(today.is_current());
    let custom = AnalyticsPeriod::resolve(None, Some(2), Some(2024));
    assert_eq!(custom.start.to_string(), "2024-02-01");
    assert_eq!(custom.end_exclusive.to_string(), "2024-03-01");
    let previous = custom.previous().expect("previous month");
    assert_eq!(previous.start.to_string(), "2024-01-01");
    let week = AnalyticsPeriod::resolve(Some("this_week"), None, None);
    assert_eq!(week.start.weekday(), chrono::Weekday::Mon);
    let all = AnalyticsPeriod::resolve(Some("all"), None, None);
    assert_eq!(all.previous(), None);
}

#[test]
fn custom_command_validation_rules() {
    let mut command = crate::models::CustomCommand {
        guild_id: "123456789012345678".to_string(),
        name: "pogoda".to_string(),
        response: "Dzisiaj jest slonecznie!".to_string(),
        cooldown_seconds: 5,
        ..Default::default()
    };
    assert!(crate::events::custom_commands::validate_command(&mut command).is_ok());
    let mut invalid = crate::models::CustomCommand {
        guild_id: "123456789012345678".to_string(),
        name: "Zły Nazwa!".to_string(),
        response: String::new(),
        ..Default::default()
    };
    assert!(crate::events::custom_commands::validate_command(&mut invalid).is_err());
}

#[test]
fn message_log_database_initializes_java_schema() {
    let dir = temp_dir("message-logs");
    let db = crate::logs::database::MessageLogDatabase::new(dir.join("message-logs.db"))
        .expect("open message log database");
    assert_eq!(db.total_attachment_bytes().expect("attachment bytes"), 0);
    assert!(dir.join("message-logs.db").exists());
    let connection = rusqlite::Connection::open(dir.join("message-logs.db")).expect("open sqlite");
    let tables: Vec<String> = connection
        .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
        .expect("query tables")
        .query_map([], |row| row.get(0))
        .expect("map tables")
        .filter_map(Result::ok)
        .collect();
    for table in [
        "messages",
        "message_versions",
        "message_attachments",
        "message_log_events",
    ] {
        assert!(
            tables.iter().any(|name| name == table),
            "missing table {table}"
        );
    }
    let version: i32 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("schema version");
    assert_eq!(version, 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn config_validation_reports_invalid_values() {
    let settings = crate::config::Settings {
        wrapped_timezone: "Zla/Strefa".into(),
        brand_primary: "red".into(),
        web_port: 0,
        log_level: "verbose".into(),
        ..Default::default()
    };
    let issues = settings.validate();
    assert!(issues.len() >= 4, "issues: {issues:?}");
    assert!(crate::config::Settings::default().validate().is_empty());
}

#[test]
fn metrics_histogram_reports_percentiles() {
    let histogram = crate::metrics::Histogram::new();
    for ms in 1..=100u64 {
        histogram.record(std::time::Duration::from_millis(ms));
    }
    let snapshot = histogram.snapshot();
    assert_eq!(snapshot["count"], 100);
    let p50 = snapshot["p50Ms"].as_f64().unwrap_or(0.0);
    let p95 = snapshot["p95Ms"].as_f64().unwrap_or(0.0);
    let p99 = snapshot["p99Ms"].as_f64().unwrap_or(0.0);
    assert!(p50 > 0.0 && p50 <= p95 && p95 <= p99);
    assert!(snapshot["maxMs"].as_f64().unwrap_or(0.0) >= 99.0);
}

#[test]
fn json_data_roundtrip() {
    #[derive(Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Sample {
        value: i32,
    }
    let dir = temp_dir("json-data");
    let path = dir.join("sample.json");
    let data: crate::storage::JsonData<Sample> = crate::storage::JsonData::new(path.clone());
    data.load();
    data.write(|s| s.value = 42);
    assert!(data.needs_save());
    data.save();
    assert!(!data.needs_save());
    let loaded: crate::storage::JsonData<Sample> = crate::storage::JsonData::new(path);
    loaded.load();
    assert_eq!(loaded.read(|s| s.value), 42);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn atomic_write_concurrent_saves_preserve_data() {
    use std::sync::Arc;
    let dir = temp_dir("atomic-write");
    let target = dir.join("data.json");
    crate::storage::json::atomic_write(&target, b"initial").expect("write");
    let data = Arc::new(crate::storage::JsonData::<
        std::collections::BTreeMap<String, i64>,
    >::new(dir.join("concurrent.json")));
    data.load();
    let mut handles = Vec::new();
    for worker in 0..4i64 {
        let data = data.clone();
        handles.push(std::thread::spawn(move || {
            for step in 0..25i64 {
                data.write(|map| {
                    map.insert(format!("w{worker}-{step}"), worker * 100 + step);
                });
                let _ = data.save();
            }
        }));
    }
    for handle in handles {
        handle.join().expect("worker");
    }
    let loaded: crate::storage::JsonData<std::collections::BTreeMap<String, i64>> =
        crate::storage::JsonData::new(dir.join("concurrent.json"));
    loaded.load();
    let count = loaded.read(|map| map.len());
    assert_eq!(count, 100);
    let leftovers = std::fs::read_dir(&dir)
        .expect("read dir")
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
        .count();
    assert_eq!(leftovers, 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ssrf_validation_rejects_private_and_metadata_targets() {
    for url in [
        "http://localhost/",
        "http://127.0.0.1/",
        "http://10.0.0.1/",
        "http://172.16.0.1/",
        "http://192.168.1.1/",
        "http://169.254.169.254/latest/meta-data/",
        "http://100.64.0.1/",
        "http://[::1]/",
        "http://[fe80::1]/",
        "http://[fc00::1]/",
        "http://[::ffff:127.0.0.1]/",
        "http://metadata.google.internal/",
        "http://2130706433/",
    ] {
        assert!(
            crate::utils::http::validate(url).is_err(),
            "should reject {url}"
        );
    }
    assert!(crate::utils::http::validate("https://example.com/image.png").is_ok());
    assert!(crate::utils::http::validate("https://discord.com/api/v10/users/@me").is_ok());
}

#[test]
fn message_log_database_persists_and_migrates_schema() {
    let dir = temp_dir("message-logs-migrate");
    let path = dir.join("message-logs.db");
    {
        let connection = rusqlite::Connection::open(&path).expect("open legacy sqlite");
        connection
            .execute_batch(
                "CREATE TABLE legacy_marker(value TEXT);\
                 INSERT INTO legacy_marker(value) VALUES ('keep');",
            )
            .expect("legacy schema");
    }
    let db = crate::logs::database::MessageLogDatabase::new(&path).expect("open database");
    let snapshot = crate::logs::snapshot::MessageSnapshot {
        message_id: "123".into(),
        guild_id: "456".into(),
        channel_id: "789".into(),
        author_id: "1".into(),
        author_name: "Test".into(),
        content: "hello".into(),
        created_at: 1,
        edited_at: 1,
        ..Default::default()
    };
    db.save_message(&snapshot).expect("save message");
    assert_eq!(db.versions("456", "999").expect("versions").len(), 0);
    drop(db);
    let reopened = crate::logs::database::MessageLogDatabase::new(&path).expect("reopen");
    let stored = reopened
        .find_message("456", "123")
        .expect("find")
        .expect("stored");
    assert_eq!(stored.snapshot.content, "hello");
    drop(reopened);
    let connection = rusqlite::Connection::open(&path).expect("open sqlite");
    let version: i32 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("version");
    assert_eq!(version, 1);
    let marker: String = connection
        .query_row("SELECT value FROM legacy_marker", [], |row| row.get(0))
        .expect("legacy marker");
    assert_eq!(marker, "keep");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn event_manager_routes_by_kind() {
    let manager = crate::managers::events::EventManager::new();
    assert!(manager.count() > 0);
    assert!(manager.route_count(crate::core::EventKind::Ready) > 0);
    assert!(manager.route_count(crate::core::EventKind::Message) > 0);
    assert_eq!(manager.route_count(crate::core::EventKind::Other), 0);
}

#[test]
fn command_definitions_hash_is_deterministic() {
    let manager = crate::managers::commands::CommandManager::new();
    let definitions = manager.definitions();
    let first = crate::definitions_hash(&definitions);
    let second = crate::definitions_hash(&manager.definitions());
    assert_eq!(first, second);
    assert_eq!(first.len(), 64);
    let serialized = serde_json::to_value(&definitions).unwrap_or_default();
    assert!(serialized.to_string().contains("description"));
    assert!(serialized.to_string().contains("options"));
}

#[test]
fn economy_invariants_transfer_daily_idempotency_and_purchase() {
    use crate::storage::collection as c;
    use crate::storage::economy as e;
    let _ = crate::state::init_state(temp_dir("economy_test"));
    let guild = "777000111222333444";
    let a = "777000111222333445";
    let b = "777000111222333446";
    let settings = e::EconomySettings {
        starting_balance: 500,
        max_balance: 1_000_000,
        ..Default::default()
    };
    e::save_settings(guild, &settings).expect("settings");
    let wallet_a = e::get_wallet(guild, a).expect("wallet a");
    let wallet_b = e::get_wallet(guild, b).expect("wallet b");
    assert_eq!(wallet_a.cash, 500);
    assert_eq!(wallet_b.cash, 500);
    let before_supply = wallet_a.net_worth + wallet_b.net_worth;
    let tx = e::transfer(
        guild,
        a,
        b,
        120,
        "test",
        "Przelew testowy",
        "test-transfer-1",
    )
    .expect("transfer");
    assert_eq!(tx.amount, -120);
    let wallet_a = e::get_wallet(guild, a).unwrap();
    let wallet_b = e::get_wallet(guild, b).unwrap();
    assert_eq!(wallet_a.cash, 380);
    assert_eq!(wallet_b.cash, 620);
    assert_eq!(
        wallet_a.net_worth + wallet_b.net_worth,
        before_supply,
        "przelew nie może tworzyć pieniędzy"
    );
    assert!(matches!(
        e::transfer(guild, a, b, 120, "test", "Duplikat", "test-transfer-1"),
        Err(e::EconomyError::TransactionAlreadyProcessed)
    ));
    assert!(matches!(
        e::withdraw(
            guild,
            a,
            999_999,
            e::KIND_PURCHASE,
            "test",
            "Za dużo",
            "withdraw-too-much",
            json!({})
        ),
        Err(e::EconomyError::InsufficientFunds { .. })
    ));
    assert!(matches!(
        e::deposit(guild, a, 0, e::KIND_TEXT, "test", "Zero", "zero", json!({})),
        Err(e::EconomyError::InvalidAmount)
    ));
    assert!(matches!(
        e::deposit(
            guild,
            a,
            i64::MAX,
            e::KIND_ADMIN_GRANT,
            "test",
            "Overflow",
            "overflow",
            json!({})
        ),
        Err(e::EconomyError::LimitExceeded(_))
    ));
    let (reward, streak, _) = e::claim_daily(guild, a, 1_800_000_000).expect("daily");
    assert_eq!((reward, streak), (100, 1));
    assert!(
        e::claim_daily(guild, a, 1_800_000_100).is_err(),
        "druga nagroda tego samego dnia musi być zablokowana"
    );
    let (reward2, streak2, _) = e::claim_daily(guild, a, 1_800_000_000 + 86_400).expect("daily 2");
    assert_eq!((reward2, streak2), (110, 2));
    let wallet_before = e::get_wallet(guild, a).unwrap().cash;
    let reservation = e::reserve(guild, a, 50, "test", "Rezerwacja", "reserve-1").expect("reserve");
    assert_eq!(e::get_wallet(guild, a).unwrap().cash, wallet_before - 50);
    e::release_reservation(guild, &reservation, "release-1").expect("release");
    assert_eq!(e::get_wallet(guild, a).unwrap().cash, wallet_before);
    // Integracja z Anime Collection: zakup postaci za monety.
    let _ = c::upsert_characters(&[c::CharacterRow {
        character_id: 910000001,
        name: "Ekonomiczna Postać".into(),
        native_name: String::new(),
        image: String::new(),
        site_url: "https://anilist.co/character/910000001".into(),
        description: String::new(),
        favourites: 10_000,
        gender: "Female".into(),
        has_anime: true,
        has_manga: false,
        series: "Test".into(),
        series_json: vec!["Test".into()],
        rarity: "rare".into(),
        value: 700,
        updated_at: 1,
        blocked: false,
    }]);
    let now = 1_800_000_000 + 2 * 86_400;
    let roll_id = "economy-purchase-roll";
    c::create_roll(
        c::CreateRollRequest {
            roll_id,
            guild_id: guild,
            channel_id: "777000111222333447",
            user_id: b,
            character_id: 910000001,
            rarity: "rare",
            filter_type: "all",
            settings: &c::CollectionSettings::default(),
            replace_roll_id: None,
            price: 200,
            price_version: 1,
        },
        now,
    )
    .expect("roll");
    // nieudany zakup przy braku środków nie zabiera pieniędzy ani postaci
    let target_user = "777000111222333448";
    let _ = e::get_wallet(guild, target_user).expect("poor wallet");
    let _ = e::withdraw(
        guild,
        target_user,
        500,
        e::KIND_ADMIN_REMOVE,
        "test",
        "Wyczerpanie salda",
        "poor-withdraw",
        json!({}),
    );
    let poor = e::purchase_character_offer(guild, target_user, roll_id, now + 30);
    assert!(matches!(
        poor,
        e::CharacterPurchaseOutcome::InsufficientFunds { .. }
    ));
    let buyer_before = e::get_wallet(guild, b).unwrap().cash;
    let outcome = e::purchase_character_offer(guild, b, roll_id, now + 30);
    assert!(matches!(
        outcome,
        e::CharacterPurchaseOutcome::Bought { price: 200, .. }
    ));
    assert_eq!(e::get_wallet(guild, b).unwrap().cash, buyer_before - 200);
    assert_eq!(c::owner_of(guild, 910000001).expect("owner").0, b);
    assert!(matches!(
        e::purchase_character_offer(guild, a, roll_id, now + 31),
        e::CharacterPurchaseOutcome::AlreadyClaimed
            | e::CharacterPurchaseOutcome::AlreadyOwned { .. }
    ));
    let ledger = e::get_transactions(guild, b, 20);
    assert!(
        ledger
            .iter()
            .any(|row| row.kind == e::KIND_PURCHASE && row.amount == -200)
    );
    let data = e::dashboard_data(guild);
    assert!(
        data.get("stats")
            .and_then(|s| s.get("transactionCount"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            > 0
    );
}

#[test]
fn progression_inventory_auction_quest_integration() {
    use crate::storage::collection as c;
    use crate::storage::economy as e;
    use crate::storage::progression as p;
    use serde_json::json;
    let _ = crate::state::init_state(temp_dir("progression_test"));
    let guild = "888777666555444333";
    let u1 = "888777666555444334";
    let u2 = "888777666555444335";
    let u3 = "888777666555444336";
    let now = 2_100_000_000i64;

    let eco_settings = e::EconomySettings {
        starting_balance: 1000,
        max_balance: 1_000_000_000,
        ..Default::default()
    };
    e::save_settings(guild, &eco_settings).expect("economy settings");
    let _ = e::get_wallet(guild, u1).expect("wallet u1");
    let _ = e::get_wallet(guild, u2).expect("wallet u2");
    p::save_auction_settings(guild, &p::AuctionSettings::default()).expect("auction settings");
    let qs = p::QuestSettings {
        easy_count: 1,
        medium_count: 0,
        hard_count: 0,
        mode: "manual".into(),
        ..Default::default()
    };
    p::save_quest_settings(guild, &qs).expect("quest settings");
    // --- item definitions + validation
    let mut booster = p::ItemDefinition {
        id: "test_booster_888".into(),
        name: "Testowy Booster XP".into(),
        description: "Test".into(),
        category: "booster".into(),
        item_type: "booster".into(),
        rarity: "uncommon".into(),
        image: String::new(),
        emoji: "⚡".into(),
        max_stack: 10,
        base_price: 100,
        sellable: true,
        tradeable: true,
        auctionable: true,
        usable: true,
        equippable: false,
        removable: true,
        expires_seconds: 0,
        requirements: json!({}),
        effects: json!([{"type":"GRANT_XP_BOOST","value":0.5,"duration":3600}]),
        metadata: json!({}),
        active: true,
        version: 1,
    };
    p::validate_definition(&booster).expect("valid booster");
    let saved = p::save_definition(guild, &booster, now).expect("save booster");
    assert_eq!(saved.version, 1);
    booster.description = "Test v2".into();
    let saved2 = p::save_definition(guild, &booster, now + 1).expect("save booster v2");
    assert_eq!(saved2.version, 2);
    let mut bad = booster.clone();
    bad.id = "Zły ID!".into();
    assert!(p::validate_definition(&bad).is_err());
    let mut bad_effect = booster.clone();
    bad_effect.id = "bad_effect_888".into();
    bad_effect.effects = json!([{"type":"EXECUTE_SQL","value":1}]);
    assert!(p::validate_definition(&bad_effect).is_err());

    let unique = p::ItemDefinition {
        id: "test_unique_888".into(),
        name: "Unikalny Test".into(),
        description: "Unikalny przedmiot".into(),
        category: "collectible".into(),
        item_type: "collectible".into(),
        rarity: "epic".into(),
        image: String::new(),
        emoji: "💎".into(),
        max_stack: 1,
        base_price: 500,
        sellable: true,
        tradeable: true,
        auctionable: true,
        usable: false,
        equippable: false,
        removable: true,
        expires_seconds: 0,
        requirements: json!({}),
        effects: json!([]),
        metadata: json!({}),
        active: true,
        version: 1,
    };
    p::save_definition(guild, &unique, now).expect("save unique");

    let reward_item = p::ItemDefinition {
        id: "test_reward_item_888".into(),
        name: "Nagroda Testowa".into(),
        description: "Stackowalna nagroda".into(),
        category: "material".into(),
        item_type: "material".into(),
        rarity: "rare".into(),
        image: String::new(),
        emoji: "🎁".into(),
        max_stack: 99,
        base_price: 20,
        sellable: true,
        tradeable: true,
        auctionable: true,
        usable: false,
        equippable: false,
        removable: true,
        expires_seconds: 0,
        requirements: json!({}),
        effects: json!([]),
        metadata: json!({}),
        active: true,
        version: 1,
    };
    p::save_definition(guild, &reward_item, now).expect("save reward item");
    // --- inventory: grant, stack, reserve, release, use, transfer, sell
    p::admin_grant_item(guild, u1, "test_booster_888", 3, "admin", "Test grant", now)
        .expect("grant booster");
    let inv = p::inventory(guild, u1);
    assert_eq!(
        inv.iter()
            .find(|i| i.id == "test_booster_888")
            .map(|i| i.quantity),
        Some(3)
    );
    let res = p::reserve_items(
        guild,
        u1,
        "test_booster_888",
        2,
        "test",
        "ref-1",
        now + 3600,
        now,
    )
    .expect("reserve");
    let item = p::inventory(guild, u1)
        .into_iter()
        .find(|i| i.id == "test_booster_888")
        .unwrap();
    assert_eq!(item.reserved, 2);
    assert_eq!(item.available, 1);
    assert!(
        p::remove_item(
            guild,
            u1,
            "test_booster_888",
            2,
            "test",
            "za dużo",
            "x",
            now
        )
        .is_err()
    );
    p::release_item_reservation(&res, now).expect("release");
    assert_eq!(p::available_quantity(guild, u1, "test_booster_888"), 3);
    p::use_item(guild, u1, "test_booster_888", 1, now).expect("use booster");
    assert_eq!(p::available_quantity(guild, u1, "test_booster_888"), 2);
    assert!((p::xp_multiplier(guild, u1) - 1.5).abs() < 0.001);
    assert!(!p::active_effects(guild, u1).is_empty());
    p::use_item(guild, u1, "test_booster_888", 1, now + 10).expect("use booster again");
    let effects = p::active_effects(guild, u1);
    let boost = effects
        .iter()
        .find(|(_, t, _, _, _, _)| t == "GRANT_XP_BOOST")
        .expect("boost effect");
    assert!(
        boost.5 > now + 3600,
        "przedłużenie czasu działania boostera"
    );
    p::transfer_item(guild, u1, u2, "test_booster_888", 1, now + 20).expect("transfer");
    assert_eq!(p::available_quantity(guild, u1, "test_booster_888"), 0);
    assert_eq!(p::available_quantity(guild, u2, "test_booster_888"), 1);
    let cash_before_sell = e::get_wallet(guild, u2).unwrap().cash;
    let (_, sell_price) =
        p::sell_item(guild, u2, "test_booster_888", 1, now + 30).expect("sell item");
    assert_eq!(sell_price, 50);
    assert_eq!(
        e::get_wallet(guild, u2).unwrap().cash,
        cash_before_sell + 50
    );
    assert_eq!(p::available_quantity(guild, u2, "test_booster_888"), 0);
    // --- auction: reserve, bid, anti-sniping, settlement, idempotency
    p::admin_grant_item(guild, u1, "test_unique_888", 1, "admin", "Test unique", now)
        .expect("grant unique");
    let auction = p::create_auction_item(
        guild,
        u1,
        "test_unique_888",
        1,
        100,
        0,
        300,
        10080,
        now + 100,
    )
    .expect("create auction");
    assert_eq!(p::available_quantity(guild, u1, "test_unique_888"), 0);
    let u2_cash_before = e::get_wallet(guild, u2).unwrap().cash;
    match p::place_bid(&auction.id, u2, 100, 0, now + 110) {
        p::BidOutcome::Placed { price, leader, .. } => {
            assert_eq!(price, 100);
            assert_eq!(leader, u2);
        }
        other => panic!("bid failed: {other:?}"),
    }
    let wallet_u2 = e::get_wallet(guild, u2).unwrap();
    assert_eq!(wallet_u2.cash, u2_cash_before - 100);
    assert_eq!(wallet_u2.reserved, 100);
    assert!(
        matches!(
            p::place_bid(&auction.id, u1, 120, 0, now + 120),
            p::BidOutcome::Error(_)
        ),
        "nie można licytować własnej aukcji"
    );
    // anti-sniping: oferta w ostatnich 60 s przedłuża aukcję
    let before_ends = p::auction_get(&auction.id).unwrap().ends_at;
    match p::place_bid(&auction.id, u2, 110, 150, before_ends - 30) {
        p::BidOutcome::Placed { price, .. } => assert_eq!(price, 110),
        other => panic!("raise failed: {other:?}"),
    }
    let after = p::auction_get(&auction.id).unwrap();
    assert_eq!(after.ends_at, before_ends + 120);
    assert_eq!(after.extended_seconds, 120);
    assert_eq!(after.current_price, 110);
    let _ = p::settle_due_auctions(after.ends_at + 1);
    let settled = p::auction_get(&auction.id).unwrap();
    assert_eq!(settled.status, "SOLD");
    assert_eq!(
        c::owner_of(guild, 888_000_001).map(|(u, _, _, _)| u),
        None,
        "postać testowa nie istnieje"
    );
    let unique_owner = p::inventory(guild, u2)
        .into_iter()
        .find(|i| i.id == "test_unique_888");
    assert_eq!(unique_owner.map(|i| i.quantity), Some(1));
    assert_eq!(
        p::inventory(guild, u1)
            .into_iter()
            .find(|i| i.id == "test_unique_888")
            .map(|i| i.quantity)
            .unwrap_or(0),
        0
    );
    let u2_after = e::get_wallet(guild, u2).unwrap();
    assert_eq!(u2_after.reserved, 0);
    assert_eq!(u2_after.cash, u2_cash_before - 110);
    let seller_gain = e::get_wallet(guild, u1).unwrap().cash;
    assert!(seller_gain >= 110 - 5);
    assert_eq!(
        p::settle_due_auctions(after.ends_at + 2),
        0,
        "rozliczenie idempotentne"
    );
    let details = p::auction_details(&auction.id);
    assert_eq!(
        details
            .get("settlement")
            .and_then(|s| s.get("finalPrice"))
            .and_then(|v| v.as_i64()),
        Some(110)
    );
    // --- buy now: natychmiastowy zakup, prowizja, przekazanie przedmiotu
    p::admin_grant_item(
        guild,
        u1,
        "test_booster_888",
        1,
        "admin",
        "Test buy now",
        now,
    )
    .expect("grant buy now");
    let buy_auction = p::create_auction_item(
        guild,
        u1,
        "test_booster_888",
        1,
        50,
        0,
        100,
        10080,
        now + 200,
    )
    .expect("create buy now auction");
    let u2_before_buy = e::get_wallet(guild, u2).unwrap().cash;
    let u1_before_buy = e::get_wallet(guild, u1).unwrap().cash;
    let (seller, price, seller_amount) =
        p::buy_now(&buy_auction.id, u2, now + 210).expect("buy now");
    assert_eq!(seller, u1);
    assert_eq!(price, 100);
    assert_eq!(seller_amount, 95);
    assert_eq!(e::get_wallet(guild, u2).unwrap().cash, u2_before_buy - 100);
    assert_eq!(e::get_wallet(guild, u1).unwrap().cash, u1_before_buy + 95);
    assert_eq!(p::auction_get(&buy_auction.id).unwrap().status, "SOLD");
    assert_eq!(p::available_quantity(guild, u2, "test_booster_888"), 1);
    assert!(
        p::buy_now(&buy_auction.id, u1, now + 211).is_err(),
        "nie można kupić rozliczonej aukcji ponownie"
    );
    // --- cancellation before bids releases reservation
    let cancel_auction =
        p::create_auction_item(guild, u2, "test_booster_888", 1, 40, 0, 0, 10080, now + 300)
            .expect("create cancel auction");
    assert_eq!(p::available_quantity(guild, u2, "test_booster_888"), 0);
    p::cancel_auction(&cancel_auction.id, u2, false, "Test anulowania", now + 310).expect("cancel");
    assert_eq!(
        p::auction_get(&cancel_auction.id).unwrap().status,
        "CANCELLED"
    );
    assert_eq!(p::available_quantity(guild, u2, "test_booster_888"), 1);
    // --- quest: definition/versioning, manual schedule, progress dedupe, claim, bonus, streak
    let quest_def = json!({
        "id": "test_q_888", "name": "Testowe zadanie", "description": "Wyślij 2 wiadomości", "icon": "🧪",
        "category": "test", "difficulty": "easy", "periodType": "DAILY", "logic": "ALL",
        "objectives": [{"type":"MESSAGE_COUNT","target":2}],
        "rewards": [{"type":"coins","amount":100},{"type":"item","item":"test_reward_item_888","quantity":1}],
        "weight": 1, "active": true, "optional": false
    });
    p::save_quest_definition(guild, &quest_def, now).expect("save quest");
    let period = p::quest_period_key(&qs, now);
    p::save_quest_schedule(guild, &period, "manual", &["test_q_888".to_string()])
        .expect("schedule");
    let assignments = p::assign_daily_quests(guild, u3, now).expect("assign");
    assert_eq!(assignments.len(), 1);
    let assignment_id = assignments[0]
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap()
        .to_string();
    assert_eq!(
        p::assign_daily_quests(guild, u3, now + 1).expect("assign again")[0]
            .get("id")
            .and_then(|v| v.as_str()),
        Some(assignment_id.as_str()),
        "przypisanie trwałe"
    );
    // zmiana definicji tworzy nową wersję, ale instancja zachowuje snapshot
    let mut changed = quest_def.clone();
    changed["name"] = json!("Testowe zadanie v2");
    changed["objectives"] = json!([{"type":"MESSAGE_COUNT","target":5}]);
    p::save_quest_definition(guild, &changed, now + 2).expect("update quest");
    let panel = p::quest_panel_data(guild, u3, now);
    let stored = panel
        .get("assignments")
        .and_then(|a| a.as_array())
        .and_then(|a| a.first())
        .unwrap();
    assert_eq!(
        stored.get("name").and_then(|v| v.as_str()),
        Some("Testowe zadanie")
    );
    assert_eq!(
        stored
            .get("objectives")
            .and_then(|o| o.get(0))
            .and_then(|o| o.get("target"))
            .and_then(|v| v.as_f64()),
        Some(2.0)
    );
    // postęp + deduplikacja
    assert_eq!(
        p::record_event(guild, u3, "MESSAGE_COUNT", 1.0, "q888-msg-1", now + 10),
        0
    );
    assert_eq!(
        p::record_event(guild, u3, "MESSAGE_COUNT", 1.0, "q888-msg-1", now + 11),
        0,
        "ten sam event nie nalicza ponownie"
    );
    let panel2 = p::quest_panel_data(guild, u3, now + 12);
    let prog = panel2["assignments"][0]["progress"].clone();
    assert_eq!(
        prog.get("0:MESSAGE_COUNT").and_then(|v| v.as_f64()),
        Some(1.0)
    );
    let _ = p::record_event(guild, u3, "MESSAGE_COUNT", 1.0, "q888-msg-2", now + 13);
    let panel3 = p::quest_panel_data(guild, u3, now + 14);
    assert_eq!(
        panel3["assignments"][0]["status"].as_str(),
        Some("completed")
    );
    assert_eq!(
        panel3["assignments"][0]["progress"]["0:MESSAGE_COUNT"].as_f64(),
        Some(2.0),
        "postęp nie przekracza celu"
    );
    let cash_before_claim = e::get_wallet(guild, u3).unwrap().cash;
    let claimed = p::claim_quest(guild, u3, &assignment_id, now + 20).expect("claim");
    assert!(claimed.contains("100"));
    assert_eq!(
        e::get_wallet(guild, u3).unwrap().cash,
        cash_before_claim + 100 + 300,
        "nagroda zadania + bonus za komplet"
    );
    assert_eq!(p::available_quantity(guild, u3, "test_reward_item_888"), 1);
    assert!(
        p::claim_quest(guild, u3, &assignment_id, now + 21).is_err(),
        "podwójny odbiór zabroniony"
    );
    let streak = p::quest_panel_data(guild, u3, now + 22);
    assert_eq!(streak["streak"].as_i64(), Some(1));
    // --- ALL logic + admin assignment + versioned definitions
    let all_def = json!({
        "id": "test_q_all_888", "name": "Test ALL", "description": "Wiadomość i VC", "icon": "🧪",
        "category": "test", "difficulty": "easy", "periodType": "DAILY", "logic": "ALL",
        "objectives": [{"type":"MESSAGE_COUNT","target":1},{"type":"VOICE_DURATION","target":10}],
        "rewards": [{"type":"coins","amount":50}], "weight": 1, "active": true, "optional": true
    });
    p::save_quest_definition(guild, &all_def, now).expect("save all quest");
    let all_id = p::admin_assign_quest(guild, u2, "test_q_all_888", now).expect("admin assign");
    let _ = p::record_event(guild, u2, "MESSAGE_COUNT", 1.0, "qall-msg-1", now + 30);
    let check = p::quest_panel_data(guild, u2, now + 30);
    let a = check["assignments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"].as_str() == Some(all_id.as_str()))
        .unwrap()
        .clone();
    assert_eq!(a["status"].as_str(), Some("active"));
    let _ = p::record_event(guild, u2, "VOICE_DURATION", 10.0, "qall-voice-1", now + 31);
    let check2 = p::quest_panel_data(guild, u2, now + 31);
    let a2 = check2["assignments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"].as_str() == Some(all_id.as_str()))
        .unwrap()
        .clone();
    assert_eq!(a2["status"].as_str(), Some("completed"));
    assert_eq!(a2["definitionVersion"].as_i64(), Some(1));
    // --- reroll: nowy okres, darmowa wymiana, brak duplikatów
    let next_now = now + 86_400;
    let next_period = p::quest_period_key(&qs, next_now);
    p::save_quest_schedule(guild, &next_period, "manual", &["test_q_888".to_string()])
        .expect("schedule next");
    let next_assign = p::assign_daily_quests(guild, u3, next_now).expect("assign next");
    let next_id = next_assign[0]["id"].as_str().unwrap().to_string();
    let rerolled = p::reroll_quest(guild, u3, &next_id, next_now + 5).expect("reroll");
    assert!(rerolled.to_lowercase().contains("wymieniono"));
    let after_reroll = p::quest_panel_data(guild, u3, next_now + 6);
    let replaced = after_reroll["assignments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"].as_str() == Some(next_id.as_str()))
        .unwrap();
    assert_ne!(replaced["definitionId"].as_str(), Some("test_q_888"));
    assert_eq!(replaced["progress"], json!({}));
    // --- timezone / period calculation + expiry tick
    let mut tz_settings = qs.clone();
    tz_settings.timezone = "Europe/Warsaw".into();
    tz_settings.reset_hour = 4;
    let before_midnight = chrono::DateTime::parse_from_rfc3339("2026-01-15T22:30:00+01:00")
        .unwrap()
        .timestamp();
    let after_midnight = chrono::DateTime::parse_from_rfc3339("2026-01-16T00:30:00+01:00")
        .unwrap()
        .timestamp();
    let after_reset = chrono::DateTime::parse_from_rfc3339("2026-01-16T04:30:00+01:00")
        .unwrap()
        .timestamp();
    assert_eq!(
        p::quest_period_key(&tz_settings, before_midnight),
        "2026-01-15"
    );
    assert_eq!(
        p::quest_period_key(&tz_settings, after_midnight),
        "2026-01-15"
    );
    assert_eq!(p::quest_period_key(&tz_settings, after_reset), "2026-01-16");
    p::tick(now + 10_000);
    assert!(
        p::active_effects(guild, u1).is_empty(),
        "efekty czasowe wygasają"
    );
    // reward bundle CRUD
    p::save_reward_bundle(guild, "test_bundle_888", "Pakiet testowy", &json!([{"type":"coins","amount":250},{"type":"xp","amount":100},{"type":"item","item":"test_reward_item_888","quantity":1}]), now).expect("bundle");
    let bundles = p::reward_bundles(guild);
    assert!(bundles.iter().any(|b| b["id"] == "test_bundle_888"));
    let dashboard = p::dashboard_data(guild);
    assert!(
        dashboard["inventory"]["stats"]["definitions"]
            .as_i64()
            .unwrap_or(0)
            >= 1
    );
    assert!(dashboard["auctions"]["analytics"]["turnoverByDay"].is_array());
    assert!(dashboard["quests"]["analytics"]["byDefinition"].is_array());
}

#[test]
fn progression_auto_bid_any_quest_effects_expiry_and_race() {
    use crate::storage::economy as e;
    use crate::storage::progression as p;
    use serde_json::json;
    let _ = crate::state::init_state(temp_dir("progression_test2"));
    let guild = "999777666555444333";
    let seller = "999777666555444334";
    let bidder1 = "999777666555444335";
    let bidder2 = "999777666555444336";
    let watcher = "999777666555444337";
    let quester = "999777666555444338";
    let now = 2_100_100_000i64;
    let eco_settings = e::EconomySettings {
        starting_balance: 1000,
        max_balance: 1_000_000_000,
        ..Default::default()
    };
    e::save_settings(guild, &eco_settings).expect("economy settings");
    for u in [seller, bidder1, bidder2, watcher, quester] {
        let _ = e::get_wallet(guild, u).expect("wallet");
    }
    p::save_auction_settings(guild, &p::AuctionSettings::default()).expect("auction settings");
    p::save_quest_settings(
        guild,
        &p::QuestSettings {
            easy_count: 0,
            medium_count: 0,
            hard_count: 0,
            mode: "manual".into(),
            ..Default::default()
        },
    )
    .expect("quest settings");

    let item = p::ItemDefinition {
        id: "test_auto_item_999".into(),
        name: "Test Auto".into(),
        description: "Auto bid test".into(),
        category: "material".into(),
        item_type: "material".into(),
        rarity: "rare".into(),
        image: String::new(),
        emoji: "🔨".into(),
        max_stack: 10,
        base_price: 100,
        sellable: true,
        tradeable: true,
        auctionable: true,
        usable: false,
        equippable: false,
        removable: true,
        expires_seconds: 0,
        requirements: json!({}),
        effects: json!([]),
        metadata: json!({}),
        active: true,
        version: 1,
    };
    p::save_definition(guild, &item, now).expect("item");
    p::admin_grant_item(
        guild,
        seller,
        "test_auto_item_999",
        3,
        "admin",
        "Test auto bid",
        now,
    )
    .expect("grant");

    let auction = p::create_auction_item(
        guild,
        seller,
        "test_auto_item_999",
        1,
        100,
        0,
        0,
        10080,
        now + 100,
    )
    .expect("auction");
    let _ = p::watch_auction(guild, watcher, &auction.id, now + 101);
    match p::place_bid(&auction.id, bidder1, 100, 200, now + 110) {
        p::BidOutcome::Placed { price, leader, .. } => {
            assert_eq!(price, 100);
            assert_eq!(leader, bidder1);
        }
        other => panic!("bid1: {other:?}"),
    }
    match p::place_bid(&auction.id, bidder2, 110, 150, now + 111) {
        p::BidOutcome::Placed {
            price,
            leader,
            auto_countered,
        } => {
            assert_eq!(
                price, 160,
                "wojna auto-licytacji do wyczerpania limitu drugiej osoby"
            );
            assert_eq!(leader, bidder1);
            assert!(auto_countered);
        }
        other => panic!("bid2: {other:?}"),
    }
    let w1 = e::get_wallet(guild, bidder1).unwrap();
    let w2 = e::get_wallet(guild, bidder2).unwrap();
    assert_eq!(
        w1.reserved, 160,
        "prowadzący ma zarezerwowane dokładnie aktualną cenę"
    );
    assert_eq!(
        w2.reserved, 0,
        "przebity licytujący ma zwolnioną rezerwację"
    );
    let live = p::auction_get(&auction.id).unwrap();
    assert_eq!(live.current_price, 160);
    assert_eq!(live.bid_count, 7);
    // watcher dostaje powiadomienie o zmianie ceny
    let notes = p::notifications_list(guild, watcher, 20);
    assert!(
        notes.iter().any(|n| n["kind"] == "auction_price"),
        "powiadomienie obserwującego o zmianie ceny"
    );
    // rozliczenie
    let _ = p::settle_due_auctions(live.ends_at + 1);
    let won = e::get_wallet(guild, bidder1).unwrap();
    let seller_wallet = e::get_wallet(guild, seller).unwrap();
    assert_eq!(won.reserved, 0);
    assert_eq!(won.cash, 1000 - 160);
    assert_eq!(seller_wallet.cash, 1000 + 160 - 8, "prowizja 5% = 8 monet");
    assert_eq!(
        p::available_quantity(guild, bidder1, "test_auto_item_999"),
        1
    );
    assert_eq!(
        p::available_quantity(guild, seller, "test_auto_item_999"),
        2
    );
    assert!(
        p::notifications_list(guild, watcher, 20)
            .iter()
            .any(|n| n["kind"] == "auction_ended")
    );
    // powiadomienia DM tylko raz
    let pending = p::pending_dm_notifications(100);
    assert!(!pending.is_empty());
    if let Some((id, _, _, _, _)) = pending.first() {
        p::mark_notification_delivered(*id, now + 200);
    }

    // wyścig Kup teraz: tylko jedna osoba może kupić
    let race_auction = p::create_auction_item(
        guild,
        seller,
        "test_auto_item_999",
        1,
        50,
        0,
        100,
        10080,
        now + 300,
    )
    .expect("race auction");
    let race_id = race_auction.id.clone();
    let results = std::thread::scope(|scope| {
        let g = guild.to_string();
        let a = race_id.clone();
        let h1 = scope.spawn(move || p::buy_now(&a, bidder1, now + 310));
        let g2 = guild.to_string();
        let a2 = race_id.clone();
        let h2 = scope.spawn(move || p::buy_now(&a2, bidder2, now + 310));
        let r1 = h1.join().unwrap();
        let r2 = h2.join().unwrap();
        let _ = g;
        let _ = g2;
        (r1, r2)
    });
    assert!(
        results.0.is_ok() ^ results.1.is_ok(),
        "dokładnie jeden zakup Kup teraz może się powieść: {:?} / {:?}",
        results.0,
        results.1
    );
    assert_eq!(p::auction_get(&race_id).unwrap().status, "SOLD");
    assert_eq!(
        p::available_quantity(guild, seller, "test_auto_item_999"),
        1
    );
    let buyer = if results.0.is_ok() { bidder1 } else { bidder2 };
    let expected_quantity = if buyer == bidder1 { 2 } else { 1 };
    assert_eq!(
        p::available_quantity(guild, buyer, "test_auto_item_999"),
        expected_quantity
    );

    // zadanie ANY + nagroda + limit postępu
    let any_def = json!({
        "id": "test_q_any_999", "name": "Test ANY", "description": "Wiadomości LUB VC", "icon": "🧪",
        "category": "test", "difficulty": "easy", "periodType": "DAILY", "logic": "ANY",
        "objectives": [{"type":"MESSAGE_COUNT","target":5},{"type":"VOICE_DURATION","target":30}],
        "rewards": [{"type":"coins","amount":60}], "weight": 1, "active": true, "optional": true
    });
    p::save_quest_definition(guild, &any_def, now).expect("any quest");
    let assignment =
        p::admin_assign_quest(guild, quester, "test_q_any_999", now).expect("assign any");
    let _ = p::record_event(guild, quester, "MESSAGE_COUNT", 100.0, "any-msg-1", now + 1);
    let panel = p::quest_panel_data(guild, quester, now + 2);
    let a = panel["assignments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"].as_str() == Some(assignment.as_str()))
        .unwrap()
        .clone();
    assert_eq!(a["status"].as_str(), Some("completed"));
    assert_eq!(
        a["progress"]["0:MESSAGE_COUNT"].as_f64(),
        Some(5.0),
        "postęp ograniczony do celu"
    );
    let before = e::get_wallet(guild, quester).unwrap().cash;
    let msg = p::claim_quest(guild, quester, &assignment, now + 3).expect("claim any");
    assert!(!msg.is_empty());
    assert_eq!(e::get_wallet(guild, quester).unwrap().cash, before + 60);

    // zasady łączenia efektów + wygasanie przedmiotów czasowych
    p::save_definition(
        guild,
        &p::ItemDefinition {
            id: "test_boost_999".into(),
            name: "Boost test".into(),
            description: "Test".into(),
            category: "booster".into(),
            item_type: "booster".into(),
            rarity: "uncommon".into(),
            image: String::new(),
            emoji: "⚡".into(),
            max_stack: 10,
            base_price: 10,
            sellable: true,
            tradeable: true,
            auctionable: false,
            usable: true,
            equippable: false,
            removable: true,
            expires_seconds: 0,
            requirements: json!({}),
            effects: json!([{"type":"GRANT_MONEY_BOOST","value":0.25,"duration":3600}]),
            metadata: json!({}),
            active: true,
            version: 1,
        },
        now,
    )
    .expect("boost item");
    p::save_definition(
        guild,
        &p::ItemDefinition {
            id: "test_temp_999".into(),
            name: "Czasowy".into(),
            description: "Wygasa".into(),
            category: "material".into(),
            item_type: "material".into(),
            rarity: "common".into(),
            image: String::new(),
            emoji: "⏳".into(),
            max_stack: 1,
            base_price: 10,
            sellable: true,
            tradeable: true,
            auctionable: false,
            usable: false,
            equippable: false,
            removable: true,
            expires_seconds: 60,
            requirements: json!({}),
            effects: json!([]),
            metadata: json!({}),
            active: true,
            version: 1,
        },
        now,
    )
    .expect("temp item");
    p::admin_grant_item(
        guild,
        quester,
        "test_boost_999",
        2,
        "admin",
        "Test booster",
        now,
    )
    .expect("grant boost");
    p::save_effect_settings(
        guild,
        &p::EffectSettings {
            merge_mode: "reject".into(),
            ..Default::default()
        },
    )
    .expect("effect rules");
    p::use_item(guild, quester, "test_boost_999", 1, now + 10).expect("first boost");
    let left_before = p::available_quantity(guild, quester, "test_boost_999");
    assert!(
        p::use_item(guild, quester, "test_boost_999", 1, now + 11).is_err(),
        "tryb reject blokuje drugi efekt"
    );
    assert_eq!(
        p::available_quantity(guild, quester, "test_boost_999"),
        left_before,
        "nieudane użycie nie zużywa przedmiotu"
    );
    p::save_effect_settings(
        guild,
        &p::EffectSettings {
            merge_mode: "max".into(),
            max_bonus: 2.0,
            ..Default::default()
        },
    )
    .expect("effect rules max");
    p::use_item(guild, quester, "test_boost_999", 1, now + 12).expect("boost with max rule");
    assert!((p::money_multiplier(guild, quester) - 1.25).abs() < 0.001);
    p::admin_grant_item(
        guild,
        quester,
        "test_temp_999",
        1,
        "admin",
        "Test temp",
        now,
    )
    .expect("grant temp");
    assert_eq!(p::available_quantity(guild, quester, "test_temp_999"), 1);
    p::tick(now + 10_000);
    assert_eq!(
        p::available_quantity(guild, quester, "test_temp_999"),
        0,
        "przedmiot czasowy wygasa automatycznie"
    );
    assert!(
        p::active_effects(guild, quester)
            .iter()
            .all(|(_, t, _, _, _, _)| t != "GRANT_MONEY_BOOST"),
        "efekt boostera wygasł"
    );
    // test Components V2: duży panel nie przekracza limitu i nie panikuje
    let mut big = crate::ui::brand("Limit komponentów");
    for i in 0..80 {
        big = big.field(format!("Pole {i}"), "Wartość");
    }
    let _ = big.footer().into_container();
}

#[test]
fn dashboard_preferences_versioning_and_analytics_ranges() {
    use serde_json::json;
    let _ = crate::state::init_state(temp_dir("dashboard3_test"));
    let guild = "911122233344455566";
    let user = "911122233344455567";

    // Appearance preferences: nowe pola, walidacja i optimistic locking
    let (prefs, _themes, conflict) = crate::web::stores::appearance_patch(
        user,
        &json!({
            "themeMode": "dark",
            "fontFamily": "Inter",
            "density": "compact",
            "borderStyle": "dashed",
            "dashboardLayout": "wide",
            "dashboardWidgets": [
                {"id": "members", "size": "small"},
                {"id": "auctions", "size": "invalid-size"},
                {"id": "x".repeat(100), "size": "small"},
                "cpu",
                {"id": 123}
            ],
            "sidebarFavorites": ["overview", "members", "members", "", "x".repeat(200)],
            "sidebarSections": {"workspace": false, "auctions": true, "skip": "not-bool"},
            "sidebarCompact": true,
            "tablePreferences": {"members": {"hidden": ["xp"], "compact": true}},
            "notificationPreferences": {"system": false, "auctions": true},
        }),
        None,
    );
    assert!(!conflict);
    assert_eq!(prefs["themeMode"], "dark");
    assert_eq!(prefs["fontFamily"], "Inter");
    assert_eq!(prefs["density"], "compact");
    assert_eq!(prefs["borderStyle"], "dashed");
    assert_eq!(prefs["dashboardLayout"], "wide");
    let widgets = prefs["dashboardWidgets"].as_array().expect("widgets");
    assert_eq!(
        widgets.len(),
        3,
        "nieprawidłowe widgety powinny zostać odrzucone"
    );
    assert_eq!(
        widgets[1]["size"], "medium",
        "nieznany rozmiar widgetu jest normalizowany"
    );
    assert_eq!(
        prefs["sidebarFavorites"],
        json!(["overview", "members", "members"])
    );
    assert_eq!(prefs["sidebarSections"]["workspace"], false);
    assert!(prefs["sidebarSections"].get("skip").is_none());
    assert_eq!(prefs["notificationPreferences"]["system"], false);
    let revision = prefs["revision"].as_i64().unwrap();
    assert!(revision > 0);
    // konflikt: stara rewizja nie nadpisuje nowszej wersji
    let (kept, _, conflict) = crate::web::stores::appearance_patch(
        user,
        &json!({"themeMode": "light"}),
        Some(revision - 1),
    );
    assert!(conflict);
    assert_eq!(kept["themeMode"], "dark");
    // poprawna rewizja zapisuje zmianę
    let (updated, _, conflict) =
        crate::web::stores::appearance_patch(user, &json!({"themeMode": "light"}), Some(revision));
    assert!(!conflict);
    assert_eq!(updated["themeMode"], "light");
    let (_reset, _, _) = crate::web::stores::appearance_reset(user);
    assert_eq!(_reset["dashboardWidgets"], json!([]));

    // Versioning konfiguracji: diff, historia, wersje i idempotencja
    let before = json!({"a": 1, "nested": {"x": "old"}, "same": true});
    let after = json!({"a": 2, "nested": {"x": "new"}, "same": true, "added": [1, 2]});
    let diff = crate::web::versioning::diff(&before, &after);
    assert_eq!(
        diff.len(),
        3,
        "diff powinien zawierać tylko zmienione/nowe klucze"
    );
    assert!(
        diff.iter()
            .any(|entry| entry["key"] == "a" && entry["before"] == 1 && entry["after"] == 2)
    );
    assert!(diff.iter().any(|entry| entry["key"] == "nested.x"));
    let v1 = crate::web::versioning::record(guild, user, "config", &before, &after, "Test v1");
    assert!(v1 > 0);
    let v_same = crate::web::versioning::record(guild, user, "config", &after, &after, "Bez zmian");
    assert_eq!(v_same, 0, "brak zmian nie tworzy nowej wersji");
    let after2 = json!({"a": 3, "nested": {"x": "new"}, "same": true, "added": [1, 2]});
    let v2 = crate::web::versioning::record(guild, user, "economy", &after, &after2, "Test v2");
    assert_eq!(v2, v1 + 1);
    let (items, total) = crate::web::versioning::history(guild, None, 20, 0);
    assert_eq!(total, 2);
    assert_eq!(items[0]["version"], v2);
    assert_eq!(items[0]["module"], "economy");
    assert_eq!(items[1]["reason"], "Test v1");
    let (config_only, total_config) = crate::web::versioning::history(guild, Some("config"), 20, 0);
    assert_eq!(total_config, 1);
    assert_eq!(config_only[0]["version"], v1);
    let loaded = crate::web::versioning::version(guild, v1).expect("wersja v1");
    assert_eq!(loaded["snapshot"]["a"], 2);
    assert_eq!(loaded["snapshot"]["nested"]["x"], "new");
    assert!(crate::web::versioning::version(guild, 9999).is_none());

    // Analytics: nowe zakresy i custom range
    assert_eq!(
        crate::web::analytics::period_key(Some("last_7_days"), None, None),
        "last_7_days"
    );
    assert_eq!(
        crate::web::analytics::period_key(Some("last_30_days"), None, None),
        "last_30_days"
    );
    assert_eq!(
        crate::web::analytics::period_key(Some("last_90_days"), None, None),
        "last_90_days"
    );
    assert!(crate::web::analytics::period_key(Some("yesterday"), None, None).starts_with("day:"));
    let custom =
        crate::web::analytics::period_key(Some("custom:2026-01-01:2026-01-31"), None, None);
    assert_eq!(custom, "custom:2026-01-01:2026-01-31");
}
