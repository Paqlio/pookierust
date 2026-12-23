# Pookie-chan (Rust)

Port bota Discord **Pookie-chan** z Javy (JDA 6) na Rusta (Serenity `next`, edycja 2024).

Projekt źródłowy: `D:\Projekty\StrideMC\stridemc-core\untitled` (pozostawiony bez zmian).

## Wymagania

- Rust 1.99+ (edition 2024)
- Token bota w zmiennej środowiskowej `DISCORD_TOKEN` (obsługiwane są też `POOKIE_DISCORD_TOKEN` oraz opcjonalny fallback `bot.token` w `data/config.toml`)
- Włączone intenty bota: `GUILD_MESSAGES`, `MESSAGE_CONTENT`, `GUILD_MEMBERS`, `GUILD_VOICE_STATES`, `GUILD_MESSAGE_REACTIONS`, `GUILD_INVITES`

## Uruchomienie

```bash
cargo run --release
# lub z własnym katalogiem danych:
cargo run --release -- --data data
```

Katalog danych wybiera się przez `--data <katalog>`, `POOKIE_DATA_DIR` lub domyślnie `data`. Przy pierwszym starcie wyodrębniane są domyślne zasoby (`config.toml`, `questions.json`, `assets/*.png`, `fonts/LexendDeca.ttf`).

Konfiguracja jest przechowywana w czytelnym pliku **`data/config.toml`** z sekcjami, komentarzami i wartościami domyślnymi. Stare pliki `config.json` oraz `config.yml` są automatycznie migrowane do `config.toml` (z zachowaniem wartości i kopią `*.migrated`). Po edycji przez `/ustaw` lub panel WWW plik jest zapisywany ponownie z zachowaniem układu sekcji i komentarzy opisujących ustawienia.

## Architektura

```
src/
  main.rs               # start klienta, rejestracja komend, cykl życia
  core.rs               # traity: SlashCommand, Button/Select/ModalHandler, EventHandler, BotModule
  state.rs              # globalny, bezpieczny wątkowo stan aplikacji (Arc/OnceLock + RwLock/JsonData)
  config/               # ConfigFile, Settings, migracja legacy YAML
  storage/              # JsonData, LevelData (binarny LVL1), weekly, coinflip, anime, pytania, analityka, member-events
  managers/             # CommandManager, EventManager, ModuleManager, zapis cykliczny
  ui/                   # Panel (Components V2), renderer PNG (karty, wykresy), assety, kolory
  utils/                # HTTP z walidacją SSRF, AniList (cache/retry/stale), avatary/obrazki, tłumaczenia, ship
  commands/             # wszystkie komendy slash + handlery przycisków/selectów/modalów
  events/               # gotowość, śledzenie aktywności, poziomowanie, powitania, zaproszenia, automod, logi wiadomości, temp voice
  modules/              # moduły BotModule i schedulery (pytanie dnia, anime, wrapped, poziomy, panel WWW)
  web/                  # panel WWW (axum): auth, API v1, statyczne pliki React z resources/web
  models/               # modele danych zgodne z plikami JSON Javy
  tests.rs              # testy jednostkowe
build.rs                # automatyczne generowanie listy modułów dla commands/, events/, modules/, web/
```

### Automatyczna rejestracja (`inventory` + `build.rs`)

- `build.rs` skanuje `src/commands`, `src/events`, `src/modules`, `src/systems` i `src/web`, generując pliki modułów do `OUT_DIR`.
- Każda komenda wysyła `inventory::submit! { CommandRegistration { ... } }`, każdy event `EventRegistration`, moduł `ModuleRegistration`, a handlery komponentów `ButtonRegistration` / `SelectRegistration` / `ModalRegistration`.
- `CommandManager`, `EventManager` i `ModuleManager` zbierają rejestracje automatycznie. Dodanie nowego pliku `.rs` w odpowiednim katalogu nie wymaga zmian w `main.rs` ani managerach.

### Komponenty V2 i UI

- `ui::Panel` odwzorowuje builder `Ui.Panel` z Javy: nagłówki, pola, separatory, sekcje z avatarami, media gallery, przyciski, select menu, załączniki, stopkę i kolorystykę brandu (`branding.*`).
- Wiadomości wysyłane są z flagą `IS_COMPONENTS_V2`; obrazy są załącznikami `attachment://...`.
- `ui::card` / `ui::charts` renderują karty PNG (`ShipCard`, `RankCard`, `WelcomeCard`, `Wrapped`, wykresy słupkowe) przy użyciu czcionki `LexendDeca.ttf`.
- Limity: 40 komponentów i 4000 znaków na TextDisplay są egzekwowane w `Panel`.

### Komendy (52)

Wszystkie komendy z `CommandCatalog` Javy są zarejestrowane:

- **Społeczność:** `/help`, `/user`, `/rank`, `/top`, `/tydzien`, `/ship`, `/kiss`, `/coinflip`, `/moneta`, `/komplement`, `/emoji`, `/opening`, `/quiztop`, `/poll`, `/suggestion`, `/stopka`, `/dashboard`, `/sezon`, `/polec`, `/topanime`, `/invites`, `/invitetop`, `/wrapped`, `/serverstats`
- **Administracja:** `/panel`, `/ustaw`, `/ticket`, `/adduser`, `/regulamin`, `/clear`, `/giveaway`, `/broadcast`, `/roles`, `/pytanie`, `/anime`, `/watchlist`, `/zapisz`, `/stats`, `/ping`, `/importlevelsy`, `/eksportpoziomy`, `/ustawpoziom`, `/dodajxp`, `/resetpoziomy`, `/resettydzien`, `/dodajzaproszenia`, `/wrappedadmin`
- **Moderacja:** `/warn`, `/ostrzezenia`, `/timeout`, `/kick`, `/ban`

Rejestracja komend globalnych używa `data/commands.hash` i listy istniejących komend (jak w Javie). Bot nie rejestruje komend przy budowaniu/testach; robi to dopiero po zdarzeniu `Ready`.

### Interakcje i systemy

- `ticket` + `adduser`, modal `ticket_modal`, przyciski `ticket`, `off`, `off1` (potwierdzenie, odliczanie, archiwum rozmowy `.txt`, usunięcie kanału).
- `regulamin` (dwie wiadomości + `accept_rules`), `roles` (select menu `roles:`), `clear`.
- `giveaway` (button `giveaway_join`, wznawianie po restarcie), `poll` (select `poll_`), `suggestion`/`stopka` (`sug:`), `broadcast` (`broadcast_edit`, modal `broadcast_modal`).
- Poziomy: XP z czatu z cooldownem, XP z voice co minutę, karty awansu, `/rank`, `/top` z paginacją `lvl_top:`, import/eksport/scalanie `levels.dat` / JSON.
- Anime: AniList GraphQL (cache TTL, retry, stale fallback, rate limit), harmonogram, sezon, trending, wyszukiwanie, rekomendacje, subskrypcje, watchlista, quizy emoji/opening, top, losowa propozycja z tłumaczeniem PL/EN.
- Pytanie dnia: migracja `questions.json` -> `question-deck.json`, scheduler, ręczne `/pytanie`.
- Wrapped: analityka dzienna/miesięczna, karty PNG, publikacja, opt-out, scheduler tydzień/miesiąc/rok, `/wrappedadmin`.
- Moderacja: ostrzeżenia w `warnings.json`, automatyczne wyciszenie po limicie, timeout/kick/ban, logi.
- Zaproszenia: śledzenie przez zaproszenia/join/leave, statystyki, bonusy, rola i XP za zaproszenie.
- Automod: zaproszenia, linki, caps, spam, zakazane słowa, timeout, incydenty w `automod.json`.
- Logi wiadomości: pełny magazyn SQLite (`message-logs.db` zgodny z Javą), edycje z wersjonowaniem, delete/edit/bulk jako panele Components V2, archiwizacja załączników z deduplikacją SHA-256, transkrypty TXT/HTML/JSON, przyciski `mlog:`, filtry kanałów/kategorii/ról/botów/webhooków i retencja.
- Custom commands, workflows, backupy serwera i automod: pełne silniki CRUD i wykonawcze z danymi zgodnymi z plikami Javy, schedulerami i integracją z panelem WWW.
- Analityka i Wrapped: pełne okresy, agregacje dzienne/miesięczne, sesje voice, retencja, insighty członków, wszystkie zakładki paneli, karty PNG i scheduler publikacji.
- Kanały tymczasowe: join-to-create z huba, sprzątanie po restarcie.
- Powitania: autorola, licznik osób na VC, wiadomość na czacie, karta powitalna PNG.

### Dane i kompatybilność

- `levels.dat` — dokładny format binarny LVL1 (magic `0x4C564C31`, big-endian, wpisy 32 B) + migracja `levels.json` i import `import-levels.*`.
- Pozostałe pliki JSON zachowują nazwy i kształt pól z Javy (`weekly.json`, `coinflips.json`, `quiz.json`, `suggestions.json`, `polls.json`, `giveaways.json`, `giveaway-history.json`, `broadcasts.json`, `warnings.json`, `temp-voice.json`, `question-deck.json`, `anime-data.json`, `analytics.json`, `member-events.json`, `invites.json`, `custom-commands.json`, `automod.json`, `workflows.json`, `web-*.json`).
- Zapis atomowy przez plik tymczasowy i podmianę; uszkodzone pliki JSON są przenoszone do `*.corrupt-*`.
- Zapisy cykliczne (domyślnie co `wrapped.storage.save-interval-seconds`) oraz przy wyłączeniu bota.
- Sekrety nie są wpisane w kod: token Discord z env, sekret OAuth z `DISCORD_CLIENT_SECRET` / `web.oauth.client-secret`.

### Panel WWW (axum)

- Uruchamiany jako moduł `panel www` gdy `web.enabled: true`, na `web.host:web.port`.
- Serwuje zbudowany frontend z `resources/web` (SPA fallback do `index.html`) oraz API `/api/v1/*`.
- Auth: OAuth2 Discord (`/api/v1/auth/login`, `/callback`) i fallback hasła (`POST /api/v1/auth/login`), sesja w cookie HttpOnly + CSRF, wymuszanie `deployment.allowed-guilds`.
- Endpointy: health, system status/health/diagnostics, guilds, dashboard, analytics, member-events, users (CRUD/akcje/eksport/bulk), leveling (+PATCH), weekly, coinflip, quiz, invites, giveaways, polls, suggestions, tickets, logs, message-logs, welcome, anime (pełny kontroler: settings, schedule, search, media, recommendations, publications, preview, actions, notifications), tempvoice, questions (pełny CRUD/import/eksport/settings/publish/history), channels, roles, moderation, wrapped (+card/publish/history), config (GET/PATCH/validate), messages (GET/POST/PATCH/DELETE), custom-commands, automod, workflows, audit, alerts, notifications, preferences, permissions, admin-suite, jobs, release (deployments/backups/tests/restore/migracje), SSE `/events`.

## Wydajnosc, stabilnosc i diagnostyka

- Konfiguracja jest wczytywana raz do silnie typowanego `Settings` i udostepniana atomowo przez `ArcSwap` (bez blokad i klonowania przy odczycie); `cargo` waliduje ustawienia przy starcie, a `POOKIE_LOG`/`[logging].level` steruja poziomem logow `tracing`.
- Eventy sa routowane po typie (`EventManager` grupuje handlery wedlug `EventKind`), a kazdy handler jest izolowany od paniki. Komendy i interakcje sa obslugiwane w osobnych taskach; ciezkie komendy uzywaja defer, a renderowanie PNG dziala w `spawn_blocking` z ograniczona kolejka i licznikami metryk.
- Cache obrazow/awatarow i AniList maja limity, TTL, singleflight i negatywne cache; cache analityki panelu ma TTL i limit wpisow; sesje panelu sa ograniczone.
- SQLite (logi wiadomosci) dziala w WAL z prepared statements, wersja schematu (`PRAGMA user_version`) i wydzielonym watkiem zapisu poza runtime Tokio.
- Graceful shutdown obsluguje Ctrl+C/SIGTERM, zamyka shardy, zatrzymuje moduly i zapisuje dane z timeoutami.
- Metryki (gateway ping, czas komend/eventow, kolejka i czas renderow, czas zapisu danych) sa dostepne w `/api/v1/system/status` i `/api/v1/system/diagnostics`.

## Benchmarki

Niezalezny zestaw benchmarkow nie wymaga polaczenia z Discordem i korzysta z tymczasowego katalogu danych:

```bash
cargo run --release --locked -- --bench --bench-seconds 15
```

Raport JSON zawiera m.in. routing 10k/100k/1M syntetycznych eventow, wyszukiwanie komend, aktualizacje XP, odczyt konfiguracji (`ArcSwap`), operacje cache, renderowanie kart, zapis SQLite, serializacje JSON, operacje rownolegle, nasycenie kolejki renderowania (odrzucone zadania) oraz soak test z pomiarem RSS. Wyniki nie sa sztucznie skalowane - benchmark nalezy uruchamiac w profilu `release`.

## Weryfikacja

```bash
cargo fmt --all -- --check
cargo check --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
cargo audit
```

Workflow GitHub Actions (`.github/workflows/ci.yml`) uruchamia te kroki na Windows i Linux, audyt zaleznosci oraz smoke-test benchmarkow na Linux. Wersja toolchainu w CI jest przypieta do `1.99.1`; lokalnie uzywany jest domyslny toolchain rustup (na Windows: `stable-x86_64-pc-windows-gnu`, ktory nie wymaga linkera MSVC).

## Monitoring

`/api/v1/system/status`, `/api/v1/system/health` i `/api/v1/system/diagnostics` (po autoryzacji) raportuja:
- uptime, pamiec procesu i CPU (Linux `/proc`, Windows API procesu), liczbe watkow i procesorow,
- metryki runtime Tokio (aktywne taski, glebokosc kolejki, watki blokujace),
- gateway ping, opoznienie pierwszych odpowiedzi na interakcje, czas komend/eventow, zewnetrzne zapytania HTTP,
- kolejke renderowania (aktywne/oczekujace/maksymalne/odrzucone), czas zapisu danych i bledy dysku,
- statystyki cache (obrazy, AniList, cache analityki) i status modulow.

Metryki sa lekkimi licznikami atomowymi i probkami histogramow; nie wymagaja zewnetrznej infrastruktury.

## Różnice i ograniczenia względem Javy

Cały bot, wszystkie systemy, logi SQLite, analityka, Wrapped, grafiki, silniki custom commands/workflow/backup/automod oraz backend panelu WWW działają w Rust. Pozostałe różnice techniczne:

- **Grafiki PNG:** karty i wykresy są renderowane od nowa przez `image`/`imageproc`/`ab_glyph` z zachowaniem brandingu, układu, kolorów i tekstów, ale nie są piksel w piksel identyczne z Java2D.
- **Metryki JVM:** panel `/system/status` i `/release` nie raportują metryk JVM (bo ich nie ma) — używane są metryki procesu Rust; testy release wykonują sondy HTTP zamiast testów JVM.
- **AdminEventBus:** nie istnieje osobna szyna zdarzeń administracyjnych; workflowy są wywoływane bezpośrednio z systemów (`CUSTOM_COMMAND`, `AUTOMOD_INCIDENT`, `TICKET_CREATED`, `TICKET_CLOSED` i in.).
- **Logi wiadomości:** brak wstępnego sprawdzenia wolnego miejsca na dysku przed archiwizacją (limity rozmiaru archiwum i plików są egzekwowane).
- **Voice analytics:** sesje voice są inicjalizowane i rozliczane przez scheduler oraz przy zmianie kanału/rozłączeniu; końcowe domknięcie sesji przy nagłym zabiciu procesu nie jest gwarantowane (dane zapisuje cykliczny SaveManager).
- **Frontend panelu:** statyczne pliki React (`HTML/CSS/JS/woff2`) są serwowane przez rustowy `axum`; cały backend, auth, API, stores, release, joby i logika biznesowa są w Rust.