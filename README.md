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

## Economy 2.0 — Universal Inventory, Auction House i Quest Engine

Moduly korzystaja z jednej bazy SQLite (`data/anime-collection.db`, WAL) oraz wspolnych uslug:
`EconomyService` (`src/storage/economy.rs`), `InventoryService`/`EffectService` i `AuctionService` oraz `QuestService`/`RewardService` (`src/storage/progression.rs`).

### Komendy

- `/ekwipunek [szukaj] [kategoria] [sortowanie]` — ekwipunek, szczegoly, uzycie, wyposazenie, przekazanie, sprzedaz, wystawienie na aukcje, usuwanie, aktywne efekty.
- `/aukcje [zakladka] [sortowanie]` — centrum aukcyjne: aukcje postaci i przedmiotow, licytowanie, automatyczna licytacja, Kup teraz, obserwowane, historia, anulowanie.
- `/zadania` — zadania dzienne, postep, nagrody, bonus za komplet, seria, wymiany, historia.
- `/portfel`, `/daily`, `/sklep`, `/rynek`, `/przelew`, `/ekonomia-admin`, `/ranking majatki` — Economy Core 1.0.

### Dashboard

- `GET /api/v1/guilds/{id}/progression` — pelne dane dashboardu (ekwipunek, efekty, aukcje, zadania, statystyki, audyt).
- `GET /api/v1/guilds/{id}/progression/inventory?page=&pageSize=&search=&type=&rarity=&status=&sort=` — backendowa paginacja i filtrowanie definicji.
- `POST /api/v1/guilds/{id}/progression/items` — zapis definicji (szkic/publikacja), `POST .../items/{id}/archive`, `POST .../items/{id}/duplicate`.
- `POST .../progression/inventory/grant`, `POST .../inventory/remove`, `POST .../inventory/effects/cancel` — administracja ekwipunkiem (z powodem i audytem).
- `GET .../progression/users/{userId}` — ekwipunek, rezerwacje, aktywne efekty, zadania, historia, seria, powiadomienia.
- `GET .../progression/auctions?...`, `GET .../auctions/{id}`, `GET .../auctions/history`, `PATCH .../auctions/settings`, `POST .../auctions/{id}/cancel`.
- `GET .../progression/quests/objectives`, `GET/POST .../quests/definitions`, `POST .../quests/definitions/{id}/duplicate|archive`, `PATCH .../quests/settings`, `GET/POST .../quests/schedule`, `POST .../quests/simulate`, `POST .../quests/users/{userId}/assign|progress|complete|reset|reroll|cancel`.
- `GET/POST/DELETE .../progression/bundles` — edytor zestawow nagrod.
- `PATCH .../progression/effects/settings` — zasady laczenia boosterow (`extend`, `replace`, `max`, `reject`).
- `GET .../progression/notifications`, `POST .../progression/notifications/read`, `PATCH .../progression/preferences`.
- Strona dashboardu: `/progression.html` (link `Progresja` w `/panel-www` i `/economy.html`).

Wazne: frontend w repozytorium to zbudowane statyczne pliki React/CSS w `resources/web` (brak zrodel TS/package.json); strona `progression.html` jest samodzielna i korzysta z tych samych stylow, motywow i endpointow API.

### Model danych (migracje automatyczne w `progression::init`)

Tabele: `item_definitions`, `item_definition_versions`, `inventory_entries`, `item_instances`, `inventory_reservations`, `inventory_transactions`, `active_effects`, `auctions`, `auction_bids`, `auction_auto_bids`, `auction_watchlists`, `auction_watch_notifications`, `auction_status_history`, `auction_settlements`, `quest_definitions`, `quest_definition_versions`, `quest_assignments`, `quest_reward_claims`, `quest_streaks`, `quest_rerolls`, `quest_schedules`, `quest_settings`, `quest_event_log`, `reward_bundles`, `processed_domain_events`, `progression_notifications`, `progression_notification_preferences`, `progression_settings`.
Wszystkie rekordy serwera maja `guild_id`; `auction_settlements` i `quest_reward_claims` zapewniaja idempotencje. Wlasnosc postaci pozostaje w istniejacej tabeli `ownership` (aukcje postaci aktualizuja ja w tej samej transakcji SQLite, bez drugiej tabeli wlascicieli).

### Integracje

- Poziomy: XP Booster (`GRANT_XP_BOOST`) mnozy XP z czatu/VC; nagrody poziomow bez zmian.
- Ekonomia: Money Booster (`GRANT_MONEY_BOOST`) mnozy wylacznie nagrody za aktywnosc tekstowa/voice — nie przelewy, zwroty ani operacje administracyjne.
- Anime Collection: Roll Ticket (`GRANT_EXTRA_ROLLS`) dodaje `bonus_rolls` do `user_roll_limits` (osobny licznik, zuzywany po wykorzystaniu limitu godzinowego); Profile Frame jest rysowana na karcie postaci i podswietla panel profilu.
- Aukcje uzywaja `EconomyService` (`reserve_tx`, `release_reserved_tx`, `capture_reserved_tx`, `credit_sale_tx`) w tej samej transakcji SQLite co ekwipunek/postacie.
- Zdarzenia domenowe (`record_events`) sa deduplikowane w `processed_domain_events`; ekonomiczne emituja dopiero po zatwierdzeniu transakcji; `record_events` grupuje wiele zdarzen z jednej wiadomosci/ticka VC w jednej transakcji.
- Powiadomienia trafiaja do Notification Center (`progression_notifications`) i sa wysylane jako DM przez wspolny scheduler (`src/modules/progression_scheduler.rs`, tick 30 s); brak DM nie przerywa rozliczen.

### Rozszerzanie systemu

1. Nowy przedmiot: dodaj definicje w dashboardzie (Item Editor) lub `POST .../progression/items`; efekty wybieraj z rejestru obslugiwanych typow (`GRANT_XP_BOOST`, `GRANT_MONEY_BOOST`, `GRANT_EXTRA_ROLLS`, `GRANT_QUEST_REROLL`, `GRANT_AUCTION_SLOT`, `EQUIP_PROFILE_FRAME`, `EQUIP_PROFILE_BACKGROUND`, `GRANT_CURRENCY`, `GRANT_XP`, `GRANT_ITEM`). Warstwy nie da sie rozszerzyc dowolnym kodem/SQL — nowy typ efektu wymaga handlera w `apply_effects_tx`.
2. Nowa waluta/operacja: nie modyfikuj `economy_accounts` bezposrednio — uzywaj `EconomyService`/`*_tx` z `module`, `reason`, unikalnym `idempotency_key`.
3. Nowy typ celu zadania: dodaj wpis w `quest_objective_registry()` i obsluge w `record_events` (lub nowy event domenowy z unikalnym `event_id`).
4. Nowy typ nagrody: dodaj obsluge w `grant_reward_list` (monety, XP, przedmioty, boostery, losowania, tytuly/odznaki) i zestawy w `reward_bundles`.
5. Nowy typ aukcji: `source_type` w `auctions` + obsluga w `deliver_auction_asset`; ceny i limity zawsze waliduj po stronie backendu.

## Anime Collection - losowania, interakcje i karty postaci

### Losowania i cooldowny

- Wszystkie timestampy sa przechowywane w UTC (sekundy); strefa `Europe/Warsaw` (lub `rollResetTimezone`) sluzy wylacznie do wyrownania granic okresu odnowienia limitu i prezentacji.
- Cooldown blokuje wylacznie gdy `now < next_available_at`; dokladny moment wygasniecia pozwala na losowanie. Wyliczanie odbywa sie w `collection::next_available_at` / `cooldown_remaining_seconds`.
- Uzytkownik moze miec wiele rownoleglych aktywnych kart (domyslnie max 10, limit mozna wylaczyc: `maxActiveRollsEnabled`). Kazda karta ma wlasny `rollId`, `guildId`, `userId`, `characterId`, `channelId`, `messageId`, `price`, `createdAt`, `expiresAt` i status (`ACTIVE`, `PURCHASED`, `EXPIRED`, `CANCELLED`). Nowe losowanie nie uniewaznia poprzednich kart.
- Wygasle karty nie sa liczone jako aktywne nawet przed dzialaniem schedulera; scheduler `kolekcja` cyklicznie oznacza je jako `EXPIRED`, a po restarcie `collection::init` normalizuje statusy i wygasza przeterminowane karty.
- Przycisk „Losuj ponownie” korzysta z tej samej funkcji domenowej co `/losuj` (`generate_roll`), nie ma osobnego cooldownu, pokazuje wynik jako osobna odpowiedz (deferred ephemeral), nie zastepuje starej karty i nie pobiera limitu przy bledzie. `rerollBehavior` wybiera nowa karte publiczna na kanale albo karte ephemeral.
- Limit zakupow (`claimLimitHours`, 0 = brak limitu) i cena sa ponownie weryfikowane w transakcji `IMMEDIATE`; pobranie srodkow i zapis wlasciciela sa atomowe. Zakup anuluje pozostale aktywne oferty tej samej postaci, a stara interakcja nie pozwala kupic ponownie.

### Interakcje, autocomplete i diagnostyka

- Centralny responder (`src/utils/responder.rs`) sledzi stan per interaction ID: `UNACKNOWLEDGED`, `DEFERRED`, `RESPONDED`, `UPDATED`, `FAILED` i blokuje drugi initial response oraz drugi autocomplete.
- `FullEvent::InteractionCreate` jest dispatchowany do `EventManager` dokladnie raz (wczesniejszy podwojny dispatch powodowal wielokrotne odpowiedzi). Custom commandy sa pominiete, gdy koliduja z wbudowana komenda; autocomplete wbudowanych komend nalezy wylacznie do `CommandManager`.
- Autocomplete: bez defer/follow-up/Components V2, maks. 25 propozycji, limit czasu 1.8 s i awaryjna pusta lista przy braku odpowiedzi/bledzie.
- Logi strukturalne (tracing, target `interaction`): interaction ID, typ, komenda, handler, guild ID, stan, czas, correlation ID, kod bledu Discord (m.in. 40060) - bez tokenow.
- Diagnostyka w dashboardzie (`/collection` -> Diagnostyka): aktywne/wygasle losowania, limity i cooldowny uzytkownikow, ostatnie bledy losowania i interakcji, licznik 40060, czasy autocomplete. Operacje administracyjne (anulowanie losowania, reset cooldownu/limitow) sa w Audit Logs.

### Character Card Editor

- Generator PNG zostal zachowany i rozszerzony o `CardStyle` (`collection::CardStyle`): wymiary, kolory, typografia, uklad portretu, zaokraglenia, widocznosc elementow oraz style per rzadkosc (akcent, obramowanie, tlo). Ramki z Inventory (`PROFILE_FRAME`) i grafiki AniList sa cache'owane; render idzie przez ograniczona kolejke `utils::runtime::render`, a gotowe PNG maja osobny cache.
- Dynamiczne dane (saldo, limity, cooldown, wygasniecie) sa pod grafika jako Components V2 i nie wymuszaja ponownego renderu karty.
- Endpointy: `GET/PATCH /api/v1/guilds/{id}/collection/card-style`, `POST /api/v1/guilds/{id}/collection/card-style/preview` (podglad rzeczywiscie wygenerowanej karty z backendu), `GET /api/v1/guilds/{id}/collection/diagnostics`, `POST /api/v1/guilds/{id}/collection/admin/rolls/{rollId}/cancel`, `POST /api/v1/guilds/{id}/collection/admin/users/{userId}/reset-cooldown|reset-limits`.

## Dashboard 3.0 — Unified Control Center

Frontend znajduje sie w `frontend/` (React 18, TypeScript, Vite, Tailwind CSS, daisyUI, Lucide Icons, React Router). Repozytorium nie zawieralo wczesniej zrodel frontendu — tylko zbudowane pliki w `resources/web`; dlatego zrodla zostaly odtworzone jako `frontend/`, a poprzedni panel zostal zachowany jako `/legacy.html`. Build trafia do `resources/web/index.html` i `resources/web/assets-v3/` (`npm run build`). Nie dodano bibliotek UI poza daisyUI/Tailwind i Lucide.

### Uruchamianie frontendu

```bash
cd frontend
npm install
npm run typecheck
npm run lint
npm run test
npm run build
```

### Nowe funkcje dashboardu

- Wspolny Application Shell: sidebar (kategorie, zwijanie, tryb kompaktowy, wyszukiwanie podstron, ulubione z wlasna kolejnoscia, ostatnio odwiedzane, liczniki, mobilny drawer), topbar, breadcrumbs, status polaczenia SSE/bota, globalna wyszukiwarka Ctrl+K, centrum powiadomien, menu uzytkownika.
- Personalized Dashboard (`/`): widgety z prawdziwych danych (`/api/v1/guilds/{id}/dashboard/widgets`), dodawanie/usuwanie/zmiana rozmiaru/kolejnosci (drag & drop lub strzalki), zapis ukladu na koncie, przywracanie domyslnego ukladu.
- Personalization Studio (`/appearance`): 16 tokenow kolorow (primary/secondary/accent/neutral/base100/base200/base300/baseContent/info/success/warning/error + content), tryb jasny/ciemny/systemowy, font, skala tekstu, gestosc, zaokraglenia, obramowania, animacje, cienie, szerokosc sidebara, presety, wlasne motywy, import/eksport, podglad na zywo, ostrzezenia kontrastu WCAG. Preferencje zapisywane przez `/api/v1/me/preferences` z optimistic locking (rewizje).
- Globalny Search / Command Palette: Ctrl+K, debounce, anulowanie zapytan, ostatnie wyszukiwania, szybkie akcje, grupowanie wynikow, rozwijanie grup, wyszukiwanie po ID, filtrowanie uprawnien po stronie backendu. Backend `/search` zostal rozszerzony o kanaly, role, komendy, postacie anime, przedmioty, aukcje, zadania, transakcje, moderacje i automatyzacje.
- Universal DataTable: backendowa paginacja, sortowanie, zaznaczanie, akcje zbiorcze, eksport CSV/JSON, ukrywanie i zmiana kolejnosci kolumn, tryb kompaktowy, zapisane widoki per uzytkownik.
- Detail Drawers + Universal User Inspector (`?user=ID`): wspolny profil uzytkownika z zakladkami Overview/Activity/Leveling/Economy/Transactions/Inventory/Anime/Auctions/Quests/Achievements/Moderation/Roles/Permissions/History, deep linking i back.
- Ujednolicone strony modulow: Overview, Activity Timeline, Analytics (Date Range Picker + porownanie okresow), Notifications, Members, Leveling, Anime Collection, Economy (Overview/Transactions/Shop/Marketplace), Auction House, Inventory, Item Editor, Active Effects, Daily Quests, Quest Library, Quest Builder (z symulatorem), Quest Schedule, Reward Editor, Progression Users, Moderation, AutoMod, Audit Logs, Automations, Custom Commands, Modules, Configuration, Diagnostics, Developer Console, Permissions.
- Configuration Center (`/config`): rejestr schematow (`/config/schema`, `/config/search`) dla config.toml, Economy Core, Anime Collection, Auction House, Quest Engine i Active Effects; typowane formularze (boolean/number/duration/percentage/enum/color/Discord channel/role/user/list/object), pickery Discord, zmiany tylko zmienionych wartosci, podglad diff, sticky save bar, ochrona przed utrata zmian, konflikty rewizji (409), historia wersji w SQLite (`config_versions`), porownywanie, przywracanie jako nowa wersja, eksport/import z walidacja (dry-run). Przywracanie konfiguracji nie dotyka sald, ekwipunkow ani danych transakcyjnych.
- Diagnostics (`/diagnostics`): realne metryki procesu/hosta, historia probek CPU/RAM w sesji, progi ostrzezen, kolejki renderowania, runtime, health komponentow, zadania systemowe; brak danych oznaczany jako „niedostepne”.
- Developer Console (`/developer`): bufor logow in-memory (`tracing` RingBufferLayer, 1200 wpisow), filtrowanie poziomu/modulu/tekstu, grupowanie powtorzonych bledow z licznikiem i pierwszym/ostatnim wystapieniem, stack trace, bledy modulow z mozliwoscia oznaczenia jako rozwiazane, eksport raportu bez sekretow.
- Real-time: pojedyncze wspolne polaczenie SSE (`/api/v1/events`) z automatycznym reconnectem i exponential backoff, statusem polaczenia, odswiezaniem statusu/powiadomien oraz inwalidacja zapytan po mutacjach; dodatkowo zdarzenie `config.updated`.
- Analytics: nowe zakresy backendu (`yesterday`, `last_7_days`, `last_30_days`, `last_90_days`, `custom:YYYY-MM-DD:YYYY-MM-DD`), porownanie z poprzednim okresem, eksport JSON/CSV, wykresy SVG w kolorach motywu.

### Nowe / rozszerzone API

- `GET /api/v1/guilds/{id}/dashboard/widgets` — realne dane widgetow.
- `GET /api/v1/guilds/{id}/activity?...` — wspolna os czasu (audyt, ekonomia, ekwipunek, aukcje, zadania, moderacja) z filtrami i paginacja limitem.
- `GET /api/v1/guilds/{id}/config/schema`, `/config/search`, `/config/history`, `/config/version/{v}`, `/config/compare?a=&b=`, `/config/export`; `POST /config/import` (dry-run i zapis), `POST /config/restore`.
- `GET /api/v1/system/logs`, `GET /api/v1/system/logs/groups` — logi aplikacji i grupowanie bledow.
- `GET /api/v1/guilds/{id}/analytics?period=...` — nowe zakresy i `from`/`to` dla `period=custom`.
- `GET /api/v1/guilds/{id}/search?q=` — rozszerzone grupy wynikow.
- `PATCH /api/v1/me/preferences` — nowe pola personalizacji (`dashboardWidgets`, `sidebarFavorites`, `sidebarRecent`, `sidebarOrder`, `sidebarSections`, `sidebarCompact`, `tablePreferences`, `notificationPreferences`, `borderStyle`, `dashboardLayout`) z walidacja i limitami.

### Migracje

- Tabela SQLite `config_versions` (tworzona automatycznie w `data/anime-collection.db`) przechowuje wersje konfiguracji z aktorem, modułem, snapshotem, lista zmian, powodem i czasem.
- Preferencje wygladu pozostaja w istniejacym magazynie `web-appearance.json`; `merge_user_theme` uzupelnia nowe pola domyslne bez utraty dotychczasowych ustawien.
- Bufor logow jest ulotny (in-memory), nie zmienia plikow logow ani konfiguracji.

## Production Readiness - Command Center, Scheduler, Module Health, Message Templates

- **Command Management** (`/commands`, `GET/PATCH /api/v1/guilds/{id}/commands/{name}`, `POST .../reset`, `POST .../sync`): per-serwerowe wlaczanie/wylaczanie komend, cooldowny, wymagane role i dozwolone kanaly egzekwowane centralnie w `CommandManager::dispatch_command`; zmiany dzialaja w runtime bez ponownej rejestracji komend. Konfiguracja w `data/command-config.json`, zmiany w audycie i statystykach komend.
- **Scheduler** (`src/systems/scheduler.rs`, `GET /api/v1/guilds/{id}/admin-suite/tasks`, `POST .../tasks/{id}/run`): centralny rejestr wszystkich petli w tle (zapis danych, wygaszanie losowan, pytanie dnia, ranking tygodniowy, Wrapped, progresja, automatyzacje, backupy, porzadkowanie logow, voice tick, anime, gateway metrics). Kazdy przebieg zapisuje status, czas, blad, trigger i liczniki; wybrane zadania mozna uruchomic recznie z Diagnostics.
- **Module Health Center** (`/modules`, `POST .../admin-suite/modules/{name}/enable|disable|restart`): statusy `HEALTHY / DEGRADED / DISABLED / MISCONFIGURED / MISSING_PERMISSIONS / DEPENDENCY_UNAVAILABLE / ERROR`, opis i kategoria modulu, wykrywanie brakow konfiguracji, brakujacych uprawnien Discord (poziom serwera) i niedostepnych zaleznosci. Moduly mozna wylaczac/wlaczac z dashboardu (`data/module-config.json`), stan jest sprawdzany przy starcie i na biezaco w health.
- **Message Template Studio** (`/templates`, `GET /templates`, `GET/PATCH /templates/{id}`, `POST .../preview`, `POST .../reset`, `GET .../history`, `POST .../restore`): centralny rejestr szablonow (powitania czatu i karty powitalnej, licznik czlonkow, awans poziomu, naglowek pytania dnia, powiadomienie DM progresji) z lista placeholderow, walidacja nieznanych placeholderow i dlugosci, podgladem na zywo, nadpisaniami per serwer (`data/message-templates.json`) i historia wersji w tabeli `template_versions`.
- **Integralnosc danych i odzyskiwanie po restarcie** (`GET .../admin-suite/database`): `PRAGMA integrity_check`, `quick_check`, `foreign_key_check`, rozmiary i liczniki tabel SQLite, walidacja plikow JSON w katalogu danych, raport odzyskiwania po starcie (wygaszenie nieaktualnych kart losowan, wygasle efekty/rezerwacje, rozliczenie aukcji po downtime). Szczegoly w `PRODUCTION_READINESS.md`.
- **Konfiguracja**: nowe klucze `discord.welcome.*` (tresci powitan), `discord.tickets.close-countdown-seconds`, `discord.tickets.max-archive-messages`, `wrapped.interactive.max-sessions`, `wrapped.interactive.session-ttl-seconds`; `ConfigFile::load` uzupelnia brakujace domyslne klucze z szablonu bez nadpisywania wartosci uzytkownika, a `/config/coverage` raportuje pokrycie i wykluczenia (sekrety redagowane jako `***`).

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