use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine;
use chrono::{Datelike, Duration as ChronoDuration, NaiveDate, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use image::RgbaImage;
use serde_json::{json, Value};
use serenity::all::{
    ButtonStyle, Channel, CommandInteraction, CommandOptionType, ComponentInteraction,
    ComponentInteractionDataKind, CreateActionRow, CreateButton, CreateCommand,
    CreateCommandOption, CreateComponent, CreateInteractionResponse,
    CreateInteractionResponseMessage, CreateSelectMenu, CreateSelectMenuKind,
    CreateSelectMenuOption, EditAttachments, EditInteractionResponse, EditMessage,
    GenericChannelId, GuildId, Message, MessageFlags, MessageId, UserId,
};

use crate::core::{
    AutocompleteHandler, AutocompleteRegistration, BoxFuture, ButtonHandler, ButtonRegistration,
    CommandRegistration, SelectHandler, SelectRegistration, SlashCommand,
};
use crate::storage::anime::{
    epoch_seconds, AnimeSettings, Publication, Recommendation, Subscription, WatchEntry,
};
use crate::ui::{self, Panel};
use crate::utils::anilist;
use crate::utils::interaction::{
    actor_id, autocomplete_query, component_defer, component_reply_panel, component_update_panel,
    defer, edit_panel, integer_option, is_admin, reply_panel, respond_autocomplete,
    send_panel_to_channel, string_option, subcommand,
};
use crate::utils::translate;

static ANIME_PUBLISHING: AtomicBool = AtomicBool::new(false);
static ANIME_REFRESHING: AtomicBool = AtomicBool::new(false);
static ANIME_NOTIFY_RUNNING: AtomicBool = AtomicBool::new(false);

// ============================================================================
// AniList queries
// ============================================================================

const MEDIA_LIST_QUERY: &str = r#"
query ($page: Int, $perPage: Int, $sort: [MediaSort], $season: MediaSeason,
       $seasonYear: Int, $format: MediaFormat, $status: MediaStatus,
       $search: String, $genre: String, $from: FuzzyDateInt, $to: FuzzyDateInt) {
  Page(page: $page, perPage: $perPage) {
    pageInfo { total currentPage lastPage hasNextPage }
    media(type: ANIME, isAdult: false, sort: $sort, season: $season,
          seasonYear: $seasonYear, format: $format, status: $status,
          search: $search, genre: $genre,
          startDate_greater: $from, startDate_lesser: $to) {
      id
      title { english romaji native }
      coverImage { extraLarge large }
      bannerImage
      genres
      averageScore
      popularity
      trending
      episodes
      duration
      format
      status
      season
      seasonYear
      studios(isMain: true) { nodes { name } }
      siteUrl
      isAdult
      externalLinks { site url type }
      nextAiringEpisode { airingAt episode }
      description(asHtml: false)
      trailer { site id thumbnail }
    }
  }
}
"#;

const MEDIA_DETAILS_QUERY: &str = r#"
query ($id: Int) {
  Media(id: $id, type: ANIME) {
    id
    title { english romaji native }
    coverImage { extraLarge large }
    bannerImage
    genres
    averageScore
    popularity
    trending
    episodes
    duration
    format
    status
    season
    seasonYear
    studios(isMain: true) { nodes { name } }
    siteUrl
    isAdult
    externalLinks { site url type }
    nextAiringEpisode { airingAt episode }
    description(asHtml: false)
    trailer { site id thumbnail }
  }
}
"#;

const SCHEDULE_QUERY: &str = r#"
query ($from: Int, $to: Int, $page: Int, $perPage: Int) {
  Page(page: $page, perPage: $perPage) {
    pageInfo { total currentPage lastPage hasNextPage }
    airingSchedules(airingAt_greater: $from, airingAt_lesser: $to, sort: TIME) {
      id
      airingAt
      episode
      media {
        id
        title { english romaji native }
        coverImage { extraLarge large }
        bannerImage
        genres
        averageScore
        popularity
        trending
        episodes
        duration
        format
        status
        season
        seasonYear
        studios(isMain: true) { nodes { name } }
        siteUrl
        isAdult
        externalLinks { site url type }
        nextAiringEpisode { airingAt episode }
        description(asHtml: false)
        trailer { site id thumbnail }
      }
    }
  }
}
"#;

const TOP_QUERY: &str = r#"
query ($page: Int, $perPage: Int, $sort: [MediaSort]) {
  Page(page: $page, perPage: $perPage) {
    media(type: ANIME, isAdult: false, sort: $sort) {
      id
      title { romaji english }
      siteUrl
      averageScore
      format
      seasonYear
    }
  }
}
"#;

const RANDOM_QUERY: &str = r#"
query ($page: Int) {
  Page(page: $page, perPage: 20) {
    media(type: ANIME, isAdult: false, sort: POPULARITY_DESC) {
      id
      title { romaji english }
      description(asHtml: false)
      genres
      averageScore
      episodes
      format
      status
      seasonYear
      siteUrl
      coverImage { extraLarge large }
    }
  }
}
"#;

const RANDOM_QUERY_GENRE: &str = r#"
query ($page: Int, $genre: String) {
  Page(page: $page, perPage: 20) {
    media(type: ANIME, isAdult: false, sort: POPULARITY_DESC, genre: $genre) {
      id
      title { romaji english }
      description(asHtml: false)
      genres
      averageScore
      episodes
      format
      status
      seasonYear
      siteUrl
      coverImage { extraLarge large }
    }
  }
}
"#;

const SEASON_CHART_QUERY: &str = r#"
query ($season: MediaSeason, $year: Int) {
  Page(perPage: 12) {
    media(type: ANIME, isAdult: false, season: $season, seasonYear: $year, sort: POPULARITY_DESC) {
      id
      title { romaji english }
      siteUrl
      averageScore
      coverImage { extraLarge large }
    }
  }
}
"#;

const TTL_SCHEDULE: u64 = 300;
const TTL_WEEK: u64 = 900;
const TTL_LIST: u64 = 900;
const TTL_MEDIA: u64 = 3600;

fn ttl_schedule() -> u64 {
    crate::state::try_state()
        .map(|state| state.anime.settings().cache_schedule_seconds.max(30) as u64)
        .unwrap_or(TTL_SCHEDULE)
}

fn ttl_week() -> u64 {
    crate::state::try_state()
        .map(|state| state.anime.settings().cache_week_seconds.max(30) as u64)
        .unwrap_or(TTL_WEEK)
}

fn ttl_list() -> u64 {
    crate::state::try_state()
        .map(|state| state.anime.settings().cache_list_seconds.max(30) as u64)
        .unwrap_or(TTL_LIST)
}

fn ttl_media() -> u64 {
    crate::state::try_state()
        .map(|state| state.anime.settings().cache_media_seconds.max(30) as u64)
        .unwrap_or(TTL_MEDIA)
}

// ============================================================================
// Generic helpers
// ============================================================================

fn jstr(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn opt_str(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|text| !text.trim().is_empty())
}

fn ji64(value: &Value, key: &str, fallback: i64) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or(fallback)
}

fn safe_url(value: &str) -> bool {
    let value = value.trim();
    if value.is_empty() {
        return false;
    }
    match reqwest::Url::parse(value) {
        Ok(url) => matches!(url.scheme(), "http" | "https") && url.host_str().is_some(),
        Err(_) => false,
    }
}

fn first_non_blank(values: &[&str]) -> Option<String> {
    for value in values {
        if !value.trim().is_empty() {
            return Some((*value).to_string());
        }
    }
    None
}

fn default_icon() -> String {
    "https://cdn.discordapp.com/embed/avatars/0.png".to_string()
}

fn bot_avatar(ctx: &serenity::all::Context) -> String {
    let user = ctx.cache.current_user();
    user.avatar_url().unwrap_or_else(|| user.face())
}

fn icon_for(ctx: &serenity::all::Context, guild_id: Option<GuildId>) -> String {
    if let Some(id) = guild_id
        && let Some(guild) = ctx.cache.guild(id)
            && let Some(url) = guild.icon_url()
                && safe_url(&url) {
                    return url;
                }
    bot_avatar(ctx)
}

fn panel_icon(ctx: &serenity::all::Context) -> String {
    bot_avatar(ctx)
}

fn header_icon(settings: &AnimeSettings, fallback: &str) -> String {
    if safe_url(&settings.header_icon) {
        settings.header_icon.clone()
    } else if safe_url(fallback) {
        fallback.to_string()
    } else {
        default_icon()
    }
}

pub(crate) fn parse_tz(name: &str) -> Tz {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return chrono_tz::Europe::Warsaw;
    }
    trimmed.parse::<Tz>().unwrap_or(chrono_tz::Europe::Warsaw)
}

pub(crate) fn local_dt(tz: Tz, date: NaiveDate, hour: u32, minute: u32) -> Option<chrono::DateTime<Tz>> {
    let naive = date.and_hms_opt(hour, minute, 0)?;
    tz.from_local_datetime(&naive).earliest()
}

fn start_epoch(date: NaiveDate, tz: Tz) -> i64 {
    match local_dt(tz, date, 0, 0) {
        Some(dt) => dt.timestamp(),
        None => date
            .and_hms_opt(0, 0, 0)
            .map(|naive| naive.and_utc().timestamp())
            .unwrap_or(0),
    }
}

pub(crate) fn today_in(tz: Tz) -> NaiveDate {
    Utc::now().with_timezone(&tz).date_naive()
}

fn weekday_pl(date: NaiveDate) -> &'static str {
    match date.weekday() {
        chrono::Weekday::Mon => "Poniedziałek",
        chrono::Weekday::Tue => "Wtorek",
        chrono::Weekday::Wed => "Środa",
        chrono::Weekday::Thu => "Czwartek",
        chrono::Weekday::Fri => "Piątek",
        chrono::Weekday::Sat => "Sobota",
        chrono::Weekday::Sun => "Niedziela",
    }
}

fn month_pl(month: u32) -> &'static str {
    match month {
        1 => "stycznia",
        2 => "lutego",
        3 => "marca",
        4 => "kwietnia",
        5 => "maja",
        6 => "czerwca",
        7 => "lipca",
        8 => "sierpnia",
        9 => "września",
        10 => "października",
        11 => "listopada",
        _ => "grudnia",
    }
}

fn long_date_pl(date: NaiveDate) -> String {
    format!(
        "{}, {} {} {}",
        weekday_pl(date),
        date.day(),
        month_pl(date.month()),
        date.year()
    )
}

fn day_short(date: NaiveDate) -> String {
    format!("{:02}.{:02}", date.day(), date.month())
}

fn current_season() -> &'static str {
    let month = Utc::now()
        .with_timezone(&chrono_tz::Europe::Warsaw)
        .month();
    match month {
        12 | 1 | 2 => "WINTER",
        3..=5 => "SPRING",
        6..=8 => "SUMMER",
        _ => "FALL",
    }
}

fn next_season(season: &str) -> &'static str {
    match season {
        "WINTER" => "SPRING",
        "SPRING" => "SUMMER",
        "SUMMER" => "FALL",
        "FALL" => "WINTER",
        _ => "WINTER",
    }
}

fn next_season_year(today: NaiveDate, season: &str) -> i64 {
    let year = today.year() as i64;
    if season == "FALL" || (season == "WINTER" && today.month() == 12) {
        year + 1
    } else {
        year
    }
}

fn season_label(season: &str) -> &str {
    match season {
        "WINTER" => "Winter",
        "SPRING" => "Spring",
        "SUMMER" => "Summer",
        "FALL" => "Fall",
        _ => season,
    }
}

fn format_label(format: &str) -> String {
    match format {
        "TV" => "TV".to_string(),
        "TV_SHORT" => "TV Short".to_string(),
        "ONA" => "ONA".to_string(),
        "OVA" => "OVA".to_string(),
        "MOVIE" => "Film".to_string(),
        "SPECIAL" => "Special".to_string(),
        "MUSIC" => "Music".to_string(),
        "" => "-".to_string(),
        other => other.to_string(),
    }
}

fn status_label(status: &str) -> String {
    match status {
        "RELEASING" => "W trakcie emisji".to_string(),
        "FINISHED" => "Zakończone".to_string(),
        "NOT_YET_RELEASED" => "Zapowiedziane".to_string(),
        "CANCELLED" => "Anulowane".to_string(),
        "HIATUS" => "Wstrzymane".to_string(),
        "" => "Nieznany".to_string(),
        other => other.to_string(),
    }
}

fn watch_status_label(status: &str) -> &'static str {
    match status {
        "WATCHING" => "Oglądam",
        "COMPLETED" => "Ukończone",
        "PAUSED" => "Wstrzymane",
        "DROPPED" => "Porzucone",
        _ => "Planuję obejrzeć",
    }
}

fn sanitize_title(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if ch.is_control() {
            out.push(' ');
            continue;
        }
        match ch {
            '[' => out.push('('),
            ']' => out.push(')'),
            '*' | '>' | '~' => {}
            '_' => out.push(' '),
            '`' => out.push('\''),
            '|' => out.push('/'),
            _ => out.push(ch),
        }
    }
    out.trim().to_string()
}

fn short_title(title: &str, max: usize) -> String {
    let safe = sanitize_title(title);
    let count = safe.chars().count();
    if count <= max {
        return safe;
    }
    let take = max.saturating_sub(1).max(1);
    let mut out: String = safe.chars().take(take).collect();
    out = out.trim_end().to_string();
    out.push('.');
    out
}

fn strip_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for ch in text.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                if in_tag {
                    in_tag = false;
                } else {
                    out.push(ch);
                }
            }
            _ => {
                if !in_tag {
                    out.push(ch);
                }
            }
        }
    }
    out
}

fn strip_markdown_links(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '['
            && let Some(close) = (i + 1..chars.len()).find(|&j| chars[j] == ']')
                && close + 1 < chars.len() && chars[close + 1] == '('
                    && let Some(end) = (close + 2..chars.len()).find(|&j| chars[j] == ')') {
                        for ch in &chars[i + 1..close] {
                            out.push(*ch);
                        }
                        i = end + 1;
                        continue;
                    }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn collapse_spaces(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut last_space = false;
    for ch in line.chars() {
        if ch == ' ' || ch == '\t' {
            if !last_space {
                out.push(' ');
            }
            last_space = true;
        } else {
            out.push(ch);
            last_space = false;
        }
    }
    out.trim().to_string()
}

fn sanitize_description(value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    let mut text = value.to_string();
    for (from, to) in [
        ("<br>", "\n"),
        ("<br/>", "\n"),
        ("<br />", "\n"),
        ("<BR>", "\n"),
        ("<BR/>", "\n"),
        ("</p>", "\n"),
        ("</P>", "\n"),
    ] {
        text = text.replace(from, to);
    }
    let mut text = strip_tags(&text);
    text = strip_markdown_links(&text);
    for (from, to) in [
        ("[", "("),
        ("]", ")"),
        ("`", "'"),
        ("*", ""),
        ("_", " "),
        ("~", ""),
        ("|", "/"),
        (">", ""),
        ("#", ""),
        ("@everyone", "@ everyone"),
        ("@here", "@ here"),
        ("&amp;", "&"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#039;", "'"),
        ("&nbsp;", " "),
    ] {
        text = text.replace(from, to);
    }
    let cleaned: String = text
        .chars()
        .filter(|ch| *ch == '\n' || !ch.is_control())
        .collect();
    let lines: Vec<String> = cleaned.split('\n').map(collapse_spaces).collect();
    let mut result = lines.join("\n");
    while result.contains("\n\n\n") {
        result = result.replace("\n\n\n", "\n\n");
    }
    let result = result.trim().to_string();
    if result.chars().count() > 900 {
        let mut truncated: String = result.chars().take(899).collect();
        truncated = truncated.trim_end().to_string();
        truncated.push('.');
        truncated
    } else {
        result
    }
}

fn encode_genre(genre: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(genre.as_bytes())
}

fn decode_genre(encoded: &str) -> Option<String> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(encoded)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
}

// ============================================================================
// Media model & AniList service
// ============================================================================

#[derive(Clone, Debug, Default)]
struct StreamLink {
    site: String,
    url: String,
    kind: String,
}

#[derive(Clone, Debug, Default)]
struct Media {
    id: i64,
    title: String,
    romaji: String,
    native: String,
    cover: String,
    banner: String,
    description: String,
    genres: Vec<String>,
    average_score: i64,
    popularity: i64,
    episodes: i64,
    duration: i64,
    format: String,
    status: String,
    #[allow(dead_code)]
    season: String,
    #[allow(dead_code)]
    season_year: i64,
    studios: Vec<String>,
    site_url: String,
    adult: bool,
    links: Vec<StreamLink>,
    next_airing: Option<(i64, i64)>,
    trailer_url: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct MediaPage {
    items: Vec<Media>,
    page: i64,
    last_page: i64,
    total: i64,
}

#[derive(Clone, Debug, Default)]
struct Airing {
    airing_at: i64,
    episode: i64,
    platform: String,
    media: Media,
}

fn parse_media(value: &Value) -> Option<Media> {
    if !value.is_object() {
        return None;
    }
    let title_obj = value.get("title");
    let english = title_obj
        .and_then(|t| t.get("english"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let romaji = title_obj
        .and_then(|t| t.get("romaji"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let native = title_obj
        .and_then(|t| t.get("native"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let title = first_non_blank(&[english, romaji, native])?;

    let mut cover = String::new();
    if let Some(image) = value.get("coverImage").filter(|v| v.is_object()) {
        for key in ["extraLarge", "large"] {
            if let Some(text) = image.get(key).and_then(Value::as_str)
                && safe_url(text) {
                    cover = text.to_string();
                    break;
                }
        }
    }

    let genres = value
        .get("genres")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let studios = value
        .get("studios")
        .and_then(|s| s.get("nodes"))
        .and_then(Value::as_array)
        .map(|nodes| {
            nodes
                .iter()
                .filter_map(|node| node.get("name").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let mut links = Vec::new();
    if let Some(array) = value.get("externalLinks").and_then(Value::as_array) {
        for element in array {
            if !element.is_object() {
                continue;
            }
            let url = jstr(element, "url");
            if !safe_url(&url) {
                continue;
            }
            let site = opt_str(element, "site")
                .or_else(|| opt_str(element, "name"))
                .unwrap_or_default();
            links.push(StreamLink {
                site,
                url,
                kind: jstr(element, "type"),
            });
        }
    }

    let next_airing = value
        .get("nextAiringEpisode")
        .filter(|v| v.is_object())
        .and_then(|next| {
            let airing_at = ji64(next, "airingAt", 0);
            (airing_at > 0).then(|| (airing_at, ji64(next, "episode", 0)))
        });

    let id = ji64(value, "id", 0);
    let raw_site = jstr(value, "siteUrl");
    let site_url = if safe_url(&raw_site) {
        raw_site
    } else {
        format!("https://anilist.co/anime/{id}")
    };
    let raw_banner = jstr(value, "bannerImage");
    let banner = if safe_url(&raw_banner) {
        raw_banner
    } else {
        String::new()
    };
    let trailer_url = value.get("trailer").filter(|v| v.is_object()).and_then(|t| {
        let site = jstr(t, "site");
        let trailer_id = jstr(t, "id");
        let url = if site.eq_ignore_ascii_case("YouTube") && !trailer_id.trim().is_empty() {
            format!("https://www.youtube.com/watch?v={trailer_id}")
        } else {
            String::new()
        };
        safe_url(&url).then_some(url)
    });

    Some(Media {
        id,
        title: sanitize_title(&title),
        romaji: sanitize_title(romaji),
        native: sanitize_title(native),
        cover,
        banner,
        description: sanitize_description(&jstr(value, "description")),
        genres,
        average_score: ji64(value, "averageScore", 0),
        popularity: ji64(value, "popularity", 0),
        episodes: ji64(value, "episodes", 0),
        duration: ji64(value, "duration", 0),
        format: jstr(value, "format"),
        status: jstr(value, "status"),
        season: jstr(value, "season"),
        season_year: ji64(value, "seasonYear", 0),
        studios,
        site_url,
        adult: value
            .get("isAdult")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        links,
        next_airing,
        trailer_url,
    })
}

fn parse_media_page(data: &Value) -> Option<MediaPage> {
    let page = data.get("Page")?;
    let items = page
        .get("media")
        .and_then(Value::as_array)
        .map(|array| {
            array
                .iter()
                .filter_map(parse_media)
                .filter(|media| !media.adult)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let info = page.get("pageInfo");
    let current_page = info
        .and_then(|i| i.get("currentPage"))
        .and_then(Value::as_i64)
        .unwrap_or(1);
    let last_page = info
        .and_then(|i| i.get("lastPage"))
        .and_then(Value::as_i64)
        .unwrap_or(1);
    let total = info
        .and_then(|i| i.get("total"))
        .and_then(Value::as_i64)
        .unwrap_or(items.len() as i64);
    Some(MediaPage {
        items,
        page: current_page,
        last_page: last_page.max(1),
        total,
    })
}

struct MediaParams<'a> {
    page: i64,
    per_page: i64,
    sort: &'a str,
    season: Option<&'a str>,
    year: Option<i64>,
    format: Option<&'a str>,
    status: Option<&'a str>,
    search: Option<&'a str>,
    genre: Option<&'a str>,
    year_from: Option<i64>,
    year_to: Option<i64>,
    ttl: u64,
}

impl<'a> MediaParams<'a> {
    #[allow(dead_code)]
    fn list(sort: &'a str, page: i64, per_page: i64, ttl: u64) -> Self {
        Self {
            page,
            per_page,
            sort,
            season: None,
            year: None,
            format: None,
            status: None,
            search: None,
            genre: None,
            year_from: None,
            year_to: None,
            ttl,
        }
    }
}

async fn query_media(params: MediaParams<'_>) -> Option<MediaPage> {
    let mut vars = serde_json::Map::new();
    vars.insert("page".into(), json!(params.page.max(1)));
    vars.insert("perPage".into(), json!(params.per_page.clamp(1, 50)));
    vars.insert("sort".into(), json!([params.sort]));
    if let Some(season) = params.season.filter(|s| !s.trim().is_empty()) {
        vars.insert("season".into(), json!(season));
    }
    if let Some(year) = params.year.filter(|y| *y > 0) {
        vars.insert("seasonYear".into(), json!(year));
    }
    if let Some(format) = params.format.filter(|s| !s.trim().is_empty()) {
        vars.insert("format".into(), json!(format));
    }
    if let Some(status) = params.status.filter(|s| !s.trim().is_empty()) {
        vars.insert("status".into(), json!(status));
    }
    if let Some(search) = params.search.filter(|s| !s.trim().is_empty()) {
        vars.insert("search".into(), json!(search));
    }
    if let Some(genre) = params.genre.filter(|s| !s.trim().is_empty()) {
        vars.insert("genre".into(), json!(genre));
    }
    if let Some(year) = params.year_from.filter(|y| *y > 0) {
        vars.insert("from".into(), json!(year * 10000 + 101));
    }
    if let Some(year) = params.year_to.filter(|y| *y > 0) {
        vars.insert("to".into(), json!(year * 10000 + 1231));
    }
    let data = anilist::query(MEDIA_LIST_QUERY, Value::Object(vars), params.ttl).await?;
    parse_media_page(&data)
}

async fn fetch_details(id: i64) -> Option<Media> {
    let data = anilist::query(MEDIA_DETAILS_QUERY, json!({ "id": id }), ttl_media()).await?;
    let media = parse_media(data.get("Media")?)?;
    if media.adult {
        None
    } else {
        Some(media)
    }
}

async fn fetch_schedules(from: i64, to: i64, ttl: u64) -> Option<Vec<Airing>> {
    let mut all = Vec::new();
    let mut page = 1i64;
    let mut last = 1i64;
    let mut first = true;
    loop {
        let data = anilist::query(
            SCHEDULE_QUERY,
            json!({ "from": from, "to": to, "page": page, "perPage": 50 }),
            ttl,
        )
        .await?;
        let root = data.get("Page")?;
        if let Some(array) = root.get("airingSchedules").and_then(Value::as_array) {
            for element in array {
                let Some(media) = element.get("media").and_then(parse_media) else {
                    continue;
                };
                if media.adult {
                    continue;
                }
                let airing_at = ji64(element, "airingAt", 0);
                if airing_at <= 0 {
                    continue;
                }
                let episode = ji64(element, "episode", -1);
                let platform = media
                    .links
                    .iter()
                    .find(|link| link.kind.eq_ignore_ascii_case("STREAMING"))
                    .map(|link| link.site.clone())
                    .unwrap_or_default();
                all.push(Airing {
                    airing_at,
                    episode,
                    platform,
                    media,
                });
            }
        }
        if first {
            last = root
                .get("pageInfo")
                .and_then(|i| i.get("lastPage"))
                .and_then(Value::as_i64)
                .unwrap_or(1);
            first = false;
        }
        page += 1;
        if page > last.min(6) {
            break;
        }
    }
    all.sort_by_key(|airing| airing.airing_at);
    Some(all)
}

// ============================================================================
// Browse views & panels
// ============================================================================

#[derive(Clone, Debug)]
struct AnimeView {
    key: String,
    date: Option<NaiveDate>,
    page: i64,
    format: Option<String>,
    filter: Option<String>,
    season: Option<String>,
    year: i64,
    sort: String,
    per_page: i64,
    search: Option<String>,
}

impl AnimeView {
    fn schedule(key: &str, date: Option<NaiveDate>, per_page: i64) -> Self {
        Self {
            key: key.to_string(),
            date,
            page: 1,
            format: None,
            filter: None,
            season: None,
            year: 0,
            sort: "POPULARITY_DESC".to_string(),
            per_page,
            search: None,
        }
    }

    fn search(term: &str, per_page: i64) -> Self {
        Self {
            key: "search".to_string(),
            date: None,
            page: 1,
            format: None,
            filter: None,
            season: None,
            year: 0,
            sort: "POPULARITY_DESC".to_string(),
            per_page,
            search: Some(term.to_string()),
        }
    }

    #[allow(dead_code)]
    fn page(mut self, page: i64) -> Self {
        self.page = page.max(1);
        self
    }
}

#[derive(Clone, Debug, Default)]
struct PreviewItem {
    id: i64,
    title: String,
    genres: Vec<String>,
    airing_at: i64,
    episode: i64,
    platform: String,
    url: String,
    cover: String,
    score: i64,
    format: String,
    episodes: i64,
    #[allow(dead_code)]
    status: String,
    #[allow(dead_code)]
    season: String,
    #[allow(dead_code)]
    year: i64,
}

#[derive(Clone, Debug)]
struct PanelData {
    title: String,
    subtitle: String,
    stats: String,
    items: Vec<PreviewItem>,
    page: i64,
    last_page: i64,
    #[allow(dead_code)]
    total: usize,
    next: Option<PreviewItem>,
}

fn preview_from_media(media: &Media) -> PreviewItem {
    let platforms: Vec<String> = media
        .links
        .iter()
        .filter(|link| link.kind.eq_ignore_ascii_case("STREAMING"))
        .map(|link| link.site.trim().to_string())
        .filter(|site| !site.is_empty())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let platform = if platforms.is_empty() {
        "brak danych".to_string()
    } else {
        platforms.join(", ")
    };
    PreviewItem {
        id: media.id,
        title: media.title.clone(),
        genres: media.genres.clone(),
        airing_at: media.next_airing.map(|(at, _)| at).unwrap_or(0),
        episode: media.next_airing.map(|(_, ep)| ep).unwrap_or(0),
        platform,
        url: media.site_url.clone(),
        cover: media.cover.clone(),
        score: media.average_score,
        format: media.format.clone(),
        episodes: media.episodes,
        status: media.status.clone(),
        season: media.season.clone(),
        year: media.season_year,
    }
}

fn preview_from_airing(airing: &Airing) -> PreviewItem {
    PreviewItem {
        id: airing.media.id,
        title: airing.media.title.clone(),
        genres: airing.media.genres.clone(),
        airing_at: airing.airing_at,
        episode: airing.episode,
        platform: airing.platform.clone(),
        url: airing.media.site_url.clone(),
        cover: airing.media.cover.clone(),
        score: airing.media.average_score,
        format: airing.media.format.clone(),
        episodes: airing.media.episodes,
        status: airing.media.status.clone(),
        season: airing.media.season.clone(),
        year: airing.media.season_year,
    }
}

fn first_upcoming(items: &[PreviewItem], now: i64) -> Option<PreviewItem> {
    items
        .iter()
        .filter(|item| item.airing_at > now)
        .min_by_key(|item| item.airing_at)
        .cloned()
}

fn filter_airings(
    items: &[Airing],
    format: Option<&str>,
    filter: Option<&str>,
    allowed: &[String],
    now: i64,
) -> Vec<Airing> {
    let mut result = Vec::new();
    for airing in items {
        if !allowed.is_empty() && !allowed.iter().any(|f| f == &airing.media.format) {
            continue;
        }
        if let Some(format) = format.filter(|f| !f.trim().is_empty())
            && !airing.media.format.eq_ignore_ascii_case(format) {
                continue;
            }
        if let Some(filter) = filter {
            if filter.eq_ignore_ascii_case("aired") && airing.airing_at > now {
                continue;
            }
            if filter.eq_ignore_ascii_case("upcoming") && airing.airing_at <= now {
                continue;
            }
            if let Some(genre) = filter.strip_prefix("genre:")
                && !airing
                    .media
                    .genres
                    .iter()
                    .any(|g| g.eq_ignore_ascii_case(genre))
                {
                    continue;
                }
        }
        result.push(airing.clone());
    }
    result
}

fn list_genre(view: &AnimeView) -> Option<&str> {
    view.filter
        .as_deref()
        .and_then(|filter| filter.strip_prefix("genre:"))
}

fn sort_label(sort: &str) -> &'static str {
    match sort {
        "SCORE_DESC" => "najwyżej oceniane",
        "TRENDING_DESC" => "trending",
        "START_DATE_DESC" => "najnowsze",
        _ => "najpopularniejsze",
    }
}

fn empty_title(view: &str) -> &'static str {
    match view {
        "today" => "Dzisiaj bez premier",
        "tomorrow" => "Jutro bez premier",
        "yesterday" => "Wczoraj bez premier",
        "week" => "Brak premier w tym tygodniu",
        "season" | "nextseason" => "Brak anime w tym sezonie",
        _ => "Brak wyników",
    }
}

fn empty_note(view: &str) -> &'static str {
    match view {
        "today" => "Na ten dzień AniList nie przewiduje żadnych nowych odcinków.",
        "tomorrow" => "AniList nie przewiduje jutro żadnych nowych odcinków.",
        "week" => "W najbliższych siedmiu dniach nie ma zaplanowanych premier.",
        _ => "Zmień widok lub spróbuj ponownie później.",
    }
}

fn schedule_status(item: &PreviewItem, now: i64) -> String {
    if item.airing_at <= 0 {
        return "⏳ Oczekiwanie na informacje".to_string();
    }
    let episode = if item.episode > 0 {
        format!("Odcinek **{}** · ", item.episode)
    } else {
        String::new()
    };
    if item.airing_at <= now {
        format!("{episode}<t:{}:t> · ✓ Wyemitowano", item.airing_at)
    } else {
        format!("{episode}<t:{}:R> · ◷ Nadchodzący odcinek", item.airing_at)
    }
}

fn genres_line(genres: &[String]) -> String {
    genres.iter().take(3).cloned().collect::<Vec<_>>().join(" · ")
}

async fn anime_panel_data(
    view: &AnimeView,
    settings: &AnimeSettings,
) -> Result<(PanelData, Option<Vec<u8>>), String> {
    let tz = parse_tz(&settings.timezone);
    let today = today_in(tz);
    let now = Utc::now().timestamp();
    let key = view.key.as_str();
    let requested_per_page = if view.per_page > 0 {
        view.per_page.clamp(1, 4)
    } else {
        (settings.per_page as i64).clamp(1, 4)
    };

    match key {
        "season" | "nextseason" => {
            let next = key == "nextseason";
            let cur_season = current_season();
            let season = view
                .season
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| {
                    if next {
                        next_season(cur_season).to_string()
                    } else {
                        cur_season.to_string()
                    }
                });
            let year = if view.year > 0 {
                view.year
            } else if next {
                next_season_year(today, cur_season)
            } else {
                today.year() as i64
            };
            let sort = if view.sort.trim().is_empty() {
                "POPULARITY_DESC"
            } else {
                view.sort.as_str()
            };
            let per_page = (settings.per_page as i64).clamp(1, 4);
            let page = query_media(MediaParams {
                page: view.page.max(1),
                per_page,
                sort,
                season: Some(season.as_str()),
                year: Some(year),
                format: view.format.as_deref(),
                status: None,
                search: None,
                genre: list_genre(view),
                year_from: None,
                year_to: None,
                ttl: ttl_media(),
            })
            .await
            .ok_or_else(|| "AniList nie odpowiedzial poprawnie.".to_string())?;
            let items: Vec<PreviewItem> = page.items.iter().map(preview_from_media).collect();
            let next_item = first_upcoming(&items, now);
            let label = format!("{} {}", season_label(&season), year);
            let stats = format!(
                "**{}** wyników  ·  strona **{}/{}**",
                page.total,
                page.page,
                page.last_page.max(1)
            );
            let chart_items: Vec<(String, f64)> = page
                .items
                .iter()
                .filter(|media| media.average_score > 0)
                .take(12)
                .map(|media| (short_title(&media.title, 24), media.average_score as f64))
                .collect();
            let chart = if chart_items.is_empty() {
                None
            } else {
                Some(crate::ui::charts::horizontal_bars(
                    &format!("Sezon {label} — oceny"),
                    &chart_items,
                    "pkt",
                ))
            };
            let mut subtitle = format!("{label}  ·  {}", sort_label(sort));
            if let Some(format) = view.format.as_deref().filter(|f| !f.is_empty()) {
                subtitle.push_str(&format!("  ·  {format}"));
            }
            let data = PanelData {
                title: "Sezon anime".to_string(),
                subtitle,
                stats,
                total: page.total.max(0) as usize,
                items,
                page: page.page,
                last_page: page.last_page.max(1),
                next: next_item,
            };
            Ok((data, chart))
        }
        "trending" | "popular" | "top" | "search" => {
            let per_page = (settings.per_page as i64).clamp(1, 4);
            let format = view.format.as_deref();
            let genre = list_genre(view);
            let ttl = if key == "trending" || key == "search" {
                ttl_list()
            } else {
                ttl_media()
            };
            let (sort, title, subtitle) = match key {
                "trending" => ("TRENDING_DESC", "Trending", "Obecnie popularne na AniList".to_string()),
                "popular" => (
                    "POPULARITY_DESC",
                    "Najpopularniejsze",
                    "Ranking popularności AniList".to_string(),
                ),
                "top" => (
                    "SCORE_DESC",
                    "Najwyżej oceniane",
                    "Ranking ocen AniList".to_string(),
                ),
                _ => {
                    let term = view.search.clone().unwrap_or_default();
                    ("SEARCH_MATCH", "Wyniki wyszukiwania", format!("Fraza: {term}"))
                }
            };
            let search = if key == "search" {
                view.search.as_deref()
            } else {
                None
            };
            let page = query_media(MediaParams {
                page: view.page.max(1),
                per_page,
                sort,
                season: None,
                year: None,
                format,
                status: None,
                search,
                genre,
                year_from: None,
                year_to: None,
                ttl,
            })
            .await
            .ok_or_else(|| "AniList nie odpowiedzial poprawnie.".to_string())?;
            let items: Vec<PreviewItem> = page.items.iter().map(preview_from_media).collect();
            let next_item = first_upcoming(&items, now);
            let stats = format!(
                "**{}** wyników  ·  strona **{}/{}**",
                page.total,
                page.page,
                page.last_page.max(1)
            );
            let data = PanelData {
                title: title.to_string(),
                subtitle,
                stats,
                total: page.total.max(0) as usize,
                items,
                page: page.page,
                last_page: page.last_page.max(1),
                next: next_item,
            };
            Ok((data, None))
        }
        "recommendation" => {
            let media = daily_recommendation().await?;
            let data = match media {
                Some(media) => {
                    let item = preview_from_media(&media);
                    let stats = format!(
                        "**Ocena AniList:** {}",
                        if media.average_score > 0 {
                            format!("{}/100", media.average_score)
                        } else {
                            "brak".to_string()
                        }
                    );
                    let next_item = (item.airing_at > now).then(|| item.clone());
                    PanelData {
                        title: "Rekomendacja dnia".to_string(),
                        subtitle: long_date_pl(today),
                        stats,
                        items: vec![item],
                        page: 1,
                        last_page: 1,
                        total: 1,
                        next: next_item,
                    }
                }
                None => PanelData {
                    title: "Rekomendacja dnia".to_string(),
                    subtitle: "Brak kandydatów".to_string(),
                    stats: "**Status:** brak rekomendacji".to_string(),
                    items: Vec::new(),
                    page: 1,
                    last_page: 1,
                    total: 0,
                    next: None,
                },
            };
            Ok((data, None))
        }
        "week" => {
            let selected = view.date.unwrap_or(today);
            let from = start_epoch(today, tz);
            let to = start_epoch(today + ChronoDuration::days(7), tz);
            let all = fetch_schedules(from, to, ttl_week())
                .await
                .ok_or_else(|| "AniList nie zwrocil harmonogramu.".to_string())?;
            let filtered = filter_airings(
                &all,
                view.format.as_deref(),
                view.filter.as_deref(),
                &settings.allowed_formats,
                now,
            );
            let mut days: Vec<(NaiveDate, Vec<Airing>)> = (0..7)
                .map(|offset| (today + ChronoDuration::days(offset), Vec::new()))
                .collect();
            for airing in &filtered {
                let local_date = chrono::DateTime::from_timestamp(airing.airing_at, 0)
                    .map(|dt| dt.with_timezone(&tz).date_naive())
                    .unwrap_or(today);
                if let Some((_, list)) = days.iter_mut().find(|(day, _)| *day == local_date) {
                    list.push(airing.clone());
                }
            }
            let selected_items = days
                .iter()
                .find(|(day, _)| *day == selected)
                .map(|(_, list)| list.clone())
                .unwrap_or_default();
            let aired = selected_items
                .iter()
                .filter(|a| a.airing_at <= now)
                .count();
            let next_airing = selected_items
                .iter()
                .filter(|a| a.airing_at > now)
                .min_by_key(|a| a.airing_at)
                .map(preview_from_airing);
            let per_page = requested_per_page;
            let total = selected_items.len();
            let last_page = if total == 0 {
                1
            } else {
                ((total as i64 + per_page - 1) / per_page).max(1)
            };
            let page = view.page.max(1).min(last_page);
            let from_idx = ((page - 1) * per_page) as usize;
            let to_idx = ((page * per_page) as usize).min(total);
            let items: Vec<PreviewItem> = selected_items[from_idx..to_idx]
                .iter()
                .map(preview_from_airing)
                .collect();
            let day_summary = days
                .iter()
                .map(|(day, list)| format!("{}: {}", day_short(*day), list.len()))
                .collect::<Vec<_>>()
                .join("  ·  ");
            let stats = format!(
                "**{}** premier  ·  **{}** wyemitowane  ·  **{}** nadchodzących\n-# {}",
                total,
                aired,
                total.saturating_sub(aired),
                day_summary
            );
            let subtitle = format!(
                "{}\n-# {} – {}",
                long_date_pl(selected),
                day_short(today),
                day_short(today + ChronoDuration::days(6))
            );
            let data = PanelData {
                title: "Harmonogram tygodniowy".to_string(),
                subtitle,
                stats,
                items,
                page,
                last_page,
                total,
                next: next_airing,
            };
            Ok((data, None))
        }
        _ => {
            // today / tomorrow / yesterday
            let date = match key {
                "tomorrow" => today + ChronoDuration::days(1),
                "yesterday" => today - ChronoDuration::days(1),
                _ => view.date.unwrap_or(today),
            };
            let from = start_epoch(date, tz);
            let to = start_epoch(date + ChronoDuration::days(1), tz);
            let all = fetch_schedules(from, to, ttl_schedule())
                .await
                .ok_or_else(|| "AniList nie zwrocil harmonogramu.".to_string())?;
            let total_all = all.len();
            let aired = all.iter().filter(|a| a.airing_at <= now).count();
            let upcoming = total_all.saturating_sub(aired);
            let filtered = filter_airings(
                &all,
                view.format.as_deref(),
                view.filter.as_deref(),
                &settings.allowed_formats,
                now,
            );
            let next_airing = filtered
                .iter()
                .filter(|a| a.airing_at > now)
                .min_by_key(|a| a.airing_at)
                .map(preview_from_airing);
            let per_page = requested_per_page;
            let total = filtered.len();
            let last_page = if total == 0 {
                1
            } else {
                ((total as i64 + per_page - 1) / per_page).max(1)
            };
            let page = view.page.max(1).min(last_page);
            let from_idx = ((page - 1) * per_page) as usize;
            let to_idx = ((page * per_page) as usize).min(total);
            let items: Vec<PreviewItem> = filtered[from_idx..to_idx]
                .iter()
                .map(preview_from_airing)
                .collect();
            let stats = format!(
                "**{}** premier  ·  **{}** wyemitowane  ·  **{}** nadchodzących",
                total_all, aired, upcoming
            );
            let data = PanelData {
                title: "Harmonogram premier".to_string(),
                subtitle: long_date_pl(date),
                stats,
                items,
                page,
                last_page,
                total,
                next: next_airing,
            };
            Ok((data, None))
        }
    }
}

fn time_of(epoch: i64, tz: Tz) -> String {
    chrono::DateTime::from_timestamp(epoch, 0)
        .map(|dt| dt.with_timezone(&tz).format("%H:%M").to_string())
        .unwrap_or_default()
}

fn view_button(key: &str, label: &str, active: &str) -> CreateButton<'static> {
    let style = if key == active {
        ButtonStyle::Primary
    } else {
        ButtonStyle::Secondary
    };
    CreateButton::new(format!("anime2:v:{key}:1"))
        .label(label.to_string())
        .style(style)
}

fn select_menu(
    id: impl Into<String>,
    placeholder: &str,
    min: u8,
    max: u8,
    options: Vec<CreateSelectMenuOption<'static>>,
) -> CreateSelectMenu<'static> {
    let id: String = id.into();
    CreateSelectMenu::new(
        id,
        CreateSelectMenuKind::String {
            options: options.into(),
        },
    )
    .placeholder(placeholder.to_string())
    .min_values(min)
    .max_values(max)
}

fn java_string_hash(value: &str) -> i32 {
    let mut hash: i32 = 0;
    for unit in value.encode_utf16() {
        hash = hash.wrapping_mul(31).wrapping_add(unit as i32);
    }
    hash
}

fn panel_hash(items: &[PreviewItem], suffix: &str, now: i64) -> String {
    let mut builder = String::from(suffix);
    for item in items {
        builder.push_str(&format!(
            "|{}:{}:{}:{}",
            item.id,
            item.airing_at,
            item.episode,
            item.airing_at > 0 && item.airing_at <= now
        ));
    }
    format!("{:x}", java_string_hash(&builder) as u32)
}

fn render_browse_panel(
    data: &PanelData,
    view: &AnimeView,
    settings: &AnimeSettings,
    icon: &str,
    chart: Option<Vec<u8>>,
    now: i64,
) -> Panel {
    let accent = ui::parse_color(&settings.accent_color, 0xEE266F);
    let tz = parse_tz(&settings.timezone);
    let icon = header_icon(settings, icon);
    let schedule_view = matches!(
        view.key.as_str(),
        "today" | "tomorrow" | "yesterday" | "week"
    );

    let mut panel = Panel::new("", accent).section(
        icon.clone(),
        format!(
            "## 📺 Daily Anime\n**{}**\n{}",
            data.title, data.subtitle
        ),
    );

    if settings.show_summary {
        panel = panel.text(&data.stats);
    }
    if let Some(png) = chart {
        panel = panel.gallery_bytes("season.png", png);
    }

    let next = data
        .next
        .clone()
        .or_else(|| data.items.iter().find(|item| item.airing_at > now).cloned());
    if settings.show_next_premiere && (schedule_view || view.key == "recommendation") {
        if let Some(next) = next {
            let cover = if next.cover.trim().is_empty() {
                icon.clone()
            } else {
                next.cover.clone()
            };
            let mut text = format!(
                "-# NAJBLIŻSZA PREMIERA\n**[{}]({})**\n",
                short_title(&next.title, 76),
                next.url
            );
            text.push_str("Odcinek ");
            if next.episode > 0 {
                text.push_str(&format!("**{}** · ", next.episode));
            }
            text.push_str(&format!("<t:{}:R>", next.airing_at));
            if settings.show_platforms && !next.platform.trim().is_empty() {
                text.push_str(&format!(" · {}", short_title(&next.platform, 24)));
            }
            panel = panel.section(cover, text);
        } else if schedule_view && !data.items.is_empty() {
            panel = panel.text(
                "-# Wszystkie zaplanowane odcinki na ten dzień zostały już wyemitowane.",
            );
        }
    }

    panel = panel.separator();

    if data.items.is_empty() {
        panel = panel.text(format!(
            "## {}\n-# {}",
            empty_title(&view.key),
            empty_note(&view.key)
        ));
    } else {
        for (index, item) in data.items.iter().enumerate() {
            let mut text = String::new();
            if schedule_view {
                text.push_str(&format!(
                    "**[{}]({})**",
                    short_title(&item.title, 84),
                    item.url
                ));
                if settings.show_genres && !item.genres.is_empty() {
                    text.push_str(&format!("\n-# {}", genres_line(&item.genres)));
                }
                text.push('\n');
                text.push_str(&schedule_status(item, now));
                if settings.show_platforms && !item.platform.trim().is_empty() {
                    text.push_str(&format!(" · {}", short_title(&item.platform, 24)));
                }
            } else {
                text.push_str(&format!(
                    "### [#{:02} {}]({})",
                    index + 1,
                    short_title(&item.title, 76),
                    item.url
                ));
                if settings.show_genres && !item.genres.is_empty() {
                    text.push_str(&format!("\n-# {}", genres_line(&item.genres)));
                }
                text.push('\n');
                let mut bits: Vec<String> = Vec::new();
                if settings.show_scores && item.score > 0 {
                    bits.push(format!("★ **{}/100**", item.score));
                }
                if !item.format.trim().is_empty() {
                    bits.push(format_label(&item.format));
                }
                if item.episodes > 0 {
                    bits.push(format!("{} odc.", item.episodes));
                }
                text.push_str(&bits.join(" · "));
            }
            let cover = if item.cover.trim().is_empty() {
                icon.clone()
            } else {
                item.cover.clone()
            };
            if settings.show_covers {
                panel = panel.section(cover, text);
            } else {
                panel = panel.text(text);
            }
        }
    }

    panel = panel.separator();

    let active = if view.key == "nextseason" {
        "season"
    } else {
        view.key.as_str()
    };
    let extra = !matches!(active, "today" | "tomorrow" | "week" | "season");
    let more = CreateButton::new("anime2:more")
        .label("Więcej")
        .style(if extra {
            ButtonStyle::Primary
        } else {
            ButtonStyle::Secondary
        });
    panel = panel.row(CreateActionRow::buttons(vec![
        view_button("today", "Dzisiaj", active),
        view_button("tomorrow", "Jutro", active),
        view_button("week", "Tydzień", active),
        view_button("season", "Sezon", active),
        more,
    ]));

    if !data.items.is_empty() {
        let options: Vec<CreateSelectMenuOption<'static>> = data
            .items
            .iter()
            .map(|item| {
                let label = short_title(&item.title, 94);
                let description = if item.airing_at > 0 {
                    format!(
                        "Odcinek {} · {}",
                        if item.episode > 0 {
                            item.episode.to_string()
                        } else {
                            "?".to_string()
                        },
                        time_of(item.airing_at, tz)
                    )
                } else {
                    format_label(&item.format)
                };
                CreateSelectMenuOption::new(label, item.id.to_string())
                    .description(short_title(&description, 98))
            })
            .collect();
        panel = panel.row(CreateActionRow::select_menu(select_menu(
            "anime2:pick",
            "Wybierz anime, aby zobaczyć szczegóły…",
            1,
            1,
            options,
        )));
    }

    if view.key == "week" {
        let base = view.date.unwrap_or_else(|| today_in(tz));
        let options: Vec<CreateSelectMenuOption<'static>> = (0..7)
            .map(|offset| {
                let day = base + ChronoDuration::days(offset);
                CreateSelectMenuOption::new(
                    format!("{} {}", weekday_pl(day), day_short(day)),
                    day.format("%Y-%m-%d").to_string(),
                )
            })
            .collect();
        panel = panel.row(CreateActionRow::select_menu(select_menu(
            "anime2:day",
            "Wybierz dzień tygodnia",
            1,
            1,
            options,
        )));
    } else if view.key == "season" || view.key == "nextseason" {
        let year = if view.year <= 0 {
            today_in(tz).year() as i64
        } else {
            view.year
        };
        let mut options: Vec<CreateSelectMenuOption<'static>> = Vec::new();
        for season in ["WINTER", "SPRING", "SUMMER", "FALL"] {
            for offset in [-1i64, 0, 1] {
                let option_year = year + offset;
                options.push(CreateSelectMenuOption::new(
                    format!("{} {}", season_label(season), option_year),
                    format!("{season}:{option_year}"),
                ));
            }
        }
        panel = panel.row(CreateActionRow::select_menu(select_menu(
            "anime2:season",
            "Sezon i rok",
            1,
            1,
            options,
        )));
    }

    if data.last_page > 1 {
        let key = view.key.as_str();
        let current = data.page.max(1);
        let last = data.last_page.max(1);
        let prev = CreateButton::new(format!(
            "anime2:p:{key}:{}:prev",
            (current - 1).max(1)
        ))
        .label("‹ Poprzednia")
        .style(ButtonStyle::Secondary)
        .disabled(current <= 1);
        let indicator = CreateButton::new("anime2:noop")
            .label(format!("{current} / {last}"))
            .style(ButtonStyle::Secondary)
            .disabled(true);
        let next = CreateButton::new(format!(
            "anime2:p:{key}:{}:next",
            current + 1
        ))
        .label("Następna ›")
        .style(ButtonStyle::Primary)
        .disabled(current >= last);
        panel = panel.row(CreateActionRow::buttons(vec![prev, indicator, next]));
    }

    if settings.show_footer {
        let last_update = anilist::status()
            .get("lastSuccess")
            .and_then(Value::as_i64)
            .filter(|value| *value > 0)
            .unwrap_or_else(|| Utc::now().timestamp());
        let mut footer = format!(
            "-# Dane: AniList · Pookie-chan\n-# Ostatnia aktualizacja: <t:{last_update}:t>"
        );
        if schedule_view {
            footer.push_str(
                "\n-# Godziny emisji mogą różnić się od dostępności odcinków na platformach streamingowych.",
            );
        }
        panel = panel.text(footer);
    }

    panel
}

async fn build_anime_panel(view: &AnimeView, icon: &str) -> Result<(Panel, usize, String), String> {
    let state = crate::state::state();
    let settings = state.anime.settings();
    let (data, chart) = anime_panel_data(view, &settings).await?;
    let now = Utc::now().timestamp();
    let count = data.items.len();
    let tz = parse_tz(&settings.timezone);
    let suffix = format!(
        "{}:{}:{}",
        view.key,
        data.page,
        view.date.unwrap_or_else(|| today_in(tz)).format("%Y-%m-%d")
    );
    let hash = panel_hash(&data.items, &suffix, now);
    let panel = render_browse_panel(&data, view, &settings, icon, chart, now);
    Ok((panel, count, hash))
}

fn build_more_panel(view: &AnimeView) -> Panel {
    let settings = crate::state::state().anime.settings();
    let accent = ui::parse_color(&settings.accent_color, 0xEE266F);
    let active = view.key.as_str();
    Panel::new("", accent)
        .text("## Więcej widoków")
        .text("-# Dodatkowe widoki i filtry harmonogramu")
        .row(CreateActionRow::buttons(vec![
            view_button("yesterday", "Wczoraj", active),
            view_button("trending", "Trending", active),
            view_button("popular", "Popularne", active),
            view_button("top", "Najwyżej oceniane", active),
            view_button("nextseason", "Nadchodzący sezon", active),
        ]))
        .row(CreateActionRow::buttons(vec![
            view_button("recommendation", "Rekomendacja dnia", active),
            CreateButton::new("anime2:filters")
                .label("Filtry")
                .style(ButtonStyle::Secondary),
        ]))
        .row(CreateActionRow::buttons(vec![
            CreateButton::new("anime2:back")
                .label("Wróć do panelu")
                .style(ButtonStyle::Secondary),
        ]))
}

fn view_label(key: &str) -> &'static str {
    match key {
        "today" => "Dzisiaj",
        "tomorrow" => "Jutro",
        "yesterday" => "Wczoraj",
        "week" => "Najbliższe 7 dni",
        "season" => "Aktualny sezon",
        "nextseason" => "Nadchodzący sezon",
        "trending" => "Trending",
        "popular" => "Najpopularniejsze",
        "top" => "Najwyżej oceniane",
        "recommendation" => "Rekomendacja dnia",
        "search" => "Wyszukiwanie",
        _ => "",
    }
}

fn view_labels_contains(key: &str) -> bool {
    !view_label(key).is_empty()
}

fn build_filters_panel(view: &AnimeView, settings: &AnimeSettings) -> Panel {
    let accent = ui::parse_color(&settings.accent_color, 0xEE266F);
    let current_filter = view
        .filter
        .clone()
        .or_else(|| view.format.as_ref().map(|format| format!("format:{format}")))
        .unwrap_or_else(|| "filter:all".to_string());
    let mut options: Vec<CreateSelectMenuOption<'static>> = Vec::new();
    for (label, value) in [
        ("Wszystkie", "filter:all"),
        ("Wyemitowane", "filter:aired"),
        ("Nadchodzace", "filter:upcoming"),
        ("TV", "format:TV"),
        ("ONA", "format:ONA"),
        ("OVA", "format:OVA"),
        ("Filmy", "format:MOVIE"),
        ("Specials", "format:SPECIAL"),
    ] {
        let mut option = CreateSelectMenuOption::new(label, value);
        if value == current_filter {
            option = option.default_selection(true);
        }
        options.push(option);
    }
    for genre in [
        "Action",
        "Adventure",
        "Comedy",
        "Drama",
        "Fantasy",
        "Horror",
        "Mecha",
        "Mystery",
        "Romance",
        "Sci-Fi",
        "Slice of Life",
        "Sports",
        "Supernatural",
        "Thriller",
    ] {
        let value = format!("genre:{genre}");
        let mut option = CreateSelectMenuOption::new(format!("Gatunek: {genre}"), value.clone());
        if value == current_filter {
            option = option.default_selection(true);
        }
        options.push(option);
    }
    let label = view_label(&view.key);
    let label = if label.is_empty() { "Widok" } else { label };
    let mut panel = Panel::new("", accent)
        .text("## Filtry")
        .text(format!(
            "-# {label}  ·  wybierz zakres, format lub gatunek"
        ))
        .row(CreateActionRow::select_menu(select_menu(
            "anime2:filter",
            "Zakres / format / gatunek",
            0,
            1,
            options,
        )));
    if view.key == "season" || view.key == "nextseason" {
        let sort = view.sort.as_str();
        let sort = if sort.trim().is_empty() {
            "POPULARITY_DESC"
        } else {
            sort
        };
        let mut sort_options: Vec<CreateSelectMenuOption<'static>> = Vec::new();
        for (label, value) in [
            ("Popularnosc", "POPULARITY_DESC"),
            ("Ocena", "SCORE_DESC"),
            ("Trending", "TRENDING_DESC"),
            ("Data premiery", "START_DATE_DESC"),
        ] {
            let mut option = CreateSelectMenuOption::new(label, value);
            if value == sort {
                option = option.default_selection(true);
            }
            sort_options.push(option);
        }
        panel = panel.row(CreateActionRow::select_menu(select_menu(
            "anime2:sort",
            "Sortowanie sezonu",
            1,
            1,
            sort_options,
        )));
    }
    panel.row(CreateActionRow::buttons(vec![
        CreateButton::new("anime2:back")
            .label("Wróć do panelu")
            .style(ButtonStyle::Secondary),
    ]))
}

fn build_error_panel(
    message: &str,
    view_key: &str,
    settings: &AnimeSettings,
    icon: Option<&str>,
) -> Panel {
    let accent = ui::parse_color(&settings.accent_color, 0xEE266F);
    let header = header_icon(settings, icon.unwrap_or(""));
    let mut panel = Panel::new("", accent)
        .section(
            header,
            "## 📺 Daily Anime\n**Nie udało się pobrać danych**",
        )
        .separator()
        .text(format!("-# {}", short_title(message, 280)))
        .text("-# AniList nie odpowiedział poprawnie. Spróbuj ponownie za chwilę.");
    let last_success = anilist::status()
        .get("lastSuccess")
        .and_then(Value::as_i64)
        .filter(|value| *value > 0);
    if let Some(last_success) = last_success {
        panel = panel.small(format!(
            "Ostatnia udana aktualizacja: <t:{last_success}:R>"
        ));
    }
    panel.row(CreateActionRow::buttons(vec![
        CreateButton::new("anime2:retry")
            .label("Spróbuj ponownie")
            .style(ButtonStyle::Primary),
        view_button("today", "Dzisiaj", view_key),
        view_button("tomorrow", "Jutro", view_key),
        view_button("week", "Tydzień", view_key),
        view_button("season", "Sezon", view_key),
    ]))
}

fn anime_error_panel(message: &str) -> Panel {
    ui::error("Daily Anime")
        .text(message)
        .text("-# Sprobuj ponownie za chwile.")
}

// ============================================================================
// Daily recommendation
// ============================================================================

fn store_recommendation(date: &str, media: &Media, manual: bool) {
    let state = crate::state::state();
    let now = epoch_seconds();
    let recommendation = Recommendation {
        date: date.to_string(),
        media_id: media.id,
        title: media.title.clone(),
        cover: media.cover.clone(),
        manual,
        created_at: now,
    };
    state.anime.write(|data| {
        if let Some(current) = &data.recommendation
            && current.date != date
        {
            data.recommendation_history.insert(0, current.clone());
            if data.recommendation_history.len() > 365 {
                data.recommendation_history.truncate(365);
            }
        }
        data.recommendation = Some(recommendation);
    });
    state.anime.save();
}

async fn daily_recommendation() -> Result<Option<Media>, String> {
    let state = crate::state::state();
    let tz = chrono_tz::Europe::Warsaw;
    let today = today_in(tz).format("%Y-%m-%d").to_string();
    let current = state.anime.read(|data| data.recommendation.clone());
    if let Some(current) = &current
        && current.date == today
            && let Some(media) = fetch_details(current.media_id).await {
                return Ok(Some(media));
            }
    let rec = state.anime.read(|data| data.recommendation_settings.clone());
    let now = Utc::now().timestamp();
    let cutoff = now - (rec.block_days.max(1) as i64) * 86400;
    let history = state.anime.read(|data| data.recommendation_history.clone());
    let mut blocked: HashSet<i64> = history
        .iter()
        .filter(|item| item.created_at >= cutoff)
        .map(|item| item.media_id)
        .collect();
    if let Some(current) = &current {
        blocked.insert(current.media_id);
    }
    loop {
        let next_id = state.anime.write(|data| {
            if data.recommendation_queue.is_empty() {
                None
            } else {
                Some(data.recommendation_queue.remove(0))
            }
        });
        let Some(media_id) = next_id else {
            break;
        };
        if media_id <= 0 || blocked.contains(&media_id) {
            continue;
        }
        if let Some(media) = fetch_details(media_id).await {
            store_recommendation(&today, &media, true);
            return Ok(Some(media));
        }
    }

    let settings = state.anime.settings();
    let preferred = rec.genres.clone();
    let queries: Vec<Option<String>> = if preferred.is_empty() {
        vec![None]
    } else {
        preferred.iter().take(3).cloned().map(Some).collect()
    };
    let format = Some(rec.format.as_str()).filter(|s| !s.trim().is_empty());
    let status = Some(rec.status.as_str()).filter(|s| !s.trim().is_empty());
    let year_from = (rec.year_from > 0).then_some(rec.year_from as i64);
    let year_to = (rec.year_to > 0).then_some(rec.year_to as i64);
    let mut seen = HashSet::new();
    let mut candidates: Vec<Media> = Vec::new();
    for genre in queries {
        let Some(page) = query_media(MediaParams {
            page: 1,
            per_page: 50,
            sort: "SCORE_DESC",
            season: None,
            year: None,
            format,
            status,
            search: None,
            genre: genre.as_deref(),
            year_from,
            year_to,
            ttl: ttl_media(),
        })
        .await
        else {
            continue;
        };
        for media in page.items {
            if !seen.insert(media.id) {
                continue;
            }
            if media.adult || blocked.contains(&media.id) {
                continue;
            }
            if !settings.allowed_formats.is_empty()
                && !settings.allowed_formats.contains(&media.format)
            {
                continue;
            }
            if media.average_score < rec.min_score as i64 {
                continue;
            }
            if media.popularity < rec.min_popularity as i64 {
                continue;
            }
            if rec.max_popularity > 0 && media.popularity > rec.max_popularity as i64 {
                continue;
            }
            if media
                .genres
                .iter()
                .any(|genre| rec.excluded_genres.contains(genre))
            {
                continue;
            }
            if !preferred.is_empty()
                && !media.genres.iter().any(|genre| preferred.contains(genre))
            {
                continue;
            }
            candidates.push(media);
        }
    }
    if candidates.is_empty() {
        return Ok(None);
    }
    let hash = today
        .bytes()
        .fold(0i64, |acc, byte| acc.wrapping_mul(31).wrapping_add(byte as i64));
    let index = (hash.unsigned_abs() as usize) % candidates.len();
    let chosen = candidates.swap_remove(index);
    store_recommendation(&today, &chosen, false);
    Ok(Some(chosen))
}

// ============================================================================
// Details / watchlist / subscriptions / status panels
// ============================================================================

fn alt_titles(media: &Media) -> String {
    let mut values = Vec::new();
    if !media.romaji.trim().is_empty() && media.romaji != media.title {
        values.push(media.romaji.clone());
    }
    if !media.native.trim().is_empty() {
        values.push(media.native.clone());
    }
    if values.is_empty() {
        "-# Brak alternatywnych tytulow".to_string()
    } else {
        format!("-# {}", values.join("  ·  "))
    }
}

fn build_details_panel(media: &Media, user_id: &str) -> Panel {
    let state = crate::state::state();
    let settings = state.anime.settings();
    let accent = ui::parse_color(&settings.accent_color, 0xEE266F);
    let mut panel = Panel::new("", accent);

    if settings.show_covers && !media.banner.is_empty() {
        panel = panel.image(media.banner.clone());
    }

    let header_text = format!("## {}\n{}", sanitize_title(&media.title), alt_titles(media));
    if settings.show_covers && !media.cover.is_empty() {
        panel = panel.section(media.cover.clone(), header_text);
    } else {
        panel = panel.text(header_text);
    }

    let ratings = state.anime.ratings(media.id);
    let votes = ratings.len();
    let average = if votes > 0 {
        let sum: i32 = ratings.values().map(|rating| rating.score).sum();
        ((sum as f64 / votes as f64) * 10.0).round() / 10.0
    } else {
        0.0
    };

    let mut info = String::new();
    if settings.show_scores && media.average_score > 0 {
        info.push_str(&format!("**Ocena:** {}/100", media.average_score));
        if votes > 0 {
            info.push_str(&format!(
                "  ·  **Społeczność:** {average:.1}/10 ({votes})"
            ));
        }
        info.push('\n');
    }
    if !media.format.is_empty() {
        info.push_str(&format!("**Format:** {}\n", format_label(&media.format)));
    }
    if !media.status.is_empty() {
        info.push_str(&format!("**Status:** {}\n", status_label(&media.status)));
    }
    if !media.studios.is_empty() {
        info.push_str(&format!("**Studio:** {}\n", media.studios.join(", ")));
    }
    if settings.show_genres && !media.genres.is_empty() {
        info.push_str(&format!("**Gatunki:** {}\n", media.genres.join(", ")));
    }
    if media.episodes > 0 {
        info.push_str(&format!("**Odcinki:** {}\n", media.episodes));
    }
    if media.duration > 0 {
        info.push_str(&format!("**Czas trwania:** {} min", media.duration));
    }
    if !info.trim().is_empty() {
        panel = panel.separator().text(info.trim());
    }

    if !media.description.is_empty() {
        panel = panel.text("### Opis").text(&media.description);
    }

    if let Some((airing_at, episode)) = media.next_airing {
        panel = panel
            .text("### Następny odcinek")
            .text(format!("Odcinek **{episode}** · <t:{airing_at}:F>"));
    }

    if settings.show_platforms {
        let links: Vec<&StreamLink> = media
            .links
            .iter()
            .filter(|link| link.kind.eq_ignore_ascii_case("STREAMING"))
            .take(5)
            .collect();
        panel = panel.text("### Gdzie oglądać?");
        if links.is_empty() {
            panel = panel.text("-# AniList nie podaje platform streamingowych dla tego anime.");
        } else {
            let text = links
                .iter()
                .map(|link| format!("- [{}]({})", sanitize_title(&link.site), link.url))
                .collect::<Vec<_>>()
                .join("\n");
            panel = panel.text(text);
        }
        panel = panel.small("Obecność na liście AniList nie potwierdza dostępności w Polsce.");
    }

    panel = panel.separator();

    let watch = state.anime.watch(user_id, media.id);
    let watch_status = watch
        .as_ref()
        .map(|entry| entry.status.clone())
        .unwrap_or_default();
    let my_rating = ratings.get(user_id).cloned();
    let subscription = state
        .anime
        .subscription(user_id, media.id);

    let mut watch_options: Vec<CreateSelectMenuOption<'static>> = Vec::new();
    for (value, label) in [
        ("PLANNING", "Planuję obejrzeć"),
        ("WATCHING", "Oglądam"),
        ("COMPLETED", "Ukończone"),
        ("PAUSED", "Wstrzymane"),
        ("DROPPED", "Porzucone"),
    ] {
        let mut option = CreateSelectMenuOption::new(label, value);
        if value == watch_status {
            option = option.default_selection(true);
        }
        watch_options.push(option);
    }
    panel = panel.row(CreateActionRow::select_menu(select_menu(
        format!("anime2:watch:{}", media.id),
        if watch.is_none() {
            "Dodaj do watchlisty"
        } else {
            "Watchlista"
        },
        1,
        1,
        watch_options,
    )));

    let mut rating_options: Vec<CreateSelectMenuOption<'static>> = Vec::new();
    for score in 1..=10 {
        let mut option = CreateSelectMenuOption::new(format!("{score}/10"), score.to_string());
        if my_rating.as_ref().is_some_and(|rating| rating.score == score) {
            option = option.default_selection(true);
        }
        rating_options.push(option);
    }
    let rating_placeholder = match &my_rating {
        Some(rating) => format!("Twoja ocena: {}/10", rating.score),
        None => "Oceń anime (1–10)".to_string(),
    };
    panel = panel.row(CreateActionRow::select_menu(select_menu(
        format!("anime2:rate:{}", media.id),
        &rating_placeholder,
        1,
        1,
        rating_options,
    )));

    let unrate = CreateButton::new(format!("anime2:unrate:{}", media.id))
        .label("Usuń ocenę")
        .style(ButtonStyle::Secondary)
        .disabled(my_rating.is_none());
    let watch_remove = CreateButton::new(format!("anime2:watchremove:{}", media.id))
        .label("Usuń z watchlisty")
        .style(ButtonStyle::Secondary)
        .disabled(watch.is_none());
    let mut action_buttons: Vec<CreateButton<'static>> = vec![
        CreateButton::new_link(media.site_url.clone()).label("AniList"),
    ];
    if let Some(trailer) = &media.trailer_url {
        action_buttons.push(CreateButton::new_link(trailer.clone()).label("Zwiastun"));
    }
    action_buttons.push(unrate);
    action_buttons.push(watch_remove);
    panel = panel.row(CreateActionRow::buttons(action_buttons));

    let before_label = if subscription.as_ref().is_none_or(|sub| sub.before) {
        "Przed: wł."
    } else {
        "Przed: wył."
    };
    let after_label = if subscription.as_ref().is_none_or(|sub| sub.after) {
        "Po: wł."
    } else {
        "Po: wył."
    };
    panel = panel.row(CreateActionRow::buttons(vec![
        CreateButton::new(format!("anime2:sub:{}", media.id))
            .label("Subskrybuj")
            .style(ButtonStyle::Secondary),
        CreateButton::new(format!("anime2:unsub:{}", media.id))
            .label("Anuluj subskrypcję")
            .style(ButtonStyle::Secondary),
        CreateButton::new(format!("anime2:notify:{}:before", media.id))
            .label(before_label)
            .style(ButtonStyle::Secondary),
        CreateButton::new(format!("anime2:notify:{}:after", media.id))
            .label(after_label)
            .style(ButtonStyle::Secondary),
    ]));
    panel.row(CreateActionRow::buttons(vec![
        CreateButton::new("anime2:detailsback")
            .label("Powrót")
            .style(ButtonStyle::Secondary),
    ]))
}

fn build_platforms_panel(media: &Media) -> Panel {
    let header_text = format!(
        "## {}\n-# Linki zewnetrzne z AniList",
        sanitize_title(&media.title)
    );
    let mut panel = ui::brand("");
    if !media.cover.trim().is_empty() {
        panel = panel.section(media.cover.clone(), header_text);
    } else {
        panel = panel.text(header_text);
    }
    panel = panel.separator();
    let links: Vec<&StreamLink> = media
        .links
        .iter()
        .filter(|link| link.kind.eq_ignore_ascii_case("STREAMING"))
        .collect();
    if links.is_empty() {
        panel = panel
            .text("AniList nie podaje zadnej platformy streamingowej dla tego anime.");
    } else {
        let text = links
            .iter()
            .map(|link| format!("- [{}]({})", sanitize_title(&link.site), link.url))
            .collect::<Vec<_>>()
            .join("\n");
        panel = panel.text(text);
    }
    panel
        .small(
            "Obecnosc na liscie AniList nie potwierdza dostepnosci w Polsce. Sprawdz regionalna oferte platformy przed zakupem subskrypcji.",
        )
        .row(CreateActionRow::buttons(vec![
            CreateButton::new_link(media.site_url.clone()).label("AniList"),
        ]))
}

async fn resolve_media(value: &str) -> Option<Media> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(id) = value.parse::<i64>() {
        return fetch_details(id).await;
    }
    let page = query_media(MediaParams {
        page: 1,
        per_page: 5,
        sort: "SEARCH_MATCH",
        season: None,
        year: None,
        format: None,
        status: None,
        search: Some(value),
        genre: None,
        year_from: None,
        year_to: None,
        ttl: ttl_list(),
    })
    .await?;
    if let Some(exact) = page
        .items
        .iter()
        .find(|media| media.title.eq_ignore_ascii_case(value))
    {
        return Some(exact.clone());
    }
    page.items.into_iter().next()
}

fn build_watchlist_panel(user_id: &str) -> Panel {
    let state = crate::state::state();
    let settings = state.anime.settings();
    let accent = ui::parse_color(&settings.accent_color, 0xEE266F);
    let entries = state.anime.watchlist(user_id);
    let mut panel = Panel::new("", accent)
        .text("## Twoja watchlista\n-# Prywatna lista widoczna tylko dla Ciebie.");
    if entries.is_empty() {
        panel = panel.separator().text(
            "Watchlista jest pusta. Dodaj anime z panelu szczegółów albo komendą `/anime obserwowane`.",
        );
    } else {
        let mut text = String::new();
        for entry in &entries {
            text.push_str(&format!(
                "- **{}** - {}",
                short_title(&entry.title, 64),
                watch_status_label(&entry.status)
            ));
            if entry.progress > 0 {
                text.push_str(&format!(" - odc. {}", entry.progress));
            }
            if !entry.url.trim().is_empty() {
                text.push_str(&format!(" - [AniList]({})", entry.url));
            }
            text.push('\n');
        }
        panel = panel.separator().text(text.trim_end());
    }
    panel.small("Statusy: Planuje / Ogladam / Ukonczone / Wstrzymane / Porzucone.")
}

fn build_subscriptions_panel(user_id: &str) -> Panel {
    let state = crate::state::state();
    let settings = state.anime.settings();
    let accent = ui::parse_color(&settings.accent_color, 0xEE266F);
    let subscriptions = state.anime.subscriptions(user_id);
    let mut panel = Panel::new("", accent)
        .text("## Subskrypcje anime\n-# Powiadomienia DM sa dobrowolne.");
    if subscriptions.is_empty() {
        panel = panel.separator().text(
            "Brak subskrypcji. W panelu szczegolow wybierz `Subskrybuj odcinki`.",
        );
    } else {
        let mut text = String::new();
        for subscription in &subscriptions {
            text.push_str(&format!("- **{}**", short_title(&subscription.title, 64)));
            if subscription.last_episode > 0 {
                text.push_str(&format!(" - ostatnio odc. {}", subscription.last_episode));
            }
            text.push('\n');
        }
        panel = panel.separator().text(text.trim_end());
    }
    panel.small("Mozesz zrezygnowac z subskrypcji w panelu szczegolow anime.")
}

pub(crate) fn latest_publication() -> Option<Publication> {
    crate::state::state()
        .anime
        .read(|data| data.publications.iter().max_by_key(|item| item.published_at).cloned())
}

pub(crate) fn publication_for_date(date: &str) -> Option<Publication> {
    crate::state::state().anime.read(|data| {
        data.publications
            .iter()
            .find(|item| {
                item.schedule_date == date
                    && item.status != "failed"
                    && item.status != "pending"
            })
            .cloned()
    })
}

fn upsert_publication(publication: &Publication) {
    let state = crate::state::state();
    state.anime.write(|data| {
        if let Some(existing) = data
            .publications
            .iter_mut()
            .find(|item| item.id == publication.id)
        {
            *existing = publication.clone();
        } else {
            data.publications.insert(0, publication.clone());
            if data.publications.len() > 200 {
                data.publications.truncate(200);
            }
        }
    });
    state.anime.save();
}

fn build_status_panel() -> Panel {
    let state = crate::state::state();
    let settings = state.anime.settings();
    let accent = ui::parse_color(&settings.accent_color, 0xEE266F);
    let tz = parse_tz(&settings.timezone);
    let now = Utc::now().with_timezone(&tz);
    let today = now.date_naive();
    let hour = settings.hour.clamp(0, 23) as u32;
    let minute = settings.minute.clamp(0, 59) as u32;
    let next = match local_dt(tz, today, hour, minute) {
        Some(dt) if dt > now => dt,
        _ => local_dt(tz, today + ChronoDuration::days(1), hour, minute).unwrap_or(now),
    };
    let latest = latest_publication();
    let status = anilist::status();
    let channel_text = if settings.channel_id.trim().is_empty() {
        crate::config_snapshot().anime_channel
    } else {
        settings.channel_id.clone()
    };
    let channel = if channel_text.trim().is_empty() {
        "brak".to_string()
    } else {
        format!("<#{}>", channel_text.trim())
    };
    let latest_text = match latest {
        Some(publication) => format!(
            "{} ({})",
            publication.schedule_date, publication.status
        ),
        None => "brak".to_string(),
    };
    let (subscriptions, watchlist_users) = state.anime.read(|data| {
        let subscriptions: usize = data.subscriptions.values().map(|map| map.len()).sum();
        let watchlist_users = data.watchlists.len();
        (subscriptions, watchlist_users)
    });
    let text = format!(
        "**Modul:** aktywny\n\
         **Kanal:** {channel}\n\
         **Publikacja:** {hour:02}:{minute:02} ({})\n\
         **Nastepna publikacja:** <t:{}:f> (<t:{}:R>)\n\
         **Ostatnia publikacja:** {latest_text}\n\
         **Cache:** {} wpisow, {} trafien\n\
         **AniList:** HTTP {}, ostatni sukces {}\n\
         **Subskrypcje:** {subscriptions}\n\
         **Uzytkownicy watchlisty:** {watchlist_users}",
        settings.timezone,
        next.timestamp(),
        next.timestamp(),
        status.get("cacheSize").and_then(Value::as_i64).unwrap_or(0),
        status.get("hits").and_then(Value::as_i64).unwrap_or(0),
        status.get("lastStatus").and_then(Value::as_i64).unwrap_or(0),
        status.get("lastSuccess").and_then(Value::as_i64).unwrap_or(0),
    );
    Panel::new("", accent)
        .text("## Status Daily Anime")
        .text(text)
        .small("Statystyki pochodza z rzeczywistego klienta AniList.")
}

async fn edit_panel_message(
    ctx: &serenity::all::Context,
    command: &CommandInteraction,
    panel: Panel,
) -> Option<Message> {
    let mut panel = panel;
    let files = panel.take_files();
    let container = panel.into_container();
    let mut edit = EditInteractionResponse::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(container)]);
    if !files.is_empty() {
        let mut attachments = EditAttachments::new();
        for file in files {
            attachments = attachments.add(file);
        }
        edit = edit.attachments(attachments);
    }
    command.edit_response(&ctx.http, edit).await.ok()
}

// ============================================================================
// /anime & /watchlist handlers
// ============================================================================

async fn send_browse(
    ctx: &serenity::all::Context,
    command: &CommandInteraction,
    view: AnimeView,
    ephemeral: bool,
) {
    defer(ctx, command, ephemeral).await;
    let icon = panel_icon(ctx);
    match build_anime_panel(&view, &icon).await {
        Ok((panel, _, _)) => {
            let key = format!(
                "{}:{}",
                command
                    .guild_id
                    .map(|id| id.get().to_string())
                    .unwrap_or_else(|| "dm".to_string()),
                actor_id(command).get()
            );
            store_panel_session(
                &key,
                PanelSession {
                    view: view.clone(),
                    media_id: 0,
                    ephemeral,
                    updated_at: epoch_seconds(),
                },
            );
            edit_panel(ctx, command, panel).await;
        }
        Err(err) => {
            tracing::error!("[Anime] Widok {}: {err}", view.key);
            let panel = ui::error("Nie udalo sie pobrac danych")
                .text("AniList nie odpowiedzial poprawnie. Sprobuj ponownie za chwile.")
                .footer();
            edit_panel(ctx, command, panel).await;
        }
    }
}

async fn handle_anime(ctx: &serenity::all::Context, command: &CommandInteraction) {
    let settings = crate::state::state().anime.settings();
    let tz = parse_tz(&settings.timezone);
    let today = today_in(tz);
    let per_page = settings.per_page as i64;
    let (sub, _options) = subcommand(command).unwrap_or(("", &[]));
    if matches!(sub, "panel" | "" | "premiery")
        && let Some(guild_id) = command.guild_id
    {
        let guild = guild_id.get().to_string();
        let user = crate::utils::interaction::actor_id(command).get().to_string();
        let now = crate::storage::economy::now_epoch();
        let day = chrono::Utc::now().format("%Y-%m-%d").to_string();
        crate::storage::progression::record_event(
            &guild,
            &user,
            "ANIME_SCHEDULE_VIEWED",
            1.0,
            &format!("schedule:{guild}:{user}:{day}"),
            now,
        );
    }

    match sub {
        "panel" | "" => {
            send_browse(
                ctx,
                command,
                AnimeView::schedule("today", Some(today), per_page),
                true,
            )
            .await;
        }
        "premiery" => {
            let view = match string_option(command, "dzien").as_deref() {
                Some("jutro") => {
                    AnimeView::schedule("tomorrow", Some(today + ChronoDuration::days(1)), per_page)
                }
                Some("wczoraj") => {
                    AnimeView::schedule("yesterday", Some(today - ChronoDuration::days(1)), per_page)
                }
                Some("tydzien") => AnimeView::schedule("week", Some(today), per_page),
                _ => AnimeView::schedule("today", Some(today), per_page),
            };
            send_browse(ctx, command, view, true).await;
        }
        "popularne" => {
            let key = match string_option(command, "sortowanie").as_deref() {
                Some("trending") => "trending",
                Some("oceny") => "top",
                _ => "popular",
            };
            send_browse(
                ctx,
                command,
                AnimeView::schedule(key, Some(today), per_page),
                true,
            )
            .await;
        }
        "sezon" => {
            handle_sezon(ctx, command).await;
        }
        "obserwowane" => {
            handle_watchlist(ctx, command).await;
        }
        "polec" => {
            handle_polec(ctx, command).await;
        }
        "quiz" => {
            let mode = if string_option(command, "tryb").as_deref() == Some("opening") {
                "opening"
            } else {
                "emoji"
            };
            start_quiz_round(ctx, command, mode).await;
        }
        "quiztop" => {
            handle_quiztop(ctx, command).await;
        }
        "szukaj" => {
            let term = string_option(command, "fraza").unwrap_or_default();
            if term.trim().is_empty() {
                let panel = ui::warn("Wyszukiwanie")
                    .text("Podaj frazę do wyszukania.")
                    .footer();
                reply_panel(ctx, command, panel, true).await;
                return;
            }
            send_browse(ctx, command, AnimeView::search(&term, per_page), true).await;
        }
        "subskrypcje" => {
            defer(ctx, command, true).await;
            let user_id = actor_id(command).get().to_string();
            let panel = build_subscriptions_panel(&user_id);
            edit_panel(ctx, command, panel).await;
        }
        _ => {
            send_browse(
                ctx,
                command,
                AnimeView::schedule("today", Some(today), per_page),
                true,
            )
            .await;
        }
    }
}

#[allow(dead_code)]
async fn handle_legacy_slash(ctx: &serenity::all::Context, command: &CommandInteraction) {
    if !is_admin(command) {
        let panel = ui::error("Brak uprawnień.")
            .text("Publikacja harmonogramu wymaga uprawnień administratora.");
        reply_panel(ctx, command, panel, true).await;
        return;
    }
    defer(ctx, command, true).await;
    let result = scheduler_publish(ctx, command.guild_id, true).await;
    let panel = if result.status == "success" {
        ui::success("Harmonogram opublikowany").text(format!(
            "Wysłano **{}** premier na kanał <#{}>.\n-# Wybrano panel z {}.",
            result.count, result.channel_id, result.schedule_date
        ))
    } else {
        ui::error("Publikacja nie powiodła się").text(if result.error.trim().is_empty() {
            "Nieznany błąd."
        } else {
            result.error.as_str()
        })
    };
    edit_panel(ctx, command, panel).await;
}

const ANIME_ADMIN_PREFIX: &str = "animeadmin:";

fn anime_admin_panel() -> Panel {
    let state = crate::state::state();
    let settings = state.anime.settings();
    let channel = if settings.channel_id.trim().is_empty() {
        crate::config_snapshot().anime_channel
    } else {
        settings.channel_id.clone()
    };
    let channel_text = if channel.trim().is_empty() {
        "`nie ustawiono`".to_string()
    } else {
        format!("<#{}>", channel.trim())
    };
    ui::brand("Administracja anime")
        .text(
            "## `📺`〡Zarządzanie modułem anime\nWybierz operację z przycisków poniżej. Panel jest prywatny.",
        )
        .separator()
        .field("`📡`〡Kanał publikacji", channel_text)
        .field(
            "`⏰`〡Harmonogram",
            format!(
                "codziennie o **{:02}:{:02}** ({})",
                settings.hour.clamp(0, 23),
                settings.minute.clamp(0, 59),
                settings.timezone
            ),
        )
        .field(
            "`🔄`〡Automatyczna aktualizacja",
            if settings.auto_update {
                format!("włączona (co {} min)", settings.update_minutes)
            } else {
                "wyłączona".to_string()
            },
        )
        .small("Wszystkie akcje zapisują realny stan modułu i korzystają z klienta AniList.")
        .buttons(vec![
            ui::button(
                format!("{ANIME_ADMIN_PREFIX}publish"),
                "📤〡Publikuj harmonogram",
                ButtonStyle::Primary,
            ),
            ui::button(
                format!("{ANIME_ADMIN_PREFIX}refresh"),
                "🔄〡Odśwież panel",
                ButtonStyle::Primary,
            ),
            ui::button(
                format!("{ANIME_ADMIN_PREFIX}preview"),
                "👁️〡Podgląd",
                ButtonStyle::Secondary,
            ),
            ui::button(
                format!("{ANIME_ADMIN_PREFIX}status"),
                "📊〡Status modułu",
                ButtonStyle::Secondary,
            ),
            ui::button(
                format!("{ANIME_ADMIN_PREFIX}cache"),
                "🗄️〡Status cache",
                ButtonStyle::Secondary,
            ),
            ui::button(
                format!("{ANIME_ADMIN_PREFIX}test"),
                "📨〡Test powiadomienia DM",
                ButtonStyle::Secondary,
            ),
            ui::button(
                format!("{ANIME_ADMIN_PREFIX}settings"),
                "⚙️〡Ustawienia modułu",
                ButtonStyle::Secondary,
            ),
        ])
        .footer()
}

fn anime_admin_back_button() -> CreateActionRow<'static> {
    CreateActionRow::buttons(vec![ui::button(
        format!("{ANIME_ADMIN_PREFIX}panel"),
        "◀ Wróć do panelu",
        ButtonStyle::Secondary,
    )])
}

struct AnimeAdminCommand;

impl SlashCommand for AnimeAdminCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("anime-admin")
            .description("Prywatny panel zarządzania modułem anime")
    }

    fn run<'a>(
        &'a self,
        ctx: &'a serenity::all::Context,
        command: &'a CommandInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if !is_admin(command) {
                reply_panel(
                    ctx,
                    command,
                    ui::error("Brak uprawnień")
                        .text("Panel administracyjny anime wymaga uprawnień administratora.")
                        .footer(),
                    true,
                )
                .await;
                return;
            }
            reply_panel(ctx, command, anime_admin_panel(), true).await;
        })
    }
}

struct AnimeAdminButton;

fn component_admin(interaction: &ComponentInteraction) -> bool {
    interaction
        .member
        .as_ref()
        .and_then(|member| member.permissions)
        .is_some_and(|permissions| {
            permissions.contains(serenity::all::Permissions::ADMINISTRATOR)
        })
}

impl ButtonHandler for AnimeAdminButton {
    fn handle<'a>(
        &'a self,
        ctx: &'a serenity::all::Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(action) = id.strip_prefix(ANIME_ADMIN_PREFIX) else {
                return;
            };
            if !component_admin(interaction) {
                let panel = ui::error("Brak uprawnień")
                    .text("Ta operacja wymaga uprawnień administratora.")
                    .footer();
                component_reply_panel(ctx, interaction, panel, true).await;
                return;
            }
            if action == "panel" {
                component_defer(ctx, interaction).await;
                component_update_panel(ctx, interaction, anime_admin_panel()).await;
                return;
            }
            component_defer(ctx, interaction).await;
            match action {
                "publish" => {
                    let result = scheduler_publish(ctx, interaction.guild_id, true).await;
                    let panel = if result.status == "success" {
                        ui::success("Harmonogram opublikowany")
                            .text(format!(
                                "Wysłano **{}** premier. Identyfikator wiadomości: `{}`.",
                                result.count, result.message_id
                            ))
                            .row(anime_admin_back_button())
                            .footer()
                    } else {
                        ui::error("Publikacja nie powiodła się")
                            .text(if result.error.trim().is_empty() {
                                "Nieznany błąd."
                            } else {
                                result.error.as_str()
                            })
                            .row(anime_admin_back_button())
                            .footer()
                    };
                    component_update_panel(ctx, interaction, panel).await;
                }
                "refresh" => {
                    let result = scheduler_refresh(ctx).await;
                    let panel = if result.status == "success" {
                        ui::success("Panel odświeżony")
                            .text("Zaktualizowano istniejącą wiadomość bez wysyłania nowej.")
                            .row(anime_admin_back_button())
                            .footer()
                    } else {
                        ui::error("Nie udało się odświeżyć panelu")
                            .text(if result.error.trim().is_empty() {
                                "Nieznany błąd."
                            } else {
                                result.error.as_str()
                            })
                            .row(anime_admin_back_button())
                            .footer()
                    };
                    component_update_panel(ctx, interaction, panel).await;
                }
                "preview" => {
                    let settings = crate::state::state().anime.settings();
                    let tz = parse_tz(&settings.timezone);
                    let view = AnimeView::schedule(
                        "today",
                        Some(today_in(tz)),
                        settings.per_page as i64,
                    );
                    let icon = panel_icon(ctx);
                    match build_anime_panel(&view, &icon).await {
                        Ok((panel, _, _)) => {
                            component_update_panel(
                                ctx,
                                interaction,
                                panel.row(anime_admin_back_button()),
                            )
                            .await;
                        }
                        Err(err) => {
                            let panel = ui::error("Podgląd nieudany")
                                .text(if err.trim().is_empty() {
                                    "Nieznany błąd."
                                } else {
                                    err.as_str()
                                })
                                .row(anime_admin_back_button())
                                .footer();
                            component_update_panel(ctx, interaction, panel).await;
                        }
                    }
                }
                "status" => {
                    let panel = build_status_panel()
                        .row(anime_admin_back_button())
                        .footer();
                    component_update_panel(ctx, interaction, panel).await;
                }
                "cache" => {
                    let status = anilist::status();
                    let panel = ui::brand("Anime · status cache")
                        .field(
                            "`🗄️`〡Wpisy w cache",
                            format!(
                                "**{}** / {}",
                                status.get("cacheSize").and_then(Value::as_i64).unwrap_or(0),
                                status.get("maxCache").and_then(Value::as_i64).unwrap_or(0)
                            ),
                        )
                        .field(
                            "`🎯`〡Trafienia",
                            format!(
                                "**{}** ({}%)",
                                status.get("hits").and_then(Value::as_i64).unwrap_or(0),
                                status.get("hitRate").and_then(Value::as_f64).unwrap_or(0.0)
                            ),
                        )
                        .field(
                            "`❌`〡Pudła",
                            format!(
                                "**{}**",
                                status.get("misses").and_then(Value::as_i64).unwrap_or(0)
                            ),
                        )
                        .field(
                            "`🌐`〡Zapytania AniList",
                            format!(
                                "**{}** (HTTP {})",
                                status.get("requests").and_then(Value::as_i64).unwrap_or(0),
                                status.get("lastStatus").and_then(Value::as_i64).unwrap_or(0)
                            ),
                        )
                        .field(
                            "`⚡`〡Ostatnie opóźnienie",
                            format!(
                                "`{} ms`",
                                status
                                    .get("lastLatencyMs")
                                    .and_then(Value::as_i64)
                                    .unwrap_or(0)
                            ),
                        )
                        .small(if status
                            .get("lastError")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .is_empty()
                        {
                            "Brak błędów AniList.".to_string()
                        } else {
                            "Ostatni błąd AniList jest zapisany w logach.".to_string()
                        })
                        .row(anime_admin_back_button())
                        .footer();
                    component_update_panel(ctx, interaction, panel).await;
                }
                "test" => {
                    let sent = send_test_notification(ctx, interaction.user.id.get()).await;
                    let panel = if sent {
                        ui::success("Wysłano test powiadomień")
                            .text("Sprawdź wiadomości prywatne.")
                            .row(anime_admin_back_button())
                            .footer()
                    } else {
                        ui::error("Nie udało się wysłać testu")
                            .text("Sprawdź, czy masz włączone wiadomości prywatne od serwera.")
                            .row(anime_admin_back_button())
                            .footer()
                    };
                    component_update_panel(ctx, interaction, panel).await;
                }
                "settings" => {
                    let settings = crate::state::state().anime.settings();
                    let panel = ui::brand("Anime · ustawienia modułu")
                        .field(
                            "`📡`〡Kanał publikacji",
                            if settings.channel_id.trim().is_empty() {
                                "`nie ustawiono`".to_string()
                            } else {
                                format!("<#{}>", settings.channel_id.trim())
                            },
                        )
                        .field(
                            "`🕘`〡Godzina publikacji",
                            format!(
                                "{:02}:{:02} • {}",
                                settings.hour.clamp(0, 23),
                                settings.minute.clamp(0, 59),
                                settings.timezone
                            ),
                        )
                        .field(
                            "`🔄`〡Automatyczna aktualizacja",
                            format!(
                                "{} • co {} min",
                                if settings.auto_update { "włączona" } else { "wyłączona" },
                                settings.update_minutes
                            ),
                        )
                        .field(
                            "`🎨`〡Wygląd",
                            format!(
                                "akcent `{}` • okładki {} • gatunki {} • oceny {}",
                                settings.accent_color,
                                if settings.show_covers { "tak" } else { "nie" },
                                if settings.show_genres { "tak" } else { "nie" },
                                if settings.show_scores { "tak" } else { "nie" }
                            ),
                        )
                        .field(
                            "`🗂️`〡Formaty",
                            settings.allowed_formats.join(", "),
                        )
                        .field(
                            "`🔔`〡Powiadomienia",
                            format!(
                                "{} • przed premierą {} min • po premierze {} min",
                                if settings.notifications_enabled { "włączone" } else { "wyłączone" },
                                settings.notify_before_minutes,
                                settings.notify_after_minutes
                            ),
                        )
                        .small(
                            "Pełna edycja ustawień jest dostępna w panelu WWW oraz komendą `/ustaw`.",
                        )
                        .row(anime_admin_back_button())
                        .footer();
                    component_update_panel(ctx, interaction, panel).await;
                }
                _ => {
                    component_update_panel(ctx, interaction, anime_admin_panel()).await;
                }
            }
        })
    }
}

fn failed_publication(message: &str) -> Publication {
    let now = epoch_seconds();
    Publication {
        id: uuid::Uuid::new_v4().to_string(),
        guild_id: String::new(),
        channel_id: String::new(),
        message_id: String::new(),
        schedule_date: String::new(),
        published_at: now,
        updated_at: now,
        status: "failed".to_string(),
        count: 0,
        error: if message.trim().is_empty() {
            "Nieznany blad.".to_string()
        } else {
            message.to_string()
        },
        content_hash: String::new(),
        updated: false,
    }
}

fn skipped_publication(message: &str) -> Publication {
    let mut publication = failed_publication(message);
    publication.status = "skipped".to_string();
    publication
}

pub(crate) async fn scheduler_publish(
    ctx: &serenity::all::Context,
    guild_id: Option<GuildId>,
    force: bool,
) -> Publication {
    if ANIME_PUBLISHING.swap(true, Ordering::SeqCst) {
        return failed_publication("Publikacja juz trwa. Poczekaj na wynik.");
    }
    let result = publish_internal(ctx, guild_id, force).await;
    ANIME_PUBLISHING.store(false, Ordering::SeqCst);
    result
}

async fn publish_internal(
    ctx: &serenity::all::Context,
    guild_id: Option<GuildId>,
    force: bool,
) -> Publication {
    let state = crate::state::state();
    let settings = state.anime.settings();
    let tz = parse_tz(&settings.timezone);
    let today = today_in(tz);
    let today_text = today.format("%Y-%m-%d").to_string();
    if !force && publication_for_date(&today_text).is_some() {
        return skipped_publication("Dzisiejszy harmonogram zostal juz opublikowany.");
    }
    let channel_text = if settings.channel_id.trim().is_empty() {
        crate::config_snapshot().anime_channel
    } else {
        settings.channel_id.clone()
    };
    let channel_text = channel_text.trim().to_string();
    let channel_u64 = match channel_text.parse::<u64>() {
        Ok(value) => value,
        Err(_) => {
            return failed_publication(&format!(
                "Nie znaleziono kanalu anime: {channel_text}"
            ));
        }
    };
    let channel_id = GenericChannelId::new(channel_u64);
    let channel = match ctx.http.get_channel(channel_id).await {
        Ok(channel) => channel,
        Err(_) => {
            return failed_publication(&format!(
                "Nie znaleziono kanalu anime: {channel_text}"
            ));
        }
    };
    let guild_from_channel = match &channel {
        Channel::GuildViewable(guild_channel) => {
            Some(guild_channel.base.guild_id.get().to_string())
        }
        _ => None,
    };
    let guild_text = guild_id
        .map(|id| id.get().to_string())
        .or(guild_from_channel)
        .unwrap_or_default();
    let now = epoch_seconds();
    let mut publication = Publication {
        id: uuid::Uuid::new_v4().to_string(),
        guild_id: guild_text,
        channel_id: channel_u64.to_string(),
        message_id: String::new(),
        schedule_date: today_text,
        published_at: now,
        updated_at: now,
        status: "pending".to_string(),
        count: 0,
        error: String::new(),
        content_hash: String::new(),
        updated: false,
    };
    upsert_publication(&publication);
    let icon = panel_icon(ctx);
    let view = AnimeView::schedule("today", Some(today), settings.per_page as i64);
    match build_anime_panel(&view, &icon).await {
        Ok((panel, count, hash)) => {
            publication.count = count as i32;
            publication.content_hash = hash;
            match send_panel_to_channel(ctx, channel_id, panel).await {
                Ok(message) => {
                    publication.message_id = message.id.get().to_string();
                    publication.status = "success".to_string();
                    publication.updated_at = epoch_seconds();
                    upsert_publication(&publication);
                    publication
                }
                Err(error) => {
                    publication.status = "failed".to_string();
                    publication.error = error.to_string();
                    publication.updated_at = epoch_seconds();
                    upsert_publication(&publication);
                    tracing::error!(
                        "[Anime] Publikacja nie powiodla sie: {}",
                        publication.error
                    );
                    publication
                }
            }
        }
        Err(error) => {
            publication.status = "failed".to_string();
            publication.error = error;
            publication.updated_at = epoch_seconds();
            upsert_publication(&publication);
            publication
        }
    }
}

pub(crate) async fn scheduler_refresh(ctx: &serenity::all::Context) -> Publication {
    if ANIME_REFRESHING.swap(true, Ordering::SeqCst) {
        return failed_publication("Odswiezanie juz trwa.");
    }
    let latest = latest_publication();
    let Some(publication) = latest.filter(|item| {
        item.status == "success" && !item.message_id.trim().is_empty()
    }) else {
        ANIME_REFRESHING.store(false, Ordering::SeqCst);
        return failed_publication("Brak opublikowanego panelu do odswiezenia.");
    };
    let result = update_publication_message(ctx, publication, true).await;
    ANIME_REFRESHING.store(false, Ordering::SeqCst);
    result
}

pub(crate) async fn scheduler_auto_update(ctx: &serenity::all::Context) {
    let state = crate::state::state();
    let settings = state.anime.settings();
    if !settings.auto_update {
        return;
    }
    let Some(latest) = latest_publication() else {
        return;
    };
    if latest.status != "success" {
        return;
    }
    let tz = parse_tz(&settings.timezone);
    if today_in(tz).format("%Y-%m-%d").to_string() != latest.schedule_date {
        return;
    }
    if ANIME_REFRESHING.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = update_publication_message(ctx, latest, false).await;
    ANIME_REFRESHING.store(false, Ordering::SeqCst);
}

async fn update_publication_message(
    ctx: &serenity::all::Context,
    publication: Publication,
    force: bool,
) -> Publication {
    let state = crate::state::state();
    let settings = state.anime.settings();
    let Ok(channel_u64) = publication.channel_id.trim().parse::<u64>() else {
        return failed_publication("Nie znaleziono kanalu publikacji.");
    };
    let channel_id = GenericChannelId::new(channel_u64);
    if ctx.http.get_channel(channel_id).await.is_err() {
        return failed_publication("Nie znaleziono kanalu publikacji.");
    }
    let Ok(message_u64) = publication.message_id.trim().parse::<u64>() else {
        return failed_publication("Nie znaleziono kanalu publikacji.");
    };
    let tz = parse_tz(&settings.timezone);
    let date = NaiveDate::parse_from_str(&publication.schedule_date, "%Y-%m-%d")
        .unwrap_or_else(|_| today_in(tz));
    let icon = panel_icon(ctx);
    let view = AnimeView::schedule("today", Some(date), settings.per_page as i64);
    let (panel, count, hash) = match build_anime_panel(&view, &icon).await {
        Ok(value) => value,
        Err(error) => return failed_publication(&error),
    };
    if !force && hash == publication.content_hash {
        return publication;
    }
    let mut panel = panel;
    let files = panel.take_files();
    let container = panel.into_container();
    let mut edit = EditMessage::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(container)]);
    if !files.is_empty() {
        let mut attachments = EditAttachments::new();
        for file in files {
            attachments = attachments.add(file);
        }
        edit = edit.attachments(attachments);
    }
    match channel_id
        .edit_message(&ctx.http, MessageId::new(message_u64), edit)
        .await
    {
        Ok(_) => {
            let mut updated = publication;
            updated.content_hash = hash;
            updated.count = count as i32;
            updated.updated_at = epoch_seconds();
            updated.updated = true;
            updated.error = String::new();
            upsert_publication(&updated);
            updated
        }
        Err(error) => {
            let message = error.to_string();
            let mut stored = publication;
            stored.error = message.clone();
            upsert_publication(&stored);
            failed_publication(&message)
        }
    }
}

pub(crate) fn migrate_legacy_anime_file() {
    let state = crate::state::state();
    let legacy = state.data_dir.join("last-anime-date.txt");
    if !legacy.exists() {
        return;
    }
    let value = std::fs::read_to_string(&legacy)
        .map(|text| text.trim().to_string())
        .unwrap_or_default();
    if !value.is_empty() && latest_publication().is_none() {
        let now = epoch_seconds();
        let publication = Publication {
            id: format!("legacy-{value}"),
            guild_id: String::new(),
            channel_id: String::new(),
            message_id: String::new(),
            schedule_date: value,
            published_at: now,
            updated_at: now,
            status: "legacy".to_string(),
            count: 0,
            error: String::new(),
            content_hash: String::new(),
            updated: false,
        };
        upsert_publication(&publication);
    }
    let migrated = state.data_dir.join("last-anime-date.txt.migrated");
    match std::fs::rename(&legacy, &migrated) {
        Ok(()) => tracing::info!("[Anime] Zmigrowano last-anime-date.txt do anime-data.json."),
        Err(error) => tracing::error!("[Anime] Migracja last-anime-date.txt: {error}"),
    }
}

async fn send_dm_panel(
    ctx: &serenity::all::Context,
    user: &serenity::all::User,
    panel: Panel,
) -> Result<(), String> {
    let channel = user
        .create_dm_channel(&ctx.http)
        .await
        .map_err(|error| error.to_string())?;
    send_panel_to_channel(ctx, channel.id.widen(), panel)
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub(crate) async fn send_test_notification(
    ctx: &serenity::all::Context,
    user_id: u64,
) -> bool {
    let Ok(user) = ctx.http.get_user(UserId::new(user_id)).await else {
        return false;
    };
    let panel = ui::brand("")
        .text("## Test powiadomień\nTo wiadomość testowa Daily Anime.")
        .footer();
    send_dm_panel(ctx, &user, panel).await.is_ok()
}

fn record_subscription_result(
    user_id: &str,
    media_id: i64,
    episode: i64,
    before: bool,
    error: Option<String>,
) {
    let state = crate::state::state();
    state.anime.write(|data| {
        if let Some(subscription) = data
            .subscriptions
            .get_mut(user_id)
            .and_then(|map| map.get_mut(&media_id.to_string()))
        {
            match error {
                Some(error) => {
                    subscription.last_error = if error.trim().is_empty() {
                        "Nie mozna wyslac DM.".to_string()
                    } else {
                        error
                    };
                    subscription.last_notified_at = epoch_seconds();
                    if before {
                        subscription.before_episode = episode;
                    } else {
                        subscription.after_episode = episode;
                    }
                }
                None => {
                    if before {
                        subscription.before_episode = episode;
                    } else {
                        subscription.after_episode = episode;
                    }
                    subscription.last_episode =
                        subscription.last_episode.max(episode);
                    subscription.last_notified_at = epoch_seconds();
                    subscription.last_error.clear();
                }
            }
        }
    });
    state.anime.save();
}

pub(crate) async fn check_notifications(ctx: &serenity::all::Context) {
    let state = crate::state::state();
    let settings = state.anime.settings();
    if !settings.notifications_enabled {
        return;
    }
    if ANIME_NOTIFY_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let subscriptions: Vec<(String, Vec<Subscription>)> = state.anime.read(|data| {
        data.subscriptions
            .iter()
            .map(|(user_id, map)| (user_id.clone(), map.values().cloned().collect()))
            .collect()
    });
    let now = epoch_seconds();
    let before_window = settings.notify_before_minutes.max(0) as i64 * 60;
    let after_window = settings.notify_after_minutes.max(0) as i64 * 60;
    let mut sent = 0usize;
    'users: for (user_id, list) in subscriptions {
        let Ok(user_u64) = user_id.parse::<u64>() else {
            continue;
        };
        let Ok(user) = ctx.http.get_user(UserId::new(user_u64)).await else {
            continue;
        };
        for subscription in list {
            if sent >= 40 {
                break 'users;
            }
            let Some(media) = fetch_details(subscription.media_id).await else {
                continue;
            };
            let Some((airing_at, episode)) = media.next_airing else {
                continue;
            };
            if episode <= 0 {
                continue;
            }
            let before = airing_at - now;
            let after = now - airing_at;
            if subscription.before
                && before > 0
                && before <= before_window
                && subscription.before_episode < episode
            {
                let text = format!(
                    "**{}** - odcinek {} za {} min.\nAniList: {}\n-# Godzina AniList nie musi odpowiadac dostepnosci na polskich platformach.",
                    short_title(&media.title, 90),
                    episode,
                    (before / 60).max(1),
                    media.site_url
                );
                let panel = ui::brand("").text(text).footer();
                let result = send_dm_panel(ctx, &user, panel).await;
                record_subscription_result(
                    &user_id,
                    subscription.media_id,
                    episode,
                    true,
                    result.err(),
                );
                sent += 1;
            }
            if subscription.after
                && after >= after_window
                && after <= 6 * 3600
                && subscription.after_episode < episode
            {
                let text = format!(
                    "**{}** - odcinek {} powinien byc juz dostepny.\nAniList: {}\n-# Sprawdz regionalna dostepnosc platformy.",
                    short_title(&media.title, 90),
                    episode,
                    media.site_url
                );
                let panel = ui::brand("").text(text).footer();
                let result = send_dm_panel(ctx, &user, panel).await;
                record_subscription_result(
                    &user_id,
                    subscription.media_id,
                    episode,
                    false,
                    result.err(),
                );
                sent += 1;
            }
        }
    }
    ANIME_NOTIFY_RUNNING.store(false, Ordering::SeqCst);
}

pub(crate) async fn publish_schedule(
    ctx: &serenity::all::Context,
    guild_id: Option<GuildId>,
) -> Result<(usize, MessageId), String> {
    let result = scheduler_publish(ctx, guild_id, true).await;
    if result.status == "success" {
        let Ok(message_u64) = result.message_id.trim().parse::<u64>() else {
            return Err("Nieprawidlowy ID wiadomosci publikacji.".to_string());
        };
        Ok((result.count.max(0) as usize, MessageId::new(message_u64)))
    } else if result.error.trim().is_empty() {
        Err("Nieznany blad.".to_string())
    } else {
        Err(result.error)
    }
}

async fn handle_watchlist(ctx: &serenity::all::Context, command: &CommandInteraction) {
    let user_id = actor_id(command).get().to_string();
    let action = string_option(command, "akcja").unwrap_or_else(|| "lista".to_string());
    if action == "lista" {
        defer(ctx, command, true).await;
        edit_panel(ctx, command, build_watchlist_panel(&user_id)).await;
        return;
    }
    defer(ctx, command, true).await;
    let title = string_option(command, "tytul").unwrap_or_default();
    if title.trim().is_empty() {
        let panel = ui::error("Nie znaleziono anime")
            .text("Podaj tytul lub wybierz anime z listy podpowiedzi.")
            .footer();
        edit_panel(ctx, command, panel).await;
        return;
    }
    let Some(media) = resolve_media(&title).await else {
        let panel = ui::error("Nie znaleziono anime")
            .text("Podaj tytul lub wybierz anime z listy podpowiedzi.")
            .footer();
        edit_panel(ctx, command, panel).await;
        return;
    };
    let state = crate::state::state();
    match action.as_str() {
        "usun" => {
            state.anime.unwatch(&user_id, media.id);
            state.anime.save();
            let panel = ui::success("Usunieto z watchlisty")
                .text(format!(
                    "**{}** nie jest juz na Twojej liscie.",
                    short_title(&media.title, 80)
                ))
                .footer();
            edit_panel(ctx, command, panel).await;
        }
        _ => {
            let mut entry = state.anime.watch(&user_id, media.id).unwrap_or_else(|| WatchEntry {
                media_id: media.id,
                title: media.title.clone(),
                status: "PLANNING".to_string(),
                progress: 0,
                added_at: 0,
                updated_at: 0,
                cover: media.cover.clone(),
                url: media.site_url.clone(),
                notify: true,
            });
            if entry.title.trim().is_empty() {
                entry.title = media.title.clone();
            }
            if entry.cover.trim().is_empty() {
                entry.cover = media.cover.clone();
            }
            if entry.url.trim().is_empty() {
                entry.url = media.site_url.clone();
            }
            if action == "status"
                && let Some(status) = string_option(command, "status") {
                    entry.status = status;
                }
            if action == "postep" {
                entry.progress = integer_option(command, "odcinek").unwrap_or(0).max(0) as i32;
            }
            state.anime.save_watch(&user_id, entry);
            state.anime.save();
            let panel = build_details_panel(&media, &user_id);
            edit_panel(ctx, command, panel).await;
        }
    }
}

// ============================================================================
// Autocomplete: /anime szukaj fraza oraz /watchlist tytul
// ============================================================================

async fn autocomplete_media(term: &str) -> Vec<Media> {
    if term.trim().is_empty() {
        return Vec::new();
    }
    match query_media(MediaParams {
        page: 1,
        per_page: 10,
        sort: "SEARCH_MATCH",
        season: None,
        year: None,
        format: None,
        status: None,
        search: Some(term),
        genre: None,
        year_from: None,
        year_to: None,
        ttl: ttl_list(),
    })
    .await
    {
        Some(page) => page.items,
        None => Vec::new(),
    }
}

struct AnimeSearchAutocomplete;

impl AutocompleteHandler for AnimeSearchAutocomplete {
    fn handle<'a>(
        &'a self,
        ctx: &'a serenity::all::Context,
        command: &'a CommandInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(focused) = command.data.autocomplete() else {
                return;
            };
            if !matches!(focused.name, "fraza" | "tytul") {
                respond_autocomplete(ctx, command, Vec::new()).await;
                return;
            }
            let wants_id = focused.name == "tytul";
            let term = autocomplete_query(command);
            if term.trim().is_empty() {
                respond_autocomplete(ctx, command, Vec::new()).await;
                return;
            }
            let choices = autocomplete_media(&term)
                .await
                .into_iter()
                .map(|media| {
                    let name = format!(
                        "[{}] {}",
                        format_label(&media.format),
                        short_title(&media.title, 75)
                    );
                    let value = if wants_id {
                        media.id.to_string()
                    } else {
                        name.clone()
                    };
                    (name, value)
                })
                .collect();
            respond_autocomplete(ctx, command, choices).await;
        })
    }
}

inventory::submit! {
    AutocompleteRegistration {
        name: "anime",
        create: || Box::new(AnimeSearchAutocomplete) as Box<dyn AutocompleteHandler>,
    }
}

// ============================================================================
// /topanime
// ============================================================================

#[derive(Clone, Debug)]
struct TopItem {
    title: String,
    url: String,
    score: i64,
}

type TopCache = Mutex<HashMap<String, (Instant, Vec<TopItem>)>>;

fn top_cache() -> &'static TopCache {
    static CACHE: OnceLock<TopCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

async fn fetch_top(sort: &str) -> Option<Vec<TopItem>> {
    if let Ok(guard) = top_cache().lock()
        && let Some((created, items)) = guard.get(sort)
            && created.elapsed() < Duration::from_secs(30 * 60) {
                return Some(items.clone());
            }
    let data = anilist::query(
        TOP_QUERY,
        json!({ "page": 1, "perPage": 50, "sort": [sort] }),
        1800,
    )
    .await?;
    let media = data
        .get("Page")?
        .get("media")?
        .as_array()?;
    let mut items = Vec::new();
    for element in media {
        let title = element.get("title").and_then(|title| {
            ["english", "romaji"].iter().find_map(|key| {
                title
                    .get(*key)
                    .and_then(Value::as_str)
                    .filter(|value| !value.trim().is_empty())
                    .map(str::to_string)
            })
        });
        let Some(title) = title else {
            continue;
        };
        let id = ji64(element, "id", 0);
        let raw_url = jstr(element, "siteUrl");
        let url = if safe_url(&raw_url) {
            raw_url
        } else {
            format!("https://anilist.co/anime/{id}")
        };
        let score = element
            .get("averageScore")
            .and_then(Value::as_i64)
            .unwrap_or(-1);
        items.push(TopItem { title, url, score });
    }
    if items.is_empty() {
        return Some(items);
    }
    if let Ok(mut guard) = top_cache().lock() {
        if guard.len() > 50 {
            guard.clear();
        }
        guard.insert(sort.to_string(), (Instant::now(), items.clone()));
    }
    Some(items)
}

fn top_sort_label(sort: &str) -> &'static str {
    match sort {
        "POPULARITY_DESC" => "Najpopularniejsze",
        "SCORE_DESC" => "Najwyżej oceniane",
        _ => "Trending",
    }
}

fn link_title(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|ch| match ch {
            '[' => '(',
            ']' => ')',
            _ => ch,
        })
        .collect();
    let count = cleaned.chars().count();
    if count > 60 {
        let mut truncated: String = cleaned.chars().take(59).collect();
        truncated = truncated.trim_end().to_string();
        truncated.push('…');
        truncated
    } else {
        cleaned
    }
}

fn build_top_panel(sort: &str, items: &[TopItem], page: i64, icon: &str) -> Panel {
    const PER_PAGE: usize = 25;
    let total_pages = (items.len().div_ceil(PER_PAGE).max(1)) as i64;
    let page = page.clamp(0, total_pages - 1);
    let mut panel = ui::brand("Top 50 anime");
    panel = panel
        .section(
            icon,
            format!(
                "## `📈` Top 50 — {}\n`🔗`〡Kliknij tytuł, aby otworzyć stronę anime na AniList.\n-# Źródło danych: AniList",
                top_sort_label(sort)
            ),
        )
        .separator();
    let start = page as usize * PER_PAGE;
    let end = (start + PER_PAGE).min(items.len());
    let mut list = String::new();
    for (offset, item) in items[start..end].iter().enumerate() {
        let index = start + offset;
        list.push_str(&format!(
            "`{:02}.` [{}]({})",
            index + 1,
            link_title(&item.title),
            item.url
        ));
        if item.score > 0 {
            list.push_str(&format!(" · ⭐ `{}`", item.score));
        }
        list.push('\n');
    }
    panel = panel.text(list.trim());
    let mut buttons: Vec<CreateButton<'static>> = Vec::new();
    if page > 0 {
        buttons.push(
            CreateButton::new(format!("anime_top:{sort}:{}", page - 1))
                .label("◀ Poprzednia")
                .style(ButtonStyle::Secondary),
        );
    }
    if page + 1 < total_pages {
        buttons.push(
            CreateButton::new(format!("anime_top:{sort}:{}", page + 1))
                .label("Następna ▶")
                .style(ButtonStyle::Primary),
        );
    }
    if !buttons.is_empty() {
        panel = panel.row(CreateActionRow::buttons(buttons));
    }
    panel
        .small(format!("Strona {} / {}", page + 1, total_pages))
        .footer()
}

#[allow(dead_code)]
async fn handle_topanime(ctx: &serenity::all::Context, command: &CommandInteraction) {
    let sort = string_option(command, "sortowanie").unwrap_or_else(|| "POPULARITY_DESC".to_string());
    defer(ctx, command, false).await;
    let icon = icon_for(ctx, command.guild_id);
    match fetch_top(&sort).await {
        Some(items) if !items.is_empty() => {
            let panel = build_top_panel(&sort, &items, 0, &icon);
            edit_panel(ctx, command, panel).await;
        }
        _ => {
            let panel = ui::error("Nie udało się pobrać listy")
                .text("AniList nie odpowiedział poprawnie. Spróbuj ponownie.")
                .footer();
            edit_panel(ctx, command, panel).await;
        }
    }
}

struct AnimeTopButton;

impl ButtonHandler for AnimeTopButton {
    fn handle<'a>(
        &'a self,
        ctx: &'a serenity::all::Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(rest) = id.strip_prefix("anime_top:") else {
                return;
            };
            let parts: Vec<&str> = rest.splitn(2, ':').collect();
            if parts.len() < 2 {
                return;
            }
            let sort = parts[0];
            let Ok(page) = parts[1].parse::<i64>() else {
                return;
            };
            if let Err(err) = interaction.defer(&ctx.http).await {
                tracing::error!("[AnimeTop] defer: {err}");
                return;
            }
            let icon = icon_for(ctx, interaction.guild_id);
            match fetch_top(sort).await {
                Some(items) if !items.is_empty() => {
                    let panel = build_top_panel(sort, &items, page, &icon);
                    component_update_panel(ctx, interaction, panel).await;
                }
                _ => {
                    let panel = ui::error("Nie udało się pobrać listy")
                        .text("Spróbuj ponownie za chwilę.")
                        .footer();
                    component_update_panel(ctx, interaction, panel).await;
                }
            }
        })
    }
}

inventory::submit! {
    ButtonRegistration { key: "anime_top:", create: || Box::new(AnimeTopButton) }
}

// ============================================================================
// /polec
// ============================================================================

const REROLL_ID: &str = "anime_reroll";
const LANG_ID: &str = "anime_lang";

#[derive(Clone)]
struct RandomState {
    media: Value,
    genre: Option<String>,
    polish: bool,
}

fn random_states() -> &'static Mutex<HashMap<u64, RandomState>> {
    static STATES: OnceLock<Mutex<HashMap<u64, RandomState>>> = OnceLock::new();
    STATES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn remember_random(message_id: u64, state: RandomState) {
    if let Ok(mut map) = random_states().lock() {
        if map.len() >= 256 {
            map.clear();
        }
        map.insert(message_id, state);
    }
}

fn get_random(message_id: u64) -> Option<RandomState> {
    random_states()
        .lock()
        .ok()
        .and_then(|map| map.get(&message_id).cloned())
}

async fn fetch_random(genre: Option<&str>) -> Option<Value> {
    let has_genre = genre.map(|value| !value.trim().is_empty()).unwrap_or(false);
    for _ in 0..3 {
        let page = rand::random_range(1..=20i64);
        let (query, variables) = if has_genre {
            (
                RANDOM_QUERY_GENRE,
                json!({ "page": page, "genre": genre.unwrap_or("") }),
            )
        } else {
            (RANDOM_QUERY, json!({ "page": page }))
        };
        let Some(data) = anilist::query(query, variables, 600).await else {
            continue;
        };
        let Some(items) = data
            .get("Page")
            .and_then(|page| page.get("media"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        if items.is_empty() {
            continue;
        }
        let mut all: Vec<&Value> = Vec::new();
        let mut good: Vec<&Value> = Vec::new();
        for item in items {
            if !item.is_object() {
                continue;
            }
            all.push(item);
            let status = opt_str(item, "status").unwrap_or_default();
            if status == "NOT_YET_RELEASED" {
                continue;
            }
            let score = item.get("averageScore").and_then(Value::as_i64).unwrap_or(-1);
            if score >= 60 {
                good.push(item);
            }
        }
        let pool = if good.is_empty() { all } else { good };
        if pool.is_empty() {
            continue;
        }
        let index = rand::random_range(0..pool.len());
        return Some(pool[index].clone());
    }
    None
}

fn pick_title_value(media: &Value) -> String {
    let Some(title) = media.get("title").filter(|value| value.is_object()) else {
        return "Nieznany tytuł".to_string();
    };
    for key in ["english", "romaji"] {
        if let Some(value) = title.get(key).and_then(Value::as_str)
            && !value.trim().is_empty() {
                return value.to_string();
            }
    }
    "Nieznany tytuł".to_string()
}

fn cover_url(media: &Value) -> Option<String> {
    let cover = media.get("coverImage").filter(|value| value.is_object())?;
    for key in ["extraLarge", "large"] {
        if let Some(value) = cover.get(key).and_then(Value::as_str)
            && !value.trim().is_empty() {
                return Some(value.to_string());
            }
    }
    None
}

fn pretty_genre(genre: &str) -> String {
    match genre {
        "Action" => "Akcja",
        "Adventure" => "Przygoda",
        "Comedy" => "Komedia",
        "Drama" => "Dramat",
        "Fantasy" => "Fantasy",
        "Horror" => "Horror",
        "Mahou Shoujo" => "Magical Girl",
        "Mecha" => "Mecha",
        "Music" => "Muzyka",
        "Mystery" => "Tajemnica",
        "Psychological" => "Psychologiczne",
        "Romance" => "Romans",
        "Sci-Fi" => "Sci-Fi",
        "Slice of Life" => "Okruchy życia",
        "Sports" => "Sport",
        "Supernatural" => "Nadprzyrodzone",
        "Thriller" => "Thriller",
        "Historical" => "Historyczne",
        "Military" => "Militarne",
        "School" => "Szkolne",
        "Space" => "Kosmos",
        "Vampire" => "Wampiry",
        "Demons" => "Demony",
        "Magic" => "Magia",
        "Super Power" => "Supermoce",
        "Game" => "Gry",
        "Cars" => "Samochody",
        "Kids" => "Dla dzieci",
        "Parody" => "Parodia",
        "Samurai" => "Samuraje",
        "Martial Arts" => "Sztuki walki",
        "Police" => "Policja",
        "Gourmet" => "Kulinaria",
        other => other,
    }
    .to_string()
}

fn join_genres(media: &Value, polish: bool) -> String {
    let Some(array) = media.get("genres").and_then(Value::as_array) else {
        return String::new();
    };
    array
        .iter()
        .filter_map(Value::as_str)
        .map(|genre| {
            if polish {
                pretty_genre(genre)
            } else {
                genre.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

fn clean_random_description(value: Option<&str>) -> String {
    let Some(value) = value else {
        return String::new();
    };
    let mut text = value.to_string();
    for (from, to) in [
        ("<br>", "\n"),
        ("<br/>", "\n"),
        ("<br />", "\n"),
        ("<br>\n", "\n"),
    ] {
        text = text.replace(from, to);
    }
    let mut text = strip_tags(&text);
    for (from, to) in [
        ("&amp;", "&"),
        ("&quot;", "\""),
        ("&#039;", "'"),
        ("&apos;", "'"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&mdash;", "—"),
        ("&ndash;", "–"),
        ("&hellip;", "…"),
    ] {
        text = text.replace(from, to);
    }
    while text.contains("\n\n\n") {
        text = text.replace("\n\n\n", "\n\n");
    }
    text.trim().to_string()
}

fn random_pretty_format(format: &str) -> String {
    match format {
        "TV" => "TV",
        "TV_SHORT" => "TV krótkie",
        "MOVIE" => "Film",
        "OVA" => "OVA",
        "ONA" => "ONA",
        "SPECIAL" => "Specjalny",
        "MUSIC" => "Muzyka",
        "" => "",
        other => other,
    }
    .to_string()
}

fn random_pretty_status(status: Option<&str>) -> String {
    match status {
        None => "`?`".to_string(),
        Some("FINISHED") => "Zakończone".to_string(),
        Some("RELEASING") => "Emitowane".to_string(),
        Some("NOT_YET_RELEASED") => "Zapowiedź".to_string(),
        Some("CANCELLED") => "Anulowane".to_string(),
        Some("HIATUS") => "Wstrzymane".to_string(),
        Some(other) => other.to_string(),
    }
}

async fn build_random_panel(media: &Value, genre: Option<&str>, polish: bool) -> Panel {
    let title = pick_title_value(media);
    let cover = cover_url(media);
    let score = media
        .get("averageScore")
        .and_then(Value::as_i64)
        .unwrap_or(-1);
    let format = random_pretty_format(&opt_str(media, "format").unwrap_or_default());
    let status = random_pretty_status(opt_str(media, "status").as_deref());
    let year = media.get("seasonYear").and_then(Value::as_i64).unwrap_or(0);
    let episodes = media.get("episodes").and_then(Value::as_i64).unwrap_or(-1);
    let site_url = opt_str(media, "siteUrl").unwrap_or_default();
    let description = clean_random_description(opt_str(media, "description").as_deref());
    let genres = join_genres(media, polish);

    let mut subtitle = format!(
        "`⭐`〡Ocena: **{}**",
        if score >= 0 {
            format!("{score}/100")
        } else {
            "brak".to_string()
        }
    );
    if !format.is_empty() {
        subtitle.push_str(&format!(" · `📺`〡{format}"));
    }
    if year > 0 {
        subtitle.push_str(&format!(" · `📅`〡{year}"));
    }

    let mut panel = ui::brand("Polecanka anime");
    if let Some(cover) = cover {
        panel = panel.header(cover, &title, Some(subtitle.as_str()));
    } else {
        panel = panel.text(format!("## {title}\n{subtitle}"));
    }

    if !description.is_empty() {
        let shown = if polish {
            let translated = translate::to_polish(&description).await;
            if translated.trim().is_empty() {
                description.clone()
            } else {
                translated
            }
        } else {
            description.clone()
        };
        panel = panel.text(ui::trim(&shown, 700));
    }
    if !genres.is_empty() {
        panel = panel.field("`🏷️`〡Gatunki", genres);
    }
    panel = panel
        .field(
            "`🌐`〡Język opisu",
            if polish {
                "polski"
            } else {
                "angielski (oryginał)"
            },
        )
        .field(
            "`📼`〡Odcinki",
            if episodes > 0 {
                episodes.to_string()
            } else {
                "`?`".to_string()
            },
        )
        .field("`📟`〡Status", status);

    let reroll_id = match genre.filter(|value| !value.trim().is_empty()) {
        Some(genre) => format!("{REROLL_ID}:{}", encode_genre(genre)),
        None => REROLL_ID.to_string(),
    };
    let toggle = CreateButton::new(LANG_ID)
        .label(if polish {
            "🌐〡Oryginał (EN)"
        } else {
            "🇵🇱〡Polski"
        })
        .style(ButtonStyle::Secondary);
    let mut buttons: Vec<CreateButton<'static>> = vec![
        CreateButton::new(reroll_id)
            .label("🎲 Losuj ponownie")
            .style(ButtonStyle::Primary),
        toggle,
    ];
    if safe_url(&site_url) {
        buttons.push(CreateButton::new_link(site_url).label("🔗 AniList"));
    }
    panel.row(CreateActionRow::buttons(buttons)).footer()
}

async fn handle_polec(ctx: &serenity::all::Context, command: &CommandInteraction) {
    let genre = string_option(command, "gatunek").filter(|value| !value.trim().is_empty());
    defer(ctx, command, false).await;
    match fetch_random(genre.as_deref()).await {
        Some(media) => {
            let panel = build_random_panel(&media, genre.as_deref(), true).await;
            if let Some(message) = edit_panel_message(ctx, command, panel).await {
                remember_random(
                    message.id.get(),
                    RandomState {
                        media,
                        genre,
                        polish: true,
                    },
                );
            }
        }
        None => {
            let panel = ui::error("Nie znaleziono propozycji")
                .text("Spróbuj ponownie za chwilę.")
                .footer();
            edit_panel(ctx, command, panel).await;
        }
    }
}

struct AnimeRandomButton;

impl ButtonHandler for AnimeRandomButton {
    fn handle<'a>(
        &'a self,
        ctx: &'a serenity::all::Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            if !id.starts_with(REROLL_ID) && !id.starts_with(LANG_ID) {
                return;
            }
            let message_id = interaction.message.id.get();
            let state = get_random(message_id);

            if id.starts_with(LANG_ID) {
                let Some(state) = state else {
                    let panel = ui::warn("Nie mogę zmienić języka")
                        .text(
                            "Ta wiadomość jest zbyt stara lub bot został zrestartowany. Uruchom `/anime polec` ponownie.",
                        )
                        .footer();
                    component_reply_panel(ctx, interaction, panel, true).await;
                    return;
                };
                if let Err(err) = interaction.defer(&ctx.http).await {
                    tracing::error!("[AnimeRandom] defer: {err}");
                    return;
                }
                let polish = !state.polish;
                let panel = build_random_panel(&state.media, state.genre.as_deref(), polish).await;
                component_update_panel(ctx, interaction, panel).await;
                remember_random(
                    message_id,
                    RandomState {
                        media: state.media,
                        genre: state.genre,
                        polish,
                    },
                );
                return;
            }

            let mut genre: Option<String> = None;
            if let Some(separator) = id.find(':') {
                genre = decode_genre(&id[separator + 1..]);
            }
            let final_genre = state
                .as_ref()
                .and_then(|value| value.genre.clone())
                .or(genre);
            let polish = state.as_ref().map(|value| value.polish).unwrap_or(true);
            if let Err(err) = interaction.defer(&ctx.http).await {
                tracing::error!("[AnimeRandom] defer: {err}");
                return;
            }
            match fetch_random(final_genre.as_deref()).await {
                Some(media) => {
                    let panel =
                        build_random_panel(&media, final_genre.as_deref(), polish).await;
                    component_update_panel(ctx, interaction, panel).await;
                    remember_random(
                        message_id,
                        RandomState {
                            media,
                            genre: final_genre,
                            polish,
                        },
                    );
                }
                None => {
                    let panel = ui::error("Nie znaleziono propozycji")
                        .text("Spróbuj ponownie za chwilę.")
                        .footer();
                    component_update_panel(ctx, interaction, panel).await;
                }
            }
        })
    }
}

inventory::submit! {
    ButtonRegistration { key: "anime_reroll", create: || Box::new(AnimeRandomButton) }
}
inventory::submit! {
    ButtonRegistration { key: "anime_lang", create: || Box::new(AnimeRandomButton) }
}

// ============================================================================
// /emoji, /opening, /quiztop
// ============================================================================

const EMOJI: &[(&str, &str)] = &[
    ("Naruto", "🍥🦊🥷"),
    ("One Piece", "🏴‍☠️🍖👒"),
    ("Atak Tytanów", "🧱👊🗡️🦶"),
    ("Death Note", "📓💀🍎"),
    ("Fullmetal Alchemist", "⚗️🤖🦾"),
    ("Demon Slayer", "🗡️👺💧"),
    ("Jujutsu Kaisen", "👁️🖐️🐺"),
    ("My Hero Academia", "🦸💪🏫"),
    ("Tokyo Ghoul", "☕🩸👁️"),
    ("Sword Art Online", "⚔️🎮🕶️"),
    ("Hunter x Hunter", "🎣🃏🐜"),
    ("Dragon Ball", "🐉🟠💥"),
    ("Pokémon", "⚡🔴🐭"),
    ("Sailor Moon", "🌙🎀🐱"),
    ("Neon Genesis Evangelion", "🤖🟣✝️"),
    ("Cowboy Bebop", "🚀🎷🐕"),
    ("Steins;Gate", "🕰️🥚📱"),
    ("Spy x Family", "🕵️👧🐶"),
    ("Chainsaw Man", "🪚👹🩸"),
    ("Oshi no Ko", "⭐👁️🎤"),
    ("Frieren", "🧝‍♀️🪄⏳"),
    ("Violet Evergarden", "📝🦾💌"),
    ("K-On!", "🎸🍰🎵"),
    ("Haikyuu!!", "🏐🦅"),
    ("Blue Lock", "⚽🔒"),
    ("Mashle", "💪🥛🧹"),
];

const OPENINGS: &[(&str, &str)] = &[
    ("Demon Slayer", "Gurenge"),
    ("Atak Tytanów", "Guren no Yumiya"),
    ("Tokyo Ghoul", "Unravel"),
    ("Sword Art Online", "Crossing Field"),
    ("Naruto Shippuden", "Silhouette"),
    ("Naruto Shippuden", "Blue Bird"),
    ("Fullmetal Alchemist: Brotherhood", "Again"),
    ("Jujutsu Kaisen", "Kaikai Kitan"),
    ("Chainsaw Man", "Kick Back"),
    ("Oshi no Ko", "Idol"),
    ("Spy x Family", "Mixed Nuts"),
    ("Neon Genesis Evangelion", "A Cruel Angel's Thesis"),
    ("Cowboy Bebop", "Tank!"),
    ("Dragon Ball Z", "Cha-La Head-Cha-La"),
    ("One Piece", "We Are!"),
    ("K-On!", "Don't Say Lazy"),
    ("Steins;Gate", "Hacking to the Gate"),
    ("No Game No Life", "This Game"),
    ("Log Horizon", "Database"),
    ("Mashle", "Bling-Bang-Bang-Born"),
];

#[derive(Clone)]
struct QuizRound {
    kind: String,
    correct: String,
    options: Vec<String>,
    created_at: i64,
}

const QUIZ_SESSION_TTL: i64 = 15 * 60;

fn quiz_sessions() -> &'static Mutex<HashMap<u64, QuizRound>> {
    static SESSIONS: OnceLock<Mutex<HashMap<u64, QuizRound>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn store_quiz_session(message_id: u64, round: QuizRound) {
    if let Ok(mut map) = quiz_sessions().lock() {
        let now = epoch_seconds();
        map.retain(|_, session| now - session.created_at < QUIZ_SESSION_TTL);
        if map.len() > 500 {
            map.clear();
        }
        map.insert(message_id, round);
    }
}

fn trim_label(label: &str) -> String {
    if label.chars().count() > 78 {
        let mut out: String = label.chars().take(77).collect();
        out.push('…');
        out
    } else {
        label.to_string()
    }
}

fn build_quiz_round(kind: &str) -> Option<(Panel, QuizRound)> {
    let opening = kind == "opening";
    let pool = if opening { OPENINGS } else { EMOJI };
    if pool.len() < 4 {
        return None;
    }
    let correct_index = rand::random_range(0..pool.len());
    let (correct_title, hint) = pool[correct_index];
    let mut options = vec![correct_title.to_string()];
    let mut guard = 0;
    while options.len() < 4 && guard < 200 {
        guard += 1;
        let candidate = pool[rand::random_range(0..pool.len())].0.to_string();
        if !options.contains(&candidate) {
            options.push(candidate);
        }
    }
    for index in (1..options.len()).rev() {
        let swap_with = rand::random_range(0..=index);
        options.swap(index, swap_with);
    }
    let kind_name = if opening { "opening" } else { "emoji" };
    let mut panel = ui::brand("Zgadywanka anime");
    if opening {
        panel = panel.text(format!(
            "## `🎵` Zgadnij opening\n`🎶`〡**„{hint}”**\n-# Które anime ma ten opening? Wybierz odpowiedź przyciskiem."
        ));
    } else {
        panel = panel.text(format!(
            "## `🧩` Zgadnij anime po emoji\n# {hint}\n-# Wybierz odpowiedź przyciskiem poniżej."
        ));
    }
    let buttons: Vec<CreateButton<'static>> = options
        .iter()
        .enumerate()
        .map(|(index, option)| {
            CreateButton::new(format!("quiz:answer:{kind_name}:{index}"))
                .label(trim_label(option))
                .style(ButtonStyle::Secondary)
        })
        .collect();
    panel = panel.buttons(buttons).footer();
    Some((
        panel,
        QuizRound {
            kind: kind_name.to_string(),
            correct: correct_title.to_string(),
            options,
            created_at: epoch_seconds(),
        },
    ))
}

async fn start_quiz_round(
    ctx: &serenity::all::Context,
    command: &CommandInteraction,
    kind: &str,
) {
    let Some((panel, round)) = build_quiz_round(kind) else {
        let panel = ui::error("Brak pytań")
            .text("Spróbuj ponownie za chwilę.")
            .footer();
        reply_panel(ctx, command, panel, true).await;
        return;
    };
    reply_panel(ctx, command, panel, false).await;
    match command.get_response(&ctx.http).await {
        Ok(message) => store_quiz_session(message.id.get(), round),
        Err(err) => tracing::error!("[AnimeQuiz] Nie udało się pobrać wiadomości: {err}"),
    }
}

fn update_quiz_stats(user_id: &str, correct: bool) -> crate::models::QuizStats {
    let state = crate::state::state();
    let stats = state.quiz.write(|map| {
        let entry = map.entry(user_id.to_string()).or_default();
        entry.answered += 1;
        if correct {
            entry.points += 1;
            entry.streak += 1;
            if entry.streak > entry.best {
                entry.best = entry.streak;
            }
        } else {
            entry.streak = 0;
        }
        entry.clone()
    });
    state.quiz.save();
    stats
}

fn record_quiz_analytics(interaction: &ComponentInteraction, correct: bool) {
    let Some(guild_id) = interaction.guild_id else {
        return;
    };
    let now = Utc::now();
    let day = now.format("%Y-%m-%d").to_string();
    let hour = now.hour() as usize;
    crate::state::state().analytics.quiz(
        &guild_id.get().to_string(),
        &interaction.user.id.get().to_string(),
        correct,
        &day,
        hour,
    );
}

async fn handle_quiztop(ctx: &serenity::all::Context, command: &CommandInteraction) {
    let state = crate::state::state();
    let mut entries: Vec<(String, crate::models::QuizStats)> = state.quiz.read(|map| {
        map.iter()
            .filter(|(_, stats)| stats.points > 0)
            .map(|(user_id, stats)| (user_id.clone(), stats.clone()))
            .collect()
    });
    entries.sort_by_key(|a| std::cmp::Reverse(a.1.points));
    entries.truncate(10);
    if entries.is_empty() {
        let panel = ui::warn("Ranking quizu jest pusty")
            .text("Zagraj `/emoji` albo `/opening`, aby zdobyć pierwsze punkty!")
            .footer();
        reply_panel(ctx, command, panel, true).await;
        return;
    }
    let icon = icon_for(ctx, command.guild_id);
    let mut panel = ui::brand("Ranking quizu").header(
        icon,
        "Najlepsi gracze",
        Some("`🧠`〡Ranking według poprawnych odpowiedzi"),
    );
    let medals = ["🥇", "🥈", "🥉"];
    for (index, (user_id, stats)) in entries.iter().enumerate() {
        let icon = if index < 3 {
            medals[index].to_string()
        } else {
            format!("`#{:02}`", index + 1)
        };
        panel = panel.field(
            format!("{icon}〡<@{user_id}>"),
            format!(
                "**{}** pkt · `{}` odpowiedzi · rekord serii `{}`",
                stats.points, stats.answered, stats.best
            ),
        );
    }
    reply_panel(ctx, command, panel.footer(), false).await;
}

struct AnimeQuizButton;

impl ButtonHandler for AnimeQuizButton {
    fn handle<'a>(
        &'a self,
        ctx: &'a serenity::all::Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            if !id.starts_with("quiz:") {
                return;
            }
            if let Some(kind) = id.strip_prefix("quiz:new:") {
                let Some((panel, round)) = build_quiz_round(kind) else {
                    return;
                };
                store_quiz_session(interaction.message.id.get(), round);
                if let Err(err) = interaction.defer(&ctx.http).await {
                    tracing::error!("[AnimeQuiz] defer: {err}");
                    return;
                }
                component_update_panel(ctx, interaction, panel).await;
                return;
            }
            const ANSWER_PREFIX: &str = "quiz:answer:";
            if !id.starts_with(ANSWER_PREFIX) {
                return;
            }
            let parts: Vec<&str> = id.splitn(4, ':').collect();
            if parts.len() < 4 {
                return;
            }
            let Ok(index) = parts[3].parse::<usize>() else {
                return;
            };
            let message_id = interaction.message.id.get();
            let session = quiz_sessions()
                .lock()
                .ok()
                .and_then(|map| map.get(&message_id).cloned());
            let Some(session) = session else {
                let panel = ui::warn("Runda wygasła")
                    .text("Uruchom komendę ponownie, aby zagrać.")
                    .footer();
                component_reply_panel(ctx, interaction, panel, true).await;
                return;
            };
            if index >= session.options.len() {
                let panel = ui::warn("Runda wygasła")
                    .text("Uruchom komendę ponownie, aby zagrać.")
                    .footer();
                component_reply_panel(ctx, interaction, panel, true).await;
                return;
            }
            let chosen = &session.options[index];
            let correct = chosen == &session.correct;
            let user_id = interaction.user.id.get().to_string();
            let stats = update_quiz_stats(&user_id, correct);
            record_quiz_analytics(interaction, correct);
            let base = if correct {
                ui::success("Dobrze!")
            } else {
                ui::error("Pudło!")
            };
            let heading = if correct {
                "✅ Dobrze!"
            } else {
                "❌ Pudło!"
            };
            let panel = base
                .text(format!(
                    "## {heading}\n`🎯`〡Poprawna odpowiedź: **{}**",
                    session.correct
                ))
                .separator()
                .field(
                    "`🏅`〡Twoje punkty",
                    format!("**{}** (`{}` odpowiedzi)", stats.points, stats.answered),
                )
                .field(
                    "`🔥`〡Seria",
                    format!("`{}` (rekord `{}`)", stats.streak, stats.best),
                )
                .buttons(vec![CreateButton::new(format!(
                    "quiz:new:{}",
                    session.kind
                ))
                .label("🔁 Kolejna runda")
                .style(ButtonStyle::Primary)])
                .footer();
            if let Ok(mut map) = quiz_sessions().lock() {
                map.remove(&message_id);
            }
            if let Err(err) = interaction.defer(&ctx.http).await {
                tracing::error!("[AnimeQuiz] defer: {err}");
                return;
            }
            component_update_panel(ctx, interaction, panel).await;
        })
    }
}

inventory::submit! {
    ButtonRegistration { key: "quiz:", create: || Box::new(AnimeQuizButton) }
}

// ============================================================================
// /anime2 navigation buttons, selects and legacy /anime_panel buttons
// ============================================================================

const WATCH_STATUSES: &[&str] = &["PLANNING", "WATCHING", "COMPLETED", "PAUSED", "DROPPED"];

#[derive(Clone)]
struct PanelSession {
    view: AnimeView,
    #[allow(dead_code)]
    media_id: i64,
    ephemeral: bool,
    updated_at: i64,
}

fn panel_sessions() -> &'static Mutex<HashMap<String, PanelSession>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, PanelSession>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn panel_rate_limits() -> &'static Mutex<HashMap<u64, VecDeque<Instant>>> {
    static RATES: OnceLock<Mutex<HashMap<u64, VecDeque<Instant>>>> = OnceLock::new();
    RATES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn session_key(interaction: &ComponentInteraction) -> String {
    let guild = interaction
        .guild_id
        .map(|id| id.get().to_string())
        .unwrap_or_else(|| "dm".to_string());
    format!("{guild}:{}", interaction.user.id.get())
}

fn default_panel_view_with_settings(key: &str, settings: &AnimeSettings) -> AnimeView {
    let tz = parse_tz(&settings.timezone);
    let today = today_in(tz);
    let key = if view_labels_contains(key) { key } else { "today" };
    AnimeView::schedule(key, Some(today), settings.per_page as i64)
}

fn cleanup_panel_sessions() {
    let now = epoch_seconds();
    if let Ok(mut sessions) = panel_sessions().lock() {
        sessions.retain(|_, session| now - session.updated_at <= 30 * 60);
        if sessions.len() > 500 {
            let mut entries: Vec<(String, i64)> = sessions
                .iter()
                .map(|(key, session)| (key.clone(), session.updated_at))
                .collect();
            entries.sort_by_key(|(_, updated)| *updated);
            let remove = sessions.len().saturating_sub(500);
            for (key, _) in entries.into_iter().take(remove) {
                sessions.remove(&key);
            }
        }
    }
}

fn load_panel_session(interaction: &ComponentInteraction) -> (String, PanelSession) {
    cleanup_panel_sessions();
    let key = session_key(interaction);
    let settings = crate::state::state().anime.settings();
    let preferred = settings.default_view.trim().to_string();
    let initial_key = if view_labels_contains(&preferred) {
        preferred.as_str()
    } else {
        "today"
    };
    let fallback = PanelSession {
        view: default_panel_view_with_settings(initial_key, &settings),
        media_id: 0,
        ephemeral: false,
        updated_at: epoch_seconds(),
    };
    if let Ok(mut sessions) = panel_sessions().lock() {
        if let Some(session) = sessions.get(&key) {
            return (key, session.clone());
        }
        sessions.insert(key.clone(), fallback.clone());
    }
    (key, fallback)
}

fn store_panel_session(key: &str, mut session: PanelSession) {
    session.updated_at = epoch_seconds();
    if let Ok(mut sessions) = panel_sessions().lock() {
        if sessions.len() >= 500 && !sessions.contains_key(key)
            && let Some(oldest) = sessions
                .iter()
                .min_by_key(|(_, session)| session.updated_at)
                .map(|(key, _)| key.clone())
            {
                sessions.remove(&oldest);
            }
        sessions.insert(key.to_string(), session);
    }
}

fn rate_allowed(user_id: u64) -> bool {
    let now = Instant::now();
    let Ok(mut rates) = panel_rate_limits().lock() else {
        return true;
    };
    if rates.len() > 2000 {
        rates.retain(|_, queue| {
            queue
                .back()
                .is_some_and(|last| now.duration_since(*last) <= Duration::from_secs(10))
        });
    }
    let queue = rates.entry(user_id).or_default();
    while let Some(front) = queue.front() {
        if now.duration_since(*front) > Duration::from_secs(10) {
            queue.pop_front();
        } else {
            break;
        }
    }
    if queue.len() >= 20 {
        return false;
    }
    queue.push_back(now);
    true
}

fn message_is_ephemeral(interaction: &ComponentInteraction) -> bool {
    interaction
        .message
        .flags
        .is_some_and(|flags| flags.contains(MessageFlags::EPHEMERAL))
}

fn is_publication_message(message_id: u64) -> bool {
    latest_publication()
        .is_some_and(|publication| publication.message_id == message_id.to_string())
}

async fn component_defer_ephemeral(
    ctx: &serenity::all::Context,
    interaction: &ComponentInteraction,
) {
    let result = interaction
        .create_response(
            &ctx.http,
            CreateInteractionResponse::Defer(
                CreateInteractionResponseMessage::new().ephemeral(true),
            ),
        )
        .await;
    crate::utils::interaction::record_response(result.is_ok());
    if let Err(err) = result {
        tracing::error!("[Anime] defer: {err}");
    }
}

async fn reject_rate_limit(
    ctx: &serenity::all::Context,
    interaction: &ComponentInteraction,
) {
    let panel = ui::warn("Za duzo interakcji").text("Odczekaj chwile i sprobuj ponownie.");
    component_reply_panel(ctx, interaction, panel, true).await;
}

#[allow(clippy::too_many_arguments)]
async fn render_panel_response(
    ctx: &serenity::all::Context,
    interaction: &ComponentInteraction,
    key: &str,
    session: &mut PanelSession,
    view: &AnimeView,
    force_public: bool,
    icon: &str,
    is_select: bool,
) {
    let settings = crate::state::state().anime.settings();
    let public_switch = force_public
        || (settings.public_view_switching
            && !session.ephemeral
            && is_publication_message(interaction.message.id.get()));
    let edit_original = public_switch || message_is_ephemeral(interaction);
    if public_switch {
        session.ephemeral = false;
    } else if edit_original {
        if !is_select {
            session.ephemeral = true;
        }
    } else {
        session.ephemeral = true;
    }
    store_panel_session(key, session.clone());
    if edit_original {
        component_defer(ctx, interaction).await;
    } else {
        component_defer_ephemeral(ctx, interaction).await;
    }
    match build_anime_panel(view, icon).await {
        Ok((panel, _, _)) => component_update_panel(ctx, interaction, panel).await,
        Err(err) => {
            tracing::error!("[Anime] Widok {}: {err}", view.key);
            let panel = build_error_panel(&err, "today", &settings, Some(icon));
            component_update_panel(ctx, interaction, panel).await;
        }
    }
}

async fn send_details_panel(
    ctx: &serenity::all::Context,
    interaction: &ComponentInteraction,
    user_id: &str,
    media_id: i64,
) {
    match fetch_details(media_id).await {
        Some(media) => {
            let panel = build_details_panel(&media, user_id);
            component_update_panel(ctx, interaction, panel).await;
        }
        None => {
            let panel = anime_error_panel("Nie znaleziono anime.");
            component_update_panel(ctx, interaction, panel).await;
        }
    }
}

fn long_part(id: &str, index: usize) -> i64 {
    id.split(':')
        .nth(index)
        .and_then(|part| part.parse::<i64>().ok())
        .unwrap_or(-1)
}

struct AnimePanelButton;

impl ButtonHandler for AnimePanelButton {
    fn handle<'a>(
        &'a self,
        ctx: &'a serenity::all::Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(rest) = id.strip_prefix("anime2:") else {
                return;
            };
            if !rate_allowed(interaction.user.id.get()) {
                reject_rate_limit(ctx, interaction).await;
                return;
            }
            let (key, mut session) = load_panel_session(interaction);
            let settings = crate::state::state().anime.settings();
            let icon = panel_icon(ctx);
            let user_id = interaction.user.id.get().to_string();

            if rest.starts_with("v:") || rest.starts_with("p:") {
                let parts: Vec<&str> = id.split(':').collect();
                if parts.len() < 4 {
                    return;
                }
                let view_key = parts[2];
                let page = parts[3].parse::<i64>().unwrap_or(1).max(1);
                let base = session.view.clone();
                let tz = parse_tz(&settings.timezone);
                let date = if view_key == "week" {
                    Some(base.date.unwrap_or_else(|| today_in(tz)))
                } else {
                    None
                };
                let view = AnimeView {
                    key: view_key.to_string(),
                    date,
                    page,
                    format: base.format.clone(),
                    filter: base.filter.clone(),
                    season: base.season.clone(),
                    year: base.year,
                    sort: base.sort.clone(),
                    per_page: base.per_page,
                    search: base.search.clone(),
                };
                session.view = view.clone();
                session.updated_at = epoch_seconds();
                let force_public = id.contains(":pub:");
                render_panel_response(
                    ctx,
                    interaction,
                    &key,
                    &mut session,
                    &view,
                    force_public,
                    &icon,
                    false,
                )
                .await;
                return;
            }
            if rest == "noop" {
                component_defer(ctx, interaction).await;
                return;
            }
            if rest == "retry" {
                let view = session.view.clone();
                session.ephemeral = true;
                render_panel_response(
                    ctx,
                    interaction,
                    &key,
                    &mut session,
                    &view,
                    false,
                    &icon,
                    false,
                )
                .await;
                return;
            }
            if rest == "more" || rest == "filters" {
                let view = session.view.clone();
                session.ephemeral = true;
                store_panel_session(&key, session.clone());
                let panel = if rest == "more" {
                    build_more_panel(&view)
                } else {
                    build_filters_panel(&view, &settings)
                };
                if message_is_ephemeral(interaction) {
                    component_defer(ctx, interaction).await;
                } else {
                    component_defer_ephemeral(ctx, interaction).await;
                }
                component_update_panel(ctx, interaction, panel).await;
                return;
            }
            if rest == "back" || rest == "detailsback" {
                let view = session.view.clone();
                session.ephemeral = true;
                render_panel_response(
                    ctx,
                    interaction,
                    &key,
                    &mut session,
                    &view,
                    false,
                    &icon,
                    false,
                )
                .await;
                return;
            }
            if rest.starts_with("platforms:") {
                let media_id = long_part(id, 2);
                if media_id <= 0 {
                    return;
                }
                component_defer_ephemeral(ctx, interaction).await;
                match fetch_details(media_id).await {
                    Some(media) => {
                        let panel = build_platforms_panel(&media);
                        component_update_panel(ctx, interaction, panel).await;
                    }
                    None => {
                        let panel = anime_error_panel("Nie znaleziono anime.");
                        component_update_panel(ctx, interaction, panel).await;
                    }
                }
                return;
            }
            if rest.starts_with("watchremove:") {
                let media_id = long_part(id, 2);
                if media_id <= 0 {
                    return;
                }
                component_defer(ctx, interaction).await;
                let state = crate::state::state();
                state.anime.unwatch(&user_id, media_id);
                state.anime.save();
                send_details_panel(ctx, interaction, &user_id, media_id).await;
                return;
            }
            if rest.starts_with("watch:") {
                let parts: Vec<&str> = id.split(':').collect();
                if parts.len() < 4 {
                    return;
                }
                let Ok(media_id) = parts[2].parse::<i64>() else {
                    return;
                };
                let status = parts[3];
                if !WATCH_STATUSES.contains(&status) {
                    return;
                }
                component_defer(ctx, interaction).await;
                let Some(media) = fetch_details(media_id).await else {
                    let panel = anime_error_panel("Nie znaleziono anime.");
                    component_update_panel(ctx, interaction, panel).await;
                    return;
                };
                let state = crate::state::state();
                let mut entry = state.anime.watch(&user_id, media_id).unwrap_or_else(|| {
                    WatchEntry {
                        media_id,
                        ..WatchEntry::default()
                    }
                });
                entry.title = media.title.clone();
                entry.cover = media.cover.clone();
                entry.url = media.site_url.clone();
                entry.status = status.to_string();
                state.anime.save_watch(&user_id, entry);
                state.anime.save();
                let panel = build_details_panel(&media, &user_id);
                component_update_panel(ctx, interaction, panel).await;
                return;
            }
            if rest.starts_with("rate:") {
                let parts: Vec<&str> = id.split(':').collect();
                if parts.len() < 4 {
                    return;
                }
                let (Ok(media_id), Ok(score)) =
                    (parts[2].parse::<i64>(), parts[3].parse::<i32>())
                else {
                    return;
                };
                if !(1..=10).contains(&score) {
                    return;
                }
                component_defer(ctx, interaction).await;
                let state = crate::state::state();
                state.anime.rate(&user_id, media_id, score);
                state.anime.save();
                send_details_panel(ctx, interaction, &user_id, media_id).await;
                return;
            }
            if rest.starts_with("unrate:") {
                let media_id = long_part(id, 2);
                if media_id <= 0 {
                    return;
                }
                component_defer(ctx, interaction).await;
                let state = crate::state::state();
                state.anime.remove_rating(&user_id, media_id);
                state.anime.save();
                send_details_panel(ctx, interaction, &user_id, media_id).await;
                return;
            }
            if rest.starts_with("sub:") {
                let media_id = long_part(id, 2);
                if media_id <= 0 {
                    return;
                }
                component_defer_ephemeral(ctx, interaction).await;
                let Some(media) = fetch_details(media_id).await else {
                    let panel = anime_error_panel("Nie znaleziono anime.");
                    component_update_panel(ctx, interaction, panel).await;
                    return;
                };
                let state = crate::state::state();
                state
                    .anime
                    .ensure_subscription(&user_id, media_id, &media.title);
                state.anime.save();
                let panel = ui::success("Subskrypcja dodana").text(format!(
                    "Otrzymasz DM, gdy pojawi sie informacja o nowym odcinku **{}**.\n-# Wiadomosci DM sa dobrowolne. Mozesz zrezygnowac w panelu szczegolow.",
                    short_title(&media.title, 80)
                ));
                component_update_panel(ctx, interaction, panel).await;
                return;
            }
            if rest.starts_with("notify:") {
                let parts: Vec<&str> = id.split(':').collect();
                if parts.len() < 4 {
                    return;
                }
                let Ok(media_id) = parts[2].parse::<i64>() else {
                    return;
                };
                let before = parts[3] == "before";
                component_defer(ctx, interaction).await;
                let state = crate::state::state();
                let existing = state.anime.subscription(&user_id, media_id);
                let media = if existing.is_none() {
                    match fetch_details(media_id).await {
                        Some(media) => {
                            state
                                .anime
                                .ensure_subscription(&user_id, media_id, &media.title);
                            Some(media)
                        }
                        None => {
                            let panel = anime_error_panel("Nie znaleziono anime.");
                            component_update_panel(ctx, interaction, panel).await;
                            return;
                        }
                    }
                } else {
                    None
                };
                state.anime.write(|data| {
                    if let Some(subscription) = data
                        .subscriptions
                        .get_mut(&user_id)
                        .and_then(|map| map.get_mut(&media_id.to_string()))
                    {
                        if before {
                            subscription.before = !subscription.before;
                        } else {
                            subscription.after = !subscription.after;
                        }
                    }
                });
                state.anime.save();
                if let Some(media) = media {
                    let panel = build_details_panel(&media, &user_id);
                    component_update_panel(ctx, interaction, panel).await;
                } else {
                    send_details_panel(ctx, interaction, &user_id, media_id).await;
                }
                return;
            }
            if rest.starts_with("unsub:") {
                let media_id = long_part(id, 2);
                if media_id <= 0 {
                    return;
                }
                component_defer_ephemeral(ctx, interaction).await;
                let state = crate::state::state();
                state.anime.unsubscribe(&user_id, media_id);
                state.anime.save();
                let panel = ui::success("Subskrypcja anulowana")
                    .text("Nie bedziemy juz wysylac powiadomien o tym anime.");
                component_update_panel(ctx, interaction, panel).await;
                return;
            }
            component_defer(ctx, interaction).await;
        })
    }
}

inventory::submit! {
    ButtonRegistration { key: "anime2:", create: || Box::new(AnimePanelButton) }
}

struct AnimePanelSelect;

impl SelectHandler for AnimePanelSelect {
    fn handle<'a>(
        &'a self,
        ctx: &'a serenity::all::Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            if !id.starts_with("anime2:") {
                return;
            }
            if !rate_allowed(interaction.user.id.get()) {
                reject_rate_limit(ctx, interaction).await;
                return;
            }
            let value = match &interaction.data.kind {
                ComponentInteractionDataKind::StringSelect { values } => {
                    values.iter().next().cloned().unwrap_or_default()
                }
                _ => return,
            };
            let (key, mut session) = load_panel_session(interaction);
            let settings = crate::state::state().anime.settings();
            let icon = panel_icon(ctx);
            let user_id = interaction.user.id.get().to_string();

            if id == "anime2:pick" {
                let Ok(media_id) = value.parse::<i64>() else {
                    return;
                };
                session.media_id = media_id;
                session.ephemeral = true;
                session.updated_at = epoch_seconds();
                store_panel_session(&key, session);
                component_defer_ephemeral(ctx, interaction).await;
                send_details_panel(ctx, interaction, &user_id, media_id).await;
                return;
            }
            if id.starts_with("anime2:watch:") {
                if !WATCH_STATUSES.contains(&value.as_str()) {
                    return;
                }
                let media_id = long_part(id, 2);
                if media_id <= 0 {
                    return;
                }
                component_defer(ctx, interaction).await;
                let Some(media) = fetch_details(media_id).await else {
                    let panel = anime_error_panel("Nie znaleziono anime.");
                    component_update_panel(ctx, interaction, panel).await;
                    return;
                };
                let state = crate::state::state();
                let mut entry = state.anime.watch(&user_id, media_id).unwrap_or_else(|| {
                    WatchEntry {
                        media_id,
                        ..WatchEntry::default()
                    }
                });
                entry.title = media.title.clone();
                entry.cover = media.cover.clone();
                entry.url = media.site_url.clone();
                entry.status = value;
                state.anime.save_watch(&user_id, entry);
                state.anime.save();
                send_details_panel(ctx, interaction, &user_id, media_id).await;
                return;
            }
            if id.starts_with("anime2:rate:") {
                let media_id = long_part(id, 2);
                let Ok(score) = value.parse::<i32>() else {
                    return;
                };
                if media_id <= 0 || !(1..=10).contains(&score) {
                    return;
                }
                component_defer(ctx, interaction).await;
                let state = crate::state::state();
                state.anime.rate(&user_id, media_id, score);
                state.anime.save();
                send_details_panel(ctx, interaction, &user_id, media_id).await;
                return;
            }
            if id == "anime2:view" {
                if !view_labels_contains(&value) {
                    return;
                }
                let base = session.view.clone();
                let tz = parse_tz(&settings.timezone);
                let date = if value == "week" {
                    Some(base.date.unwrap_or_else(|| today_in(tz)))
                } else {
                    None
                };
                let view = AnimeView {
                    key: value,
                    date,
                    page: 1,
                    format: base.format,
                    filter: base.filter,
                    season: base.season,
                    year: base.year,
                    sort: base.sort,
                    per_page: base.per_page,
                    search: None,
                };
                session.view = view.clone();
                render_panel_response(
                    ctx,
                    interaction,
                    &key,
                    &mut session,
                    &view,
                    false,
                    &icon,
                    true,
                )
                .await;
                return;
            }
            if id == "anime2:filter" {
                let mut view = session.view.clone();
                let mut format = view.format.clone();
                let mut filter = view.filter.clone();
                if let Some(value) = value.strip_prefix("format:") {
                    format = Some(value.to_string());
                    filter = None;
                } else if value.starts_with("genre:") {
                    filter = Some(value.clone());
                    format = None;
                } else if let Some(value) = value.strip_prefix("filter:") {
                    filter = Some(value.to_string());
                    format = None;
                }
                if filter.as_deref() == Some("all") {
                    filter = None;
                }
                view.format = format;
                view.filter = filter;
                view.page = 1;
                session.view = view.clone();
                render_panel_response(
                    ctx,
                    interaction,
                    &key,
                    &mut session,
                    &view,
                    false,
                    &icon,
                    true,
                )
                .await;
                return;
            }
            if id == "anime2:day" {
                let Ok(date) = NaiveDate::parse_from_str(&value, "%Y-%m-%d") else {
                    return;
                };
                let mut view = session.view.clone();
                view.key = "week".to_string();
                view.date = Some(date);
                view.page = 1;
                session.view = view.clone();
                render_panel_response(
                    ctx,
                    interaction,
                    &key,
                    &mut session,
                    &view,
                    false,
                    &icon,
                    true,
                )
                .await;
                return;
            }
            if id == "anime2:season" {
                let parts: Vec<&str> = value.split(':').collect();
                if parts.len() != 2 {
                    return;
                }
                let Ok(year) = parts[1].parse::<i64>() else {
                    return;
                };
                let mut view = session.view.clone();
                let target_key = if view.key == "nextseason" {
                    "nextseason"
                } else {
                    "season"
                };
                view.key = target_key.to_string();
                view.page = 1;
                view.season = Some(parts[0].to_string());
                view.year = year;
                session.view = view.clone();
                render_panel_response(
                    ctx,
                    interaction,
                    &key,
                    &mut session,
                    &view,
                    false,
                    &icon,
                    true,
                )
                .await;
                return;
            }
            if id == "anime2:sort" {
                let mut view = session.view.clone();
                let target_key = if view.key == "nextseason" {
                    "nextseason"
                } else {
                    "season"
                };
                view.key = target_key.to_string();
                view.page = 1;
                view.sort = value;
                session.view = view.clone();
                render_panel_response(
                    ctx,
                    interaction,
                    &key,
                    &mut session,
                    &view,
                    false,
                    &icon,
                    true,
                )
                .await;
                return;
            }
            component_defer(ctx, interaction).await;
        })
    }
}

inventory::submit! {
    SelectRegistration { key: "anime2:", create: || Box::new(AnimePanelSelect) }
}

struct AnimeLegacyPanelButton;

impl ButtonHandler for AnimeLegacyPanelButton {
    fn handle<'a>(
        &'a self,
        ctx: &'a serenity::all::Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(legacy) = id.strip_prefix("anime_panel:") else {
                return;
            };
            let key = match legacy {
                "popular" => "popular",
                "trending" => "trending",
                _ => "today",
            };
            let settings = crate::state::state().anime.settings();
            let tz = parse_tz(&settings.timezone);
            let view = AnimeView::schedule(
                key,
                Some(today_in(tz)),
                settings.per_page as i64,
            );
            component_defer_ephemeral(ctx, interaction).await;
            let icon = panel_icon(ctx);
            match build_anime_panel(&view, &icon).await {
                Ok((panel, _, _)) => component_update_panel(ctx, interaction, panel).await,
                Err(_) => {
                    let panel = ui::error("Nie udalo sie pobrac danych")
                        .text("Sprobuj ponownie za chwile.");
                    component_update_panel(ctx, interaction, panel).await;
                }
            }
        })
    }
}

inventory::submit! {
    ButtonRegistration { key: "anime_panel:", create: || Box::new(AnimeLegacyPanelButton) }
}

// ============================================================================
// Slash command registrations
// ============================================================================

fn build_anime_command_definition() -> CreateCommand<'static> {
    let season_option = CreateCommandOption::new(
        CommandOptionType::String,
        "sezon",
        "Wybierz sezon anime (domyślnie bieżący)",
    )
    .add_string_choice("Zima", "WINTER")
    .add_string_choice("Wiosna", "SPRING")
    .add_string_choice("Lato", "SUMMER")
    .add_string_choice("Jesień", "FALL");
    let year_option = CreateCommandOption::new(
        CommandOptionType::Integer,
        "rok",
        "Rok sezonu (domyślnie bieżący)",
    );

    CreateCommand::new("anime")
        .description("Centrum anime: harmonogram, wyszukiwanie, popularne serie i quizy")
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "panel",
            "Otwórz centrum anime z harmonogramem i popularnymi seriami",
        ))
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "premiery",
                "Sprawdź premiery anime na wybrany dzień",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "dzien",
                    "Wybierz dzień: dzisiaj, jutro, wczoraj lub najbliższe 7 dni",
                )
                .add_string_choice("Dzisiaj", "dzisiaj")
                .add_string_choice("Jutro", "jutro")
                .add_string_choice("Wczoraj", "wczoraj")
                .add_string_choice("Najbliższe 7 dni", "tydzien"),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "szukaj",
                "Wyszukaj anime w bazie AniList",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "fraza",
                    "Tytuł anime do wyszukania",
                )
                .required(true)
                .set_autocomplete(true),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "popularne",
                "Wyświetl najpopularniejsze lub najwyżej oceniane anime",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "sortowanie",
                    "Sposób sortowania wyników",
                )
                .add_string_choice("Najpopularniejsze", "najpopularniejsze")
                .add_string_choice("Obecnie na czasie", "trending")
                .add_string_choice("Najwyżej oceniane", "oceny"),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "sezon",
                "Pokaż obrazkowy wykres anime wybranego sezonu",
            )
            .add_sub_option(season_option)
            .add_sub_option(year_option),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "obserwowane",
                "Zarządzaj prywatną listą obserwowanych anime",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "akcja",
                    "Wybierz operację na liście obserwowanych",
                )
                .add_string_choice("Pokaż listę", "lista")
                .add_string_choice("Dodaj anime", "dodaj")
                .add_string_choice("Usuń anime", "usun")
                .add_string_choice("Zmień status", "status")
                .add_string_choice("Ustaw odcinek", "postep"),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "tytul",
                    "Tytuł anime (wybierz z podpowiedzi)",
                )
                .set_autocomplete(true),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "status",
                    "Status oglądania anime",
                )
                .add_string_choice("Planuję obejrzeć", "PLANNING")
                .add_string_choice("Oglądam", "WATCHING")
                .add_string_choice("Ukończone", "COMPLETED")
                .add_string_choice("Wstrzymane", "PAUSED")
                .add_string_choice("Porzucone", "DROPPED"),
            )
            .add_sub_option(CreateCommandOption::new(
                CommandOptionType::Integer,
                "odcinek",
                "Aktualny odcinek anime",
            )),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "polec",
                "Otrzymaj losową propozycję anime",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "gatunek",
                    "Opcjonalny gatunek anime",
                )
                .add_string_choice("Akcja", "Action")
                .add_string_choice("Przygoda", "Adventure")
                .add_string_choice("Komedia", "Comedy")
                .add_string_choice("Dramat", "Drama")
                .add_string_choice("Fantasy", "Fantasy")
                .add_string_choice("Horror", "Horror")
                .add_string_choice("Mecha", "Mecha")
                .add_string_choice("Tajemnica", "Mystery")
                .add_string_choice("Romans", "Romance")
                .add_string_choice("Sci-Fi", "Sci-Fi")
                .add_string_choice("Slice of Life", "Slice of Life")
                .add_string_choice("Sport", "Sports")
                .add_string_choice("Nadprzyrodzone", "Supernatural")
                .add_string_choice("Thriller", "Thriller"),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "quiz",
                "Rozpocznij quiz anime: odgadnij tytuł po emoji lub opening",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "tryb",
                    "Wybierz tryb quizu",
                )
                .add_string_choice("Zgadywanie po emoji", "emoji")
                .add_string_choice("Zgadywanie po openingu", "opening"),
            ),
        )
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "quiztop",
            "Pokaż ranking uczestników quizów anime",
        ))
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "subskrypcje",
            "Pokaż swoje subskrypcje odcinków anime",
        ))
}

#[allow(dead_code)]
fn build_watchlist_definition() -> CreateCommand<'static> {
    CreateCommand::new("watchlist")
        .description("Prywatna watchlista anime")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "akcja",
                "Co zrobic z watchlista",
            )
            .add_string_choice("Pokaz liste", "lista")
            .add_string_choice("Dodaj anime", "dodaj")
            .add_string_choice("Usun anime", "usun")
            .add_string_choice("Zmien status", "status")
            .add_string_choice("Ustaw odcinek", "postep"),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "tytul",
                "Anime (wybierz z podpowiedzi)",
            )
            .set_autocomplete(true),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "status",
                "Status ogladania",
            )
            .add_string_choice("Planuje obejrzec", "PLANNING")
            .add_string_choice("Ogladam", "WATCHING")
            .add_string_choice("Ukonczone", "COMPLETED")
            .add_string_choice("Wstrzymane", "PAUSED")
            .add_string_choice("Porzucone", "DROPPED"),
        )
        .add_option(CreateCommandOption::new(
            CommandOptionType::Integer,
            "odcinek",
            "Aktualny odcinek",
        ))
}

#[allow(dead_code)]
fn build_topanime_definition() -> CreateCommand<'static> {
    CreateCommand::new("topanime")
        .description("Top 50 najpopularniejszych anime (AniList)")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "sortowanie",
                "Jak sortować listę",
            )
            .add_string_choice("Najpopularniejsze (domyślnie)", "POPULARITY_DESC")
            .add_string_choice("Trending (obecnie na czasie)", "TRENDING_DESC")
            .add_string_choice("Najwyżej oceniane", "SCORE_DESC"),
        )
}

#[allow(dead_code)]
fn build_polec_definition() -> CreateCommand<'static> {
    CreateCommand::new("polec")
        .description("Losowa propozycja anime")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "gatunek",
                "Opcjonalny gatunek",
            )
            .add_string_choice("Akcja", "Action")
            .add_string_choice("Przygoda", "Adventure")
            .add_string_choice("Komedia", "Comedy")
            .add_string_choice("Dramat", "Drama")
            .add_string_choice("Fantasy", "Fantasy")
            .add_string_choice("Horror", "Horror")
            .add_string_choice("Mecha", "Mecha")
            .add_string_choice("Tajemnica", "Mystery")
            .add_string_choice("Romans", "Romance")
            .add_string_choice("Sci-Fi", "Sci-Fi")
            .add_string_choice("Slice of Life", "Slice of Life")
            .add_string_choice("Sport", "Sports")
            .add_string_choice("Nadprzyrodzone", "Supernatural")
            .add_string_choice("Thriller", "Thriller"),
        )
}

#[allow(dead_code)]
fn build_sezon_definition() -> CreateCommand<'static> {
    CreateCommand::new("sezon")
        .description("Obrazkowy czart anime wybranego sezonu")
        .add_option(CreateCommandOption::new(
            CommandOptionType::Integer,
            "rok",
            "Rok (domyślnie bieżący)",
        ))
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "sezon",
                "Który sezon",
            )
            .add_string_choice("Wiosna", "SPRING")
            .add_string_choice("Lato", "SUMMER")
            .add_string_choice("Jesień", "FALL")
            .add_string_choice("Zima", "WINTER"),
        )
}

struct AnimeCommand;

impl SlashCommand for AnimeCommand {
    fn build(&self) -> CreateCommand<'static> {
        build_anime_command_definition()
    }

    fn run<'a>(
        &'a self,
        ctx: &'a serenity::all::Context,
        command: &'a CommandInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move { handle_anime(ctx, command).await })
    }
}

#[allow(dead_code)]
struct WatchlistCommand;
#[allow(dead_code)]
struct TopAnimeCommand;
#[allow(dead_code)]
struct PolecCommand;

#[derive(Clone, Debug)]
struct SeasonChartItem {
    title: String,
    #[allow(dead_code)]
    url: String,
    cover: String,
    score: i64,
}

async fn fetch_season_chart(season: &str, year: i64) -> Option<Vec<SeasonChartItem>> {
    let data = anilist::query(
        SEASON_CHART_QUERY,
        json!({ "season": season, "year": year }),
        ttl_media(),
    )
    .await?;
    let page = data.get("Page")?;
    let Some(media) = page.get("media").and_then(Value::as_array) else {
        return Some(Vec::new());
    };
    let mut items = Vec::new();
    for element in media {
        if items.len() >= 10 {
            break;
        }
        let title = element.get("title").and_then(|title| {
            ["english", "romaji"].iter().find_map(|key| {
                title
                    .get(*key)
                    .and_then(Value::as_str)
                    .filter(|value| !value.trim().is_empty())
                    .map(str::to_string)
            })
        });
        let Some(title) = title else {
            continue;
        };
        let cover = element.get("coverImage").and_then(|cover| {
            ["extraLarge", "large"].iter().find_map(|key| {
                cover
                    .get(*key)
                    .and_then(Value::as_str)
                    .filter(|value| !value.trim().is_empty())
                    .map(str::to_string)
            })
        });
        let Some(cover) = cover else {
            continue;
        };
        let id = ji64(element, "id", 0);
        let raw_url = jstr(element, "siteUrl");
        let url = if safe_url(&raw_url) {
            raw_url
        } else {
            format!("https://anilist.co/anime/{id}")
        };
        let score = element
            .get("averageScore")
            .and_then(Value::as_i64)
            .unwrap_or(-1);
        items.push(SeasonChartItem {
            title,
            url,
            cover,
            score,
        });
    }
    Some(items)
}

fn season_of_chart(date: NaiveDate) -> &'static str {
    match date.month() {
        1 | 2 => "WINTER",
        3..=5 => "SPRING",
        6..=8 => "SUMMER",
        _ => "FALL",
    }
}

fn season_label_pl(season: &str) -> &'static str {
    match season {
        "WINTER" => "Zima",
        "SPRING" => "Wiosna",
        "SUMMER" => "Lato",
        _ => "Jesień",
    }
}

fn anilist_season_url(season: &str, year: i64) -> String {
    format!(
        "https://anilist.co/search/anime?season={season}&seasonYear={year}&sort=POPULARITY_DESC"
    )
}

fn render_season_chart(
    items: &[SeasonChartItem],
    season_label: &str,
    year: i64,
    covers: &[Option<std::sync::Arc<RgbaImage>>],
) -> Vec<u8> {
    let simple: Vec<(String, i32)> = items
        .iter()
        .map(|item| (item.title.clone(), item.score as i32))
        .collect();
    crate::ui::card::render_season_chart(&simple, season_label, year, covers)
}

async fn handle_sezon(ctx: &serenity::all::Context, command: &CommandInteraction) {
    let tz = chrono_tz::Europe::Warsaw;
    let today = Utc::now().with_timezone(&tz).date_naive();
    let season = string_option(command, "sezon")
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| season_of_chart(today).to_string());
    let year = match integer_option(command, "rok") {
        Some(year) => year.clamp(1990, today.year() as i64 + 1),
        None => today.year() as i64,
    };
    defer(ctx, command, false).await;
    match fetch_season_chart(&season, year).await {
        None => {
            let panel = ui::error("Błąd").text("Nie udało się pobrać danych z AniList.");
            edit_panel(ctx, command, panel).await;
        }
        Some(items) if items.is_empty() => {
            let panel = ui::warn("Brak danych")
                .text("Nie znalazłem anime dla tego sezonu. Spróbuj innego roku.");
            edit_panel(ctx, command, panel).await;
        }
        Some(items) => {
            let covers: Vec<Option<std::sync::Arc<RgbaImage>>> = futures::future::join_all(
                items
                    .iter()
                    .map(|item| crate::utils::images::load(&item.cover)),
            )
            .await;
            let item_count = items.len();
            let label = season_label_pl(&season).to_string();
            let rendered = crate::utils::runtime::render(move || {
                render_season_chart(&items, &label, year, &covers)
            })
            .await;
            let panel = match rendered {
                Some(png) => ui::brand("Sezon anime")
                    .gallery_bytes("sezon.png", png)
                    .field(
                        "`??`?Sezon",
                        format!("**{} {}**", season_label_pl(&season), year),
                    )
                    .small(format!(
                        "Top {item_count} najpopularniejszych anime sezonu · dane z AniList"
                    ))
                    .row(CreateActionRow::buttons(vec![
                        CreateButton::new_link(anilist_season_url(&season, year))
                            .label("?? AniList"),
                    ]))
                    .footer(),
                None => ui::error("Nie udalo sie wygenerowac grafiki")
                    .text("Zbyt wiele renderow w kolejce - sprobuj ponownie za chwile.")
                    .footer(),
            };
            edit_panel(ctx, command, panel).await;
        }
    }
}

#[allow(dead_code)]
struct SezonCommand;
#[allow(dead_code)]
struct EmojiCommand;
#[allow(dead_code)]
struct OpeningCommand;
#[allow(dead_code)]
struct QuizTopCommand;

inventory::submit! {
    CommandRegistration { create: || Box::new(AnimeCommand) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(AnimeAdminCommand) }
}
inventory::submit! {
    ButtonRegistration { key: ANIME_ADMIN_PREFIX, create: || Box::new(AnimeAdminButton) }
}
