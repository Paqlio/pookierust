# Pookie-chan (Rust) – Production Readiness

Dokument opisuje stan gotowości produkcyjnej po pakiecie „roll & interaction bugfix + karty” oraz „PRODUCTION READY” (prace po commicie `f6a5904`, branch `stabilization`).

> Status repozytorium na dzień 24.12.2026: wszystkie zmiany opisane poniżej są w drzewie roboczym (niezacommitowane). Ostatni commit na `origin/stabilization` to `f6a5904` (Dashboard 3.0 + wcześniejszy Economy 2.0). ZIP-y `Pookierust-update.zip` / `Pookierust-source.zip` pochodzą z `f6a5904` i nie zawierają poniższych zmian.

## 1. Co jest gotowe

### 1.1. Poprawki stabilności (po `f6a5904`)

- **Anime Collection / losowania**: jedno źródło prawdy dla cooldownu (`next_available_at`, `cooldown_remaining_seconds`, wyłącznie UTC), wiele aktywnych losowań (`ACTIVE / PURCHASED / EXPIRED / CANCELLED`, domyślny limit 10 z możliwością wyłączenia), transakcje `IMMEDIATE`, bezpieczny zakup z ponowną weryfikacją karty, limitu i salda, anulowanie pozostałych ofert tej samej postaci, naprawione deadlocki SQLite (`character_price`, `collection::dashboard_data`).
- **`/losuj` i „Losuj ponownie”**: wspólna logika `generate_roll`, osobne odpowiedzi deferred/ephemeral, osobne panele Components V2 dla każdego scenariusza błędu, brak pobierania limitu przy błędzie.
- **Interaction Lifecycle / 40060**: `src/utils/responder.rs` (stany `UNACKNOWLEDGED / DEFERRED / RESPONDED / UPDATED / FAILED`, blokada drugiego initial response i drugiego autocomplete, logi strukturalne z correlation ID), pojedynczy dispatch `InteractionCreate`, autocomplete bez defer/follow-up, limit 25 pozycji i timeout 1,8 s z awaryjną pustą listą, deduplikacja interakcji.
- **Karty postaci**: `CardStyle` + `render_collection_card_styled` (wymiary, kolory, typografia, układ portretu, widoczność pól, style per rzadkość, ramki, branding, cache PNG), edytor w dashboardzie `/anime`.
- **Command Management**: per-serwerowe zasady komend (`enabled`, `cooldownSeconds`, `requiredRoles`, `allowedChannels`) egzekwowane w `CommandManager::dispatch_command`, API `GET/PATCH /commands/{name}`, `POST /commands/{name}/reset`, `POST /commands/sync`, strona `/commands`, audyt zmian, statystyki użyć/odrzuceń/błędów.
- **Configuration Coverage**: `ConfigFile::load` scala brakujące domyślne klucze z szablonu do istniejącego `config.toml` (bez nadpisywania wartości użytkownika); wpisy schematu mają `restartRequired`, `excludedReason`, `min/max`, `category`, `redacted` (`***` dla sekretów/OAuth) i `configVersion`; endpoint `GET /config/coverage` i zakładka „Pokrycie konfiguracji”.
- **Powitania bez hardkodów**: `discord.channels.welcome-chat`, `roles`, `intro`, `discord.welcome.chat-message`, `card-intro`, `card-start`, `counter-format`; placeholdery `{user.mention}`, `{user.id}`, `{user.name}`, `{user.display_name}`, `{guild.name}`, `{member.count}`, `{count}`.

### 1.1a. Randomization Fix (Anime Collection)

- **Pula postaci**: `src/systems/anime_pool.rs` synchronizuje sekwencyjnie do `poolTargetSize` postaci (domyślnie 1000, 50/stronę, z opóźnieniem i retry na 429), w tle przez scheduler `anime_pool_sync` (co 5 min sprawdza `poolRefreshHours`, `poolTargetSize`, `poolMinCandidates`). Losowanie nie pobiera puli, jeśli lokalna baza ma kandydatów — tylko bootstrap przy pustej bazie (max 4 strony) i synchronizacja w tle. Stan synchronizacji w `pool_meta`.
- **Wspólny algorytm wyboru** (`storage::collection::select_from_pool` / `select_roll_character`) używany przez `/losuj`, „Losuj ponownie” i symulator: twarde filtry (blocked, typ, `allowedCategories`, `excludedCharacters`, `excludedSeries` z `series_json`), wybór rzadkości z wag i pity, opcjonalne wykluczenia (historia, aktywne oferty, własne, innych), strategie fallback (`antiRepeatFallback`: `strict | gradual_history | relax_optional`; `rarityFallback`: `error | weighted_other | any`). RNG produkcyjny: `rand::rng()` (ThreadRng, ChaCha12, OS seed) — bez stałego seeda; testy/symulator opcjonalnie `StdRng::seed_from_u64`.
- **Historia losowań**: tabela `roll_history` (zapisywana atomowo w transakcji `create_roll`, ograniczona do 200 wpisów/użytkownika, przetrwa restart); domyślne ustawienia: ochrona włączona, historia 20, wykluczanie historii i aktywnych ofert włączone, własne/innych wyłączone.
- **Cache kart**: klucz zawiera `CARD_TEMPLATE_VERSION` (`collection-card-v3`), Character ID, wszystkie pola renderowane (nazwa, nazwa rodzima, seria, rzadkość, wartość, polubienia, grafika, `hasAnime`), status, właściciela, ramkę, branding i pełny styl karty; licznik hit/miss/evictions i bezpieczne czyszczenie cache (`POST /collection/cache/clear`).
- **Interaction lifecycle**: `begin_*` loguje `phase=attempt` (DEBUG), `finish` `phase=success`/`failure`; udana edycja odroczonej odpowiedzi ustawia stan `UPDATED`; eliminuje podwójne wpisy sukcesu defer; zdarzenia serializowane camelCase.
- **Dashboard**: `/anime` → zakładki „Pula postaci” (inspektor: rozkłady, wykluczenia, właściciele, braki grafiki, sync, cache, top postacie, repeat rate, fallbacki, timingi) i „Symulator losowań” (100/1000/10000/własna, filtr, użytkownik, seed; bez zapisów do DB), rozszerzone ustawienia w „Ustawienia”; endpointy `GET /collection/pool`, `POST /collection/pool/sync`, `POST /collection/cache/clear`, `POST /collection/simulate`.
- **Diagnostyka**: strukturalne logi DEBUG `roll completed` (interaction ID, roll ID, character ID, rarity, pule, wykluczenia, fallback, cache hit, czasy ack/eligibility/db/selection/image/render/response/total), pierścień ostatnich 200 pomiarów i agregaty w inspektorze.

### 1.2. Pakiet „PRODUCTION READY”

| Obszar | Status | Gdzie |
|---|---|---|
| Centralny rejestr zadań (Scheduler) z realnymi statusami, czasami, błędami i ręcznym uruchamianiem | Gotowe | `src/systems/scheduler.rs`, pętle w `modules/`, `events/`, `logs/service.rs`, `web/release.rs`, `managers/save.rs`, `main.rs` |
| Module Health Center (statusy, konfiguracja, uprawnienia Discord, zależności, enable/disable/restart) | Gotowe | `src/managers/modules.rs`, `src/storage/module_config.rs`, `/modules` |
| Message Template Studio (rejestr, placeholdery, walidacja, podgląd, wersjonowanie, integracja runtime) | Gotowe | `src/storage/templates.rs`, `frontend/src/pages/TemplatesPage.tsx`, `/templates` |
| Integralność DB + odzyskiwanie po restarcie | Gotowe | `src/storage/integrity.rs`, `GET /admin-suite/database`, panel w `/diagnostics`, `run_startup_recovery()` w `main.rs` |
| Limity/teksty w konfiguracji (tickety, Wrapped, powitania) | Gotowe | `settings.rs`, `resources/config.toml`, `commands/ticket.rs`, `commands/wrapped.rs` |
| Audyt operacji administracyjnych | Rozszerzone | `stores::audit_record` dla: komend, szablonów (update/reset/restore), modułów (restart/enable/disable), scheduler.run, konfiguracji, kolekcji, ekonomii, progresji |
| Testy | Gotowe | 41 testów Rust (w tym 7 nowych w tym pakiecie), 13 testów frontendowych |
| Dokumentacja | Ten plik + sekcja w `README.md` | `PRODUCTION_READINESS.md`, `README.md` |

### 1.3. Scheduler – zarejestrowane zadania

`GET /api/v1/guilds/{id}/admin-suite/tasks` zwraca `{ items, summary }`. Każde zadanie ma: `id`, `name`, `module`, `description`, `intervalSeconds`, `manual`, `running`, `lastRunAt`, `lastFinishedAt`, `lastDurationMs`, `nextRunAt`, `lastStatus` (`idle/success/error`), `lastError`, `lastTrigger` (`schedule/manual`), `runCount`, `errorCount`.

| ID | Interwał | Ręczne | Źródło pętli |
|---|---|---|---|
| `save_all` | `wrapped.storage.save-interval-seconds` (min. 30) | tak | `managers/save.rs` |
| `collection_expiry` | 30 s | tak | `modules/schedulers.rs` |
| `daily_question` | 30 s | tak | `modules/schedulers.rs` |
| `weekly_ranking` | 30 s | tak | `modules/schedulers.rs` |
| `wrapped_scheduler` | 60 s | tak | `modules/wrapped_scheduler.rs` |
| `progression_scheduler` | 30 s | tak | `modules/progression_scheduler.rs` |
| `workflows_scheduler` | 30 s | tak | `modules/engine_schedulers.rs` |
| `backups_scheduler` | 1800 s | tak | `modules/engine_schedulers.rs` |
| `release_backup` | 1800 s | tak | `web/release.rs` |
| `message_logs_cleanup` | 6 h (pierwsze uruchomienie po 10 min) | tak | `logs/service.rs` |
| `voice_tick` | `wrapped_save_interval` (min. 30) | tak | `events/tracking.rs` |
| `anime_publish` | 30 s (próby publikacji) | nie | `events/anime_scheduler.rs` |
| `anime_update` | `state.anime.settings().updateMinutes` (5–1440 min) | nie | `events/anime_scheduler.rs` |
| `anime_notifications` | 5 min | nie | `events/anime_scheduler.rs` |
| `gateway_metrics` | 15 s | nie | `main.rs` |

Ręczne uruchomienie: `POST /api/v1/guilds/{id}/admin-suite/tasks/{taskId}/run` (wymaga `diagnostics.manage`; alias `save`/`flush` → `save_all`). Wynik jest zapisywany w rejestrze i audycie (`scheduler.run`). `/system/health` raportuje `schedulerStatus` (`degraded` przy zadaniu ze statusem `error`) oraz listę `schedulers` z realnych wpisów.

### 1.4. Module Health Center

`GET /api/v1/guilds/{id}/admin-suite` → `modules[]` z polami: `name`, `status`, `enabled`, `description`, `category`, `startedAt`, `stoppedAt`, `lastError`, `errorCount`, `startupMillis`, `restartable`, `dependencies`, `dependencyStates`, `configIssues`, `missingPermissions`, `lastHealthCheckAt`.

- `HEALTHY / DEGRADED` – moduł działa.
- `DISABLED` – wyłączony z dashboardu (`module-config.json`); `start_all` go pomija, health pokazuje `DISABLED`.
- `MISCONFIGURED` – brakuje wymaganej konfiguracji (np. kanał pytania dnia / hub voice / rola weryfikacji / kanał anime, brak aktywnych pytań, błędy `Settings::validate()` dla `panel www`/`wrapped scheduler`, błędy walidacji ustawień ekonomii/kolekcji).
- `MISSING_PERMISSIONS` – bot na żadnym sprawdzanym serwerze nie ma wymaganych uprawnień (sprawdzane na poziomie ról serwera: `SEND_MESSAGES`, `ATTACH_FILES`, `MANAGE_CHANNELS`, `MOVE_MEMBERS`, `MODERATE_MEMBERS`, `MANAGE_MESSAGES`, `MANAGE_ROLES`; `ADMINISTRATOR` omija sprawdzenie).
- `DEPENDENCY_UNAVAILABLE` – zależność nie istnieje, jest wyłączona lub nie jest `HEALTHY/DEGRADED`.
- `ERROR` – start modułu zakończył się błędem lub paniką.

Endpointy: `POST .../admin-suite/modules/{name}/restart`, `POST .../admin-suite/modules/{name}/enable`, `POST .../admin-suite/modules/{name}/disable` (wszystkie `diagnostics.manage`, audit `module.*`).

### 1.5. Message Template Studio

Rejestr `TEMPLATES` (`src/storage/templates.rs`):

| ID | Moduł | Zastosowanie |
|---|---|---|
| `welcome.chat` | `member_join` | Powitanie na czacie (`welcome_chat_message` jako domyślna treść) |
| `welcome.card_intro` | `member_join` | Intro karty powitalnej |
| `welcome.card_start` | `member_join` | Sekcja „Zacznij od” karty powitalnej |
| `welcome.counter_format` | `member_join` | Nazwa licznika członków |
| `leveling.level_up` | `leveling` | Treść komunikatu awansu |
| `daily_question.intro` | `daily_question` | Nagłówek i treść pytania dnia |
| `progression.notification_dm` | `progression` | Treść DM powiadomień progresji |

- Domyślne treści powitań i licznika pochodzą z `config.toml` (jedno źródło prawdy); nadpisanie w Template Studio ma pierwszeństwo.
- `render` jest jednoprzebiegowe (wartości placeholderów nie są ponownie przetwarzane).
- Walidacja: treść niepusta, limit znaków per szablon, odrzucanie nieznanych placeholderów przy zapisie (podgląd pokazuje je jako ostrzeżenie).
- Podgląd: `POST /templates/{id}/preview` z `{ content?, samples? }` – zwraca `rendered`, `characters`, `unknownPlaceholders`, `tooLong`.
- Nadpisania: `data/message-templates.json` (`guilds.<guildId>.templates.<id>.{content, updatedAt, updatedBy}`).
- Wersje: tabela SQLite `template_versions` (auto-migracja w `templates.rs`), historia `GET /templates/{id}/history?limit=`, przywracanie `POST /templates/{id}/restore` `{ version }`, reset `POST /templates/{id}/reset`.
- Uprawnienia: odczyt/podgląd `config.view`, zapis/reset/przywracanie `config.manage`; audyt `template.update / template.reset / template.restore`.
- Strona `/templates`: lista szablonów, edytor, wstawianie placeholderów w miejscu kursora, podgląd na żywo (debounce 280 ms), domyślna treść, historia wersji w drawerze.

### 1.6. Integralność danych i restart recovery

- `GET /api/v1/guilds/{id}/admin-suite/database` (uprawnienie `diagnostics.view`, `live:false`, odświeżanie przyciskiem) zwraca:
  - `sqlite`: `PRAGMA integrity_check`, `quick_check`, `foreign_key_check`, `journal_mode`, `page_count`, `page_size`, `freelist_count`, rozmiar DB i WAL, listę tabel z liczbą wierszy;
  - `jsonFiles`: walidacja wszystkich plików `*.json` w katalogu danych (plik > 32 MB raportowany bez parsowania), lista niepoprawnych;
  - `startupRecovery`: wynik odzyskiwania po starcie (`expiredRolls`, `durationMs`, `ranAt`);
  - `ok` = SQLite OK i wszystkie JSON-y poprawne.
- `run_startup_recovery()` wywoływane raz w `main()` po wczytaniu stanu: oznacza wygasłe karty kolekcji (`EXPIRED`), uruchamia `progression::tick(now)` (wygasłe efekty, rezerwacje, przedmioty czasowe, rozliczenie aukcji po downtime, powiadomienia watchlisty).
- Migracje DB przy starcie: `collection::init` (także normalizacja historycznych statusów losowań `open/claimed/expired` → `ACTIVE/PURCHASED/EXPIRED`), `economy::init` (migracja kryształów na monety idempotentna), `progression::init` (seed domyślnych definicji), `templates` (tabela `template_versions` tworzona przy pierwszym użyciu), `config_versions` (bez zmian).

### 1.7. Nowe / zmienione API (skrót)

- `GET /api/v1/guilds/{id}/templates`, `GET /templates/{id}`, `PATCH|PUT /templates/{id}`, `POST /templates/{id}/preview`, `POST /templates/{id}/reset`, `GET /templates/{id}/history`, `POST /templates/{id}/restore`.
- `GET /api/v1/guilds/{id}/admin-suite/tasks`, `POST /admin-suite/tasks/{id}/run`.
- `POST /api/v1/guilds/{id}/admin-suite/modules/{name}/enable|disable|restart`.
- `GET /api/v1/guilds/{id}/admin-suite/database`.
- `GET /api/v1/guilds/{id}/config/coverage` (z pakietu Command/Config), `GET/PATCH /commands/{name}`, `POST /commands/{name}/reset`, `POST /commands/sync`.
- Rozszerzone `GET /system/health` (`schedulers[]` z realnych zadań, `schedulerStatus`) oraz `GET /admin-suite` (`modules[]` z polami health center).

### 1.8. Konfiguracja – nowe klucze

```toml
[discord.channels]
welcome-chat = ""        # kanał tekstowego powitania (opcjonalny)
roles = ""               # kanał wyboru ról (przycisk karty powitalnej)
intro = ""               # kanał przedstawiania się (przycisk karty powitalnej)

[discord.welcome]
chat-message = "Hej {user.mention}! ..."
card-intro = "## Czesc, {user.mention}! ..."
card-start = "..."
counter-format = "Osoby: {count}"

[discord.tickets]
close-countdown-seconds = 5     # 1–120
max-archive-messages = 2000     # 100–10000

[wrapped.interactive]
max-sessions = 32               # 1–256
session-ttl-seconds = 900       # 60–86400
```

Poza tym: `data/command-config.json`, `data/module-config.json`, `data/message-templates.json` (nowe magazyny JSON w `AppState`). Istniejący `config.toml` zostanie automatycznie uzupełniony o brakujące klucze z szablonu przy starcie (bez nadpisywania wartości użytkownika).

## 2. Weryfikacja

Uruchomione komendy (Windows, toolchain Rust 1.99.0, Node/npm z `frontend/package.json`):

| Komenda | Wynik |
|---|---|
| `cargo fmt --all -- --check` | OK |
| `cargo check --workspace --all-targets` | OK |
| `cargo clippy --workspace --all-targets -- -D warnings` | OK (0 ostrzeżeń) |
| `cargo test --workspace` | 46/46 OK (w tym 5 nowych testów randomizacji i życia interakcji) |
| `cargo build --release` | OK |
| `npm run typecheck` | OK |
| `npm run lint` | 0 błędów, 104 ostrzeżeń (istniejące głównie `no-unused-vars` / `exhaustive-deps` w starszych stronach) |
| `npm test` (`NODE_ENV=test`) | 13/13 OK |
| `npm run build` | OK (wynik w `resources/web`, `assets-v3`) |

Uwaga środowiskowa: w tym systemie ustawione jest globalnie `NODE_ENV=production`, co powoduje błąd testów React Testing Library (`act(...) is not supported in production builds of React`). Testy frontendowe należy uruchamiać z `NODE_ENV=test` (np. `$env:NODE_ENV='test'; npm test` w PowerShell lub `NODE_ENV=test npm test` w bash/Cmd); nie jest to błąd kodu.

Testy dodane w tym pakiecie (`src/tests.rs`):
- `command_config_overrides_validate_persist_and_drive_runtime_policy` (pakiet Command Management),
- `config_coverage_report_registers_all_module_settings`,
- `scheduler_registry_records_runs_errors_and_lists_tasks` (sukces, błąd, Drop strażnika, lista, trigger),
- `message_templates_validate_render_preview_and_versioning` (walidacja, render jednoprzebiegowy, podgląd, wersje, restore, reset, persystencja),
- `module_health_reports_config_issues_and_toggle` (config issues, wyłączanie/włączanie, zapis `module-config.json`),
- `database_integrity_report_and_startup_recovery` (integrity_check, FK, tabele, zepsuty/poprawny JSON, startup recovery),
- `ticket_and_wrapped_limits_are_configurable` (nowe klucze, reload, clamp).

Testy frontendowe: dodano sprawdzenie obecności ścieżek `/commands` i `/templates` oraz breadcrumbów w `src/test/nav.test.ts`.

## 3. Znane ograniczenia i ryzyka

1. **Brak commita/push/ZIP** – zmiany są lokalne na `stabilization`; przed wdrożeniem należy zrobić commit, push oraz odświeżyć `Pookierust-update.zip` / `Pookierust-source.zip`. Nie wykonano tego bez decyzji użytkownika.
2. **Scheduler jest rejestrem in-memory** – statusy i liczniki znikają po restarcie (to celowe: to telemetria przebiegów, nie dane biznesowe). Brak edytora interwałów z dashboardu – interwały są stałe lub wynikają z konfiguracji (`wrapped.storage.save-interval-seconds`, `state.anime.settings().updateMinutes`). Po zmianie interwału w configu pętla użyje nowej wartości po restarcie (zapis cykliczny) lub przy następnym pobraniu ustawień (anime/voice).
3. **Module Health – uprawnienia Discord** sprawdzane są na poziomie ról serwera (`guild.member_permissions`), bez nadpisań kanałowych. Brak uprawnień może więc nie zostać wykryty, jeśli bot ma je odebrane tylko na konkretnym kanale; z drugiej strony uprawnienie może być zgłoszone jako brakujące, mimo że kanał ma wyjątek. To świadomy kompromis (uniknięcie fałszywych alarmów przy braku konfiguracji kanału).
4. **Module Health – `start_all`** nie ponawia automatycznie modułów w stanie `MISCONFIGURED`/`MISSING_PERMISSIONS` po zmianie configu — trzeba użyć restartu/włącz ponownie z dashboardu (health i tak pokazuje aktualny stan na żywo).
5. **Message Template Studio** obejmuje 7 szablonów podłączonych do runtime (powitania, licznik, awans, pytanie dnia, DM progresji). Pozostałe wiadomości modułów (tickety, giveawaye, help, fun, automod, logi) nadal mają teksty w kodzie; można je przenieść do rejestru w kolejnych iteracjach. `fun.rs` (listy komplementów / całusów) i część stałych technicznych anime (`QUIZ_SESSION_TTL`, `PER_PAGE` listy Top, fallbacki TTL cache) pozostają stałymi technicznymi/treściowymi — nie są limitami biznesowymi edytowanymi z panelu.
6. **Integralność danych** raportuje wspólną bazę `anime-collection.db` (kolekcja, ekonomia, progresja, wersje konfiguracji/szablonów) oraz pliki JSON w katalogu danych. Osobna baza `message-logs` ma własną walidację schematu (`/release/validate`, `PRAGMA user_version` w `logs/database.rs`) i nie jest objęta `sqlite` w `/admin-suite/database`.
7. **Startup recovery** wywołuje `progression::tick(now)` synchronicznie przed startem modułów; przy bardzo dużej bazie może wydłużyć start. Czas jest logowany (`[Recovery]`) i widoczny w raporcie integralności.
8. **Testy współdzielą globalny stan `OnceLock`** (`init_state`) i wspólną bazę SQLite w obrębie procesu; testy progresji są serializowane mutexem, aby `settle_due_auctions` jednego testu nie zamykał aukcji drugiego. Nowe testy korzystające z `state()` powinny zachować izolację danych (unikalne `guild_id` / `user_id`) lub używać wspólnego guardu.
9. **`/admin-suite/database`** parsuje pliki JSON do 32 MB przy każdym wywołaniu; przy dużych magazynach (np. `analytics.json`, `message-logs`) sprawdzenie może potrwać. Endpoint nie jest odświeżany automatycznie w UI.

## 4. Wdrożenie / checklista produkcyjna

1. `cargo fmt --all -- --check && cargo check --workspace --all-targets && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && cargo build --release`
2. `cd frontend && npm ci && npm run typecheck && NODE_ENV=test npm test && npm run lint && npm run build`
3. Kopia zapasowa katalogu `data/` (SQLite + JSON + `config.toml`) przed pierwszym uruchomieniem nowej wersji.
4. Zmienne środowiskowe: `DISCORD_TOKEN` (wymagane), opcjonalnie `DISCORD_CLIENT_ID`, `DISCORD_CLIENT_SECRET`, `WEB_PANEL_PASSWORD`, `WEB_PUBLIC_URL`, `WEB_PORT`, `POOKIE_ENV`, `POOKIE_DATA_DIR` lub `--data <katalog>`.
5. Po starcie sprawdzić: `/api/v1/health`, `/diagnostics` (Scheduler + Integralność danych), `/modules` (statusy modułów i ewentualne `MISCONFIGURED` / `MISSING_PERMISSIONS`), `/templates` (podgląd i zapis), `/commands` (reguły komend).
6. Upewnić się, że bot ma uprawnienia Discord wymagane przez aktywne moduły (kanały: powitania, pytania dnia, anime, tickety, logi; role: weryfikacja, wsparcie, automatyczna).
