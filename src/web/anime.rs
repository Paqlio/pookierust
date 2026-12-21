use std::collections::{HashMap, HashSet};
use std::time::Instant;

use axum::body::Bytes;
use axum::http::{Method, StatusCode};
use axum::response::Response;
use chrono::{Datelike, Duration as ChronoDuration, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use serde_json::{json, Map, Value};

use crate::state::state;
use crate::storage::anime::{
    epoch_seconds, AnimeSettings, Publication, Recommendation, RecommendationSettings,
};
use crate::utils::anilist;

use super::common::{
    bool_of, clamp_i32, clamp_i64, error, has, i32_of, i64_of, ok, q_int, str_of,
};
use super::security;
use super::server::GuildContext;

// ============================================================================
// AniList queries (mirror of AnimeService)
// ============================================================================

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
      }
    }
  }
}
"#;

const MEDIA_QUERY: &str = r#"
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
    }
  }
}
"#;

const DETAILS_QUERY: &str = r#"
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

fn ttl_schedule(settings: &AnimeSettings) -> u64 {
    settings.cache_schedule_seconds.max(30) as u64
}

fn ttl_week(settings: &AnimeSettings) -> u64 {
    settings.cache_week_seconds.max(30) as u64
}

fn ttl_list(settings: &AnimeSettings) -> u64 {
    settings.cache_list_seconds.max(30) as u64
}

fn ttl_media(settings: &AnimeSettings) -> u64 {
    settings.cache_media_seconds.max(30) as u64
}

// ============================================================================
// Models / parsing
// ============================================================================

#[derive(Clone, Debug, Default)]
struct StreamLink {
    site: String,
    url: String,
    kind: String,
}

#[derive(Clone, Debug, Default)]
struct Trailer {
    site: String,
    id: String,
    thumbnail: String,
    url: String,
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
    trending: i64,
    episodes: i64,
    duration: i64,
    format: String,
    status: String,
    season: String,
    season_year: i64,
    studios: Vec<String>,
    site_url: String,
    adult: bool,
    links: Vec<StreamLink>,
    next_airing: Option<(i64, i64)>,
    trailer: Option<Trailer>,
}

#[derive(Clone, Debug, Default)]
struct MediaPage {
    items: Vec<Media>,
    page: i64,
    last_page: i64,
    has_next: bool,
    total: i64,
}

#[derive(Clone, Debug, Default)]
struct Airing {
    airing_id: i64,
    airing_at: i64,
    episode: i64,
    platform: String,
    media: Media,
}

#[derive(Clone, Debug)]
struct DayData {
    all: Vec<Airing>,
    filtered: Vec<Airing>,
    aired: i64,
    upcoming: i64,
    next: Option<Airing>,
}

#[derive(Clone, Debug)]
struct DaySchedule {
    date: NaiveDate,
    items: Vec<Airing>,
    total: i64,
    all_total: i64,
    aired: i64,
    upcoming: i64,
    next: Option<Airing>,
    page: i64,
    per_page: i64,
    last_page: i64,
}

#[derive(Clone, Debug)]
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
    status: String,
    season: String,
    year: i64,
}

#[derive(Clone, Debug)]
struct Preview {
    view: String,
    title: String,
    subtitle: String,
    stats: String,
    note: String,
    items: Vec<PreviewItem>,
    page: i64,
    last_page: i64,
    total: i64,
}

fn value_string(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

fn value_i64(value: &Value, key: &str, fallback: i64) -> i64 {
    match value.get(key) {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_u64().map(|v| v as i64))
            .or_else(|| number.as_f64().map(|v| v as i64))
            .unwrap_or(fallback),
        Some(Value::String(text)) => text.trim().parse::<i64>().ok().unwrap_or(fallback),
        _ => fallback,
    }
}

fn value_bool(value: &Value, key: &str, fallback: bool) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(fallback)
}

fn first_non_blank(values: &[&str]) -> Option<String> {
    for value in values {
        if !value.trim().is_empty() {
            return Some((*value).to_string());
        }
    }
    None
}

fn safe_url(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    match reqwest::Url::parse(trimmed) {
        Ok(url) => {
            matches!(url.scheme(), "http" | "https") && url.host_str().is_some()
        }
        Err(_) => false,
    }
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
            && close + 1 < chars.len()
            && chars[close + 1] == '('
            && let Some(end) = (close + 2..chars.len()).find(|&j| chars[j] == ')')
        {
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

fn parse_media(value: &Value) -> Option<Media> {
    if !value.is_object() {
        return None;
    }
    let title_obj = value.get("title");
    let english = title_obj.map(|t| value_string(t, "english")).unwrap_or_default();
    let romaji = title_obj.map(|t| value_string(t, "romaji")).unwrap_or_default();
    let native = title_obj.map(|t| value_string(t, "native")).unwrap_or_default();
    let title = first_non_blank(&[english.as_str(), romaji.as_str(), native.as_str()])?;

    let mut cover = String::new();
    if let Some(image) = value.get("coverImage").filter(|v| v.is_object()) {
        let extra = value_string(image, "extraLarge");
        let large = value_string(image, "large");
        if let Some(found) = first_non_blank(&[extra.as_str(), large.as_str()])
            && safe_url(&found)
        {
            cover = found;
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
                .collect::<Vec<_>>()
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
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let mut links = Vec::new();
    if let Some(array) = value.get("externalLinks").and_then(Value::as_array) {
        for element in array {
            if !element.is_object() {
                continue;
            }
            let url = value_string(element, "url");
            if !safe_url(&url) {
                continue;
            }
            let site = {
                let site = value_string(element, "site");
                let name = value_string(element, "name");
                first_non_blank(&[site.as_str(), name.as_str()]).unwrap_or_default()
            };
            links.push(StreamLink {
                site,
                url,
                kind: value_string(element, "type"),
            });
        }
    }

    let next_airing = value
        .get("nextAiringEpisode")
        .filter(|v| v.is_object())
        .and_then(|next| {
            let airing_at = value_i64(next, "airingAt", 0);
            (airing_at > 0).then(|| (airing_at, value_i64(next, "episode", 0)))
        });

    let id = value_i64(value, "id", 0);
    let raw_site = value_string(value, "siteUrl");
    let site_url = if safe_url(&raw_site) {
        raw_site
    } else {
        format!("https://anilist.co/anime/{id}")
    };
    let raw_banner = value_string(value, "bannerImage");
    let banner = if safe_url(&raw_banner) {
        raw_banner
    } else {
        String::new()
    };
    let trailer = value.get("trailer").filter(|v| v.is_object()).and_then(|t| {
        let site = value_string(t, "site");
        let trailer_id = value_string(t, "id");
        let url = if site.eq_ignore_ascii_case("YouTube") && !trailer_id.trim().is_empty() {
            format!("https://www.youtube.com/watch?v={trailer_id}")
        } else {
            String::new()
        };
        safe_url(&url).then(|| Trailer {
            site,
            id: trailer_id,
            thumbnail: value_string(t, "thumbnail"),
            url,
        })
    });

    Some(Media {
        id,
        title: sanitize_title(&title),
        romaji: sanitize_title(&romaji),
        native: sanitize_title(&native),
        cover,
        banner,
        description: sanitize_description(&value_string(value, "description")),
        genres,
        average_score: value_i64(value, "averageScore", 0),
        popularity: value_i64(value, "popularity", 0),
        trending: value_i64(value, "trending", 0),
        episodes: value_i64(value, "episodes", 0),
        duration: value_i64(value, "duration", 0),
        format: value_string(value, "format"),
        status: value_string(value, "status"),
        season: value_string(value, "season"),
        season_year: value_i64(value, "seasonYear", 0),
        studios,
        site_url,
        adult: value_bool(value, "isAdult", false),
        links,
        next_airing,
        trailer,
    })
}

fn media_json(media: &Media) -> Value {
    let links: Vec<Value> = media
        .links
        .iter()
        .map(|link| {
            json!({
                "site": link.site,
                "url": link.url,
                "type": link.kind,
            })
        })
        .collect();
    let next_airing = match media.next_airing {
        Some((airing_at, episode)) => json!({ "airingAt": airing_at, "episode": episode }),
        None => Value::Null,
    };
    let trailer = match &media.trailer {
        Some(trailer) => json!({
            "site": trailer.site,
            "id": trailer.id,
            "thumbnail": trailer.thumbnail,
            "url": trailer.url,
        }),
        None => Value::Null,
    };
    json!({
        "id": media.id,
        "title": media.title,
        "romaji": media.romaji,
        "nativeTitle": media.native,
        "cover": media.cover,
        "banner": media.banner,
        "description": media.description,
        "genres": media.genres,
        "averageScore": media.average_score,
        "popularity": media.popularity,
        "trending": media.trending,
        "episodes": media.episodes,
        "duration": media.duration,
        "format": media.format,
        "status": media.status,
        "season": media.season,
        "seasonYear": media.season_year,
        "studios": media.studios,
        "siteUrl": media.site_url,
        "adult": media.adult,
        "links": links,
        "nextAiring": next_airing,
        "trailer": trailer,
    })
}

fn media_page_json(page: &MediaPage) -> Value {
    json!({
        "page": page.page,
        "lastPage": page.last_page,
        "total": page.total,
        "hasNext": page.has_next,
        "items": page.items.iter().map(media_json).collect::<Vec<_>>(),
    })
}

fn airing_json(airing: &Airing) -> Value {
    json!({
        "airingId": airing.airing_id,
        "airingAt": airing.airing_at,
        "episode": airing.episode,
        "platform": airing.platform,
        "media": media_json(&airing.media),
    })
}

fn publication_json(publication: &Publication) -> Value {
    json!({
        "id": publication.id,
        "guildId": publication.guild_id,
        "channelId": publication.channel_id,
        "messageId": publication.message_id,
        "scheduleDate": publication.schedule_date,
        "publishedAt": publication.published_at,
        "updatedAt": publication.updated_at,
        "status": publication.status,
        "count": publication.count,
        "error": publication.error,
        "updated": publication.updated,
    })
}

fn recommendation_json(recommendation: &Recommendation) -> Value {
    json!({
        "date": recommendation.date,
        "mediaId": recommendation.media_id,
        "title": recommendation.title,
        "cover": recommendation.cover,
        "manual": recommendation.manual,
        "createdAt": recommendation.created_at,
    })
}

fn recommendation_settings_json(settings: &RecommendationSettings) -> Value {
    json!({
        "minScore": settings.min_score,
        "minPopularity": settings.min_popularity,
        "maxPopularity": settings.max_popularity,
        "genres": settings.genres,
        "excludedGenres": settings.excluded_genres,
        "format": settings.format,
        "status": settings.status,
        "yearFrom": settings.year_from,
        "yearTo": settings.year_to,
        "blockDays": settings.block_days,
    })
}

fn preview_item_json(item: &PreviewItem) -> Value {
    json!({
        "id": item.id,
        "title": item.title,
        "genres": item.genres,
        "airingAt": item.airing_at,
        "episode": item.episode,
        "platform": item.platform,
        "url": item.url,
        "cover": item.cover,
        "score": item.score,
        "format": item.format,
        "episodes": item.episodes,
        "status": item.status,
        "season": item.season,
        "year": item.year,
    })
}

fn preview_json(preview: &Preview) -> Value {
    json!({
        "view": preview.view,
        "title": preview.title,
        "subtitle": preview.subtitle,
        "stats": preview.stats,
        "note": preview.note,
        "footer": preview_footer(preview),
        "page": preview.page,
        "lastPage": preview.last_page,
        "total": preview.total,
        "empty": preview.items.is_empty(),
        "items": preview.items.iter().map(preview_item_json).collect::<Vec<_>>(),
    })
}

fn preview_footer(preview: &Preview) -> String {
    format!(
        "Dane: AniList \u{2022} Pookie-chan  \u{2022}  Strona {}/{}  \u{2022}  {} wynikow",
        preview.page, preview.last_page, preview.total
    )
}

// ============================================================================
// AniList service
// ============================================================================

async fn anilist_data(query: &str, variables: Value, ttl: u64) -> Result<Value, String> {
    match anilist::query(query, variables, ttl).await {
        Some(value) => Ok(value),
        None => {
            let status = anilist::status();
            let reason = status
                .get("lastError")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let reason: String = reason.chars().take(299).collect();
            if reason.is_empty() {
                Err("AniList nie odpowiedzial poprawnie.".to_string())
            } else {
                Err(format!("AniList: {reason}"))
            }
        }
    }
}

fn streaming_platform(media: &Media) -> String {
    for link in &media.links {
        if link.kind.eq_ignore_ascii_case("STREAMING") {
            return link.site.clone();
        }
    }
    String::new()
}

fn streaming_names(media: &Media) -> String {
    let mut names: Vec<String> = Vec::new();
    for link in &media.links {
        if link.kind.eq_ignore_ascii_case("STREAMING")
            && !link.site.trim().is_empty()
            && !names.contains(&link.site)
        {
            names.push(link.site.clone());
        }
    }
    if names.is_empty() {
        "brak danych".to_string()
    } else {
        names.join(", ")
    }
}

struct SchedulePage {
    items: Vec<Airing>,
    last_page: i64,
}

async fn fetch_schedules(
    from: i64,
    to: i64,
    page: i64,
    per_page: i64,
    ttl: u64,
) -> Result<SchedulePage, String> {
    let variables = json!({
        "from": from,
        "to": to,
        "page": page,
        "perPage": per_page,
    });
    let data = anilist_data(SCHEDULE_QUERY, variables, ttl).await?;
    let Some(root) = data.get("Page").filter(|value| value.is_object()) else {
        return Err("AniList nie zwrocil harmonogramu.".to_string());
    };
    let mut items = Vec::new();
    if let Some(array) = root.get("airingSchedules").and_then(Value::as_array) {
        for element in array {
            if !element.is_object() {
                continue;
            }
            let Some(media) = element.get("media").and_then(parse_media) else {
                continue;
            };
            if media.adult {
                continue;
            }
            let airing_at = value_i64(element, "airingAt", 0);
            if airing_at <= 0 {
                continue;
            }
            let episode = value_i64(element, "episode", -1);
            let platform = streaming_platform(&media);
            items.push(Airing {
                airing_id: value_i64(element, "id", 0),
                airing_at,
                episode,
                platform,
                media,
            });
        }
    }
    items.sort_by_key(|item| item.airing_at);
    let info = root.get("pageInfo").filter(|value| value.is_object());
    let current_page = info
        .map(|value| value_i64(value, "currentPage", page))
        .unwrap_or(page);
    let last_page = info
        .map(|value| value_i64(value, "lastPage", 1))
        .unwrap_or(1)
        .max(1);
    let has_next = info
        .map(|value| value_bool(value, "hasNextPage", current_page < last_page))
        .unwrap_or(current_page < last_page);
    let _ = has_next;
    Ok(SchedulePage { items, last_page })
}

async fn fetch_range(from: i64, to: i64, ttl: u64) -> Result<Vec<Airing>, String> {
    let mut all = Vec::new();
    let mut page = 1i64;
    loop {
        let result = fetch_schedules(from, to, page, 50, ttl).await?;
        let last = result.last_page;
        all.extend(result.items);
        page += 1;
        if page > last.min(6) {
            break;
        }
    }
    all.sort_by_key(|item| item.airing_at);
    Ok(all)
}

fn start_epoch(date: NaiveDate, tz: Tz) -> i64 {
    date.and_hms_opt(0, 0, 0)
        .and_then(|naive| tz.from_local_datetime(&naive).earliest())
        .map(|dt| dt.timestamp())
        .unwrap_or_else(|| {
            date.and_hms_opt(0, 0, 0)
                .map(|naive| naive.and_utc().timestamp())
                .unwrap_or(0)
        })
}

fn parse_timezone(name: &str) -> Tz {
    crate::commands::anime::parse_tz(name)
}

fn filter_airings(
    items: &[Airing],
    settings: &AnimeSettings,
    format: Option<&str>,
    filter: Option<&str>,
    now: i64,
) -> Vec<Airing> {
    let allowed = &settings.allowed_formats;
    let mut result = Vec::with_capacity(items.len());
    for airing in items {
        if !allowed.is_empty() && !allowed.contains(&airing.media.format) {
            continue;
        }
        if let Some(format) = format.filter(|value| !value.trim().is_empty())
            && !format.eq_ignore_ascii_case(&airing.media.format)
        {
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
                    .any(|item| item.eq_ignore_ascii_case(genre))
            {
                continue;
            }
        }
        result.push(airing.clone());
    }
    result
}

async fn day_data(
    date: NaiveDate,
    settings: &AnimeSettings,
    format: Option<&str>,
    filter: Option<&str>,
    tz: Tz,
) -> Result<DayData, String> {
    let from = start_epoch(date, tz);
    let to = start_epoch(date + ChronoDuration::days(1), tz);
    let all = fetch_range(from, to, ttl_schedule(settings)).await?;
    let now = Utc::now().timestamp();
    let aired = all.iter().filter(|item| item.airing_at <= now).count() as i64;
    let upcoming = all.len() as i64 - aired;
    let filtered = filter_airings(&all, settings, format, filter, now);
    let next = filtered
        .iter()
        .filter(|item| item.airing_at > now)
        .min_by_key(|item| item.airing_at)
        .cloned();
    Ok(DayData {
        all,
        filtered,
        aired,
        upcoming,
        next,
    })
}

async fn day_schedule(
    date: NaiveDate,
    page: i64,
    per_page: i64,
    format: Option<&str>,
    filter: Option<&str>,
    tz: Tz,
    settings: &AnimeSettings,
) -> Result<DaySchedule, String> {
    let data = day_data(date, settings, format, filter, tz).await?;
    let safe_per_page = per_page.clamp(1, 10);
    let total = data.filtered.len() as i64;
    let last_page = ((total + safe_per_page - 1) / safe_per_page).max(1);
    let safe_page = page.clamp(1, last_page);
    let start = ((safe_page - 1) * safe_per_page) as usize;
    let end = ((safe_page * safe_per_page) as usize).min(data.filtered.len());
    let items = if start <= end {
        data.filtered[start..end].to_vec()
    } else {
        Vec::new()
    };
    Ok(DaySchedule {
        date,
        items,
        total,
        all_total: data.all.len() as i64,
        aired: data.aired,
        upcoming: data.upcoming,
        next: data.next,
        page: safe_page,
        per_page: safe_per_page,
        last_page,
    })
}

async fn week_data(
    start: NaiveDate,
    format: Option<&str>,
    filter: Option<&str>,
    tz: Tz,
    settings: &AnimeSettings,
) -> Result<Vec<(NaiveDate, Vec<Airing>)>, String> {
    let from = start_epoch(start, tz);
    let to = start_epoch(start + ChronoDuration::days(7), tz);
    let all = fetch_range(from, to, ttl_week(settings)).await?;
    let now = Utc::now().timestamp();
    let filtered = filter_airings(&all, settings, format, filter, now);
    let mut result: Vec<(NaiveDate, Vec<Airing>)> = (0..7)
        .map(|offset| (start + ChronoDuration::days(offset), Vec::new()))
        .collect();
    for airing in filtered {
        let Some(dt) = chrono::DateTime::from_timestamp(airing.airing_at, 0) else {
            continue;
        };
        let date = dt.with_timezone(&tz).date_naive();
        if let Some((_, list)) = result.iter_mut().find(|(day, _)| *day == date) {
            list.push(airing);
        }
    }
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
async fn media_query(
    page: i64,
    per_page: i64,
    sort: &str,
    season: Option<&str>,
    year: Option<i64>,
    format: Option<&str>,
    status: Option<&str>,
    search: Option<&str>,
    genre: Option<&str>,
    year_from: Option<i64>,
    year_to: Option<i64>,
    ttl: u64,
) -> Result<MediaPage, String> {
    let sort_value = if sort.trim().is_empty() {
        "POPULARITY_DESC"
    } else {
        sort
    };
    let mut variables = Map::new();
    variables.insert("page".into(), json!(page.max(1)));
    variables.insert("perPage".into(), json!(per_page.clamp(1, 50)));
    variables.insert("sort".into(), json!([sort_value]));
    if let Some(season) = season.filter(|value| !value.trim().is_empty()) {
        variables.insert("season".into(), json!(season));
    }
    if let Some(year) = year.filter(|value| *value > 0) {
        variables.insert("seasonYear".into(), json!(year));
    }
    if let Some(format) = format.filter(|value| !value.trim().is_empty()) {
        variables.insert("format".into(), json!(format));
    }
    if let Some(status) = status.filter(|value| !value.trim().is_empty()) {
        variables.insert("status".into(), json!(status));
    }
    if let Some(search) = search.filter(|value| !value.trim().is_empty()) {
        variables.insert("search".into(), json!(search));
    }
    if let Some(genre) = genre.filter(|value| !value.trim().is_empty()) {
        variables.insert("genre".into(), json!(genre));
    }
    if let Some(year_from) = year_from.filter(|value| *value > 0) {
        variables.insert("from".into(), json!(year_from * 10000 + 101));
    }
    if let Some(year_to) = year_to.filter(|value| *value > 0) {
        variables.insert("to".into(), json!(year_to * 10000 + 1231));
    }
    let data = anilist_data(MEDIA_QUERY, Value::Object(variables), ttl).await?;
    let Some(root) = data.get("Page").filter(|value| value.is_object()) else {
        return Err("AniList nie zwrocil listy anime.".to_string());
    };
    let mut items = Vec::new();
    if let Some(array) = root.get("media").and_then(Value::as_array) {
        for element in array {
            if let Some(media) = parse_media(element)
                && !media.adult
            {
                items.push(media);
            }
        }
    }
    let info = root.get("pageInfo").filter(|value| value.is_object());
    let current_page = info
        .map(|value| value_i64(value, "currentPage", 1))
        .unwrap_or(1);
    let last_page = info
        .map(|value| value_i64(value, "lastPage", 1))
        .unwrap_or(1)
        .max(1);
    let total = info
        .map(|value| value_i64(value, "total", items.len() as i64))
        .unwrap_or(items.len() as i64);
    let has_next = info
        .map(|value| value_bool(value, "hasNextPage", current_page < last_page))
        .unwrap_or(current_page < last_page);
    Ok(MediaPage {
        items,
        page: current_page,
        last_page,
        has_next,
        total,
    })
}

async fn media_details(
    id: i64,
    settings: &AnimeSettings,
) -> Result<Option<Media>, String> {
    let variables = json!({ "id": id });
    let data = anilist_data(DETAILS_QUERY, variables, ttl_media(settings)).await?;
    let Some(object) = data.get("Media").filter(|value| value.is_object()) else {
        return Ok(None);
    };
    let Some(media) = parse_media(object) else {
        return Ok(None);
    };
    if media.adult {
        return Ok(None);
    }
    Ok(Some(media))
}

fn java_string_hash(value: &str) -> i32 {
    let mut hash: i32 = 0;
    for unit in value.encode_utf16() {
        hash = hash.wrapping_mul(31).wrapping_add(unit as i32);
    }
    hash
}

struct JavaRandom {
    seed: i64,
}

impl JavaRandom {
    fn new(seed: i64) -> Self {
        Self {
            seed: (seed ^ 0x5DEECE66D_i64) & ((1_i64 << 48) - 1),
        }
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = self
            .seed
            .wrapping_mul(0x5DEECE66D_i64)
            .wrapping_add(0xB_i64)
            & ((1_i64 << 48) - 1);
        (self.seed >> (48 - bits)) as i32
    }

    fn next_int(&mut self, bound: i32) -> i32 {
        if bound <= 0 {
            return 0;
        }
        if (bound & (bound - 1)) == 0 {
            return (((bound as i64) * self.next(31) as i64) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let val = bits % bound;
            if (bits - val + (bound - 1)) as i64 >= 0 {
                return val;
            }
        }
    }
}

fn store_recommendation(date: &str, media: &Media, manual: bool) {
    let state = state();
    let recommendation = Recommendation {
        date: date.to_string(),
        media_id: media.id,
        title: media.title.clone(),
        cover: media.cover.clone(),
        manual,
        created_at: epoch_seconds(),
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

fn current_season_warsaw() -> &'static str {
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

fn next_season_year(today: NaiveDate, current: &str) -> i64 {
    if current == "FALL" || (current == "WINTER" && today.month() == 12) {
        today.year() as i64 + 1
    } else {
        today.year() as i64
    }
}

fn season_label(season: &str) -> &str {
    match season {
        "WINTER" => "Winter",
        "SPRING" => "Spring",
        "SUMMER" => "Summer",
        "FALL" => "Fall",
        other => other,
    }
}

fn sort_label(sort: &str) -> &'static str {
    match sort {
        "SCORE_DESC" => "najwyzej oceniane",
        "TRENDING_DESC" => "trending",
        "START_DATE_DESC" => "najnowsze",
        _ => "najpopularniejsze",
    }
}

async fn daily_recommendation() -> Result<Option<Media>, String> {
    let state = state();
    let settings = state.anime.settings();
    let tz = chrono_tz::Europe::Warsaw;
    let today = crate::commands::anime::today_in(tz)
        .format("%Y-%m-%d")
        .to_string();
    let current = state.anime.read(|data| data.recommendation.clone());
    if let Some(current) = &current
        && current.date == today
        && let Some(media) = media_details(current.media_id, &settings).await? {
            return Ok(Some(media));
        }
    let rec = state.anime.read(|data| data.recommendation_settings.clone());
    let now = Utc::now().timestamp();
    let cutoff = now - rec.block_days.max(1) as i64 * 86400;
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
        if let Some(media) = media_details(media_id, &settings).await? {
            store_recommendation(&today, &media, true);
            return Ok(Some(media));
        }
    }
    state.anime.save();
    let preferred = rec.genres.clone();
    let queries: Vec<Option<String>> = if preferred.is_empty() {
        vec![None]
    } else {
        preferred
            .iter()
            .take(3)
            .cloned()
            .map(Some)
            .collect::<Vec<_>>()
    };
    let format = Some(rec.format.as_str()).filter(|value| !value.trim().is_empty());
    let status = Some(rec.status.as_str()).filter(|value| !value.trim().is_empty());
    let year_from = (rec.year_from > 0).then_some(rec.year_from as i64);
    let year_to = (rec.year_to > 0).then_some(rec.year_to as i64);
    let mut seen = HashSet::new();
    let mut candidates: Vec<Media> = Vec::new();
    for genre in queries {
        let page = media_query(
            1,
            50,
            "SCORE_DESC",
            None,
            None,
            format,
            status,
            None,
            genre.as_deref(),
            year_from,
            year_to,
            3600,
        )
        .await?;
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
    let mut random = JavaRandom::new(java_string_hash(&today) as i64);
    let index = random.next_int(candidates.len() as i32) as usize;
    let chosen = candidates
        .get(index)
        .cloned()
        .unwrap_or_else(|| candidates[0].clone());
    store_recommendation(&today, &chosen, false);
    Ok(Some(chosen))
}

// ============================================================================
// Serialization helpers
// ============================================================================

fn settings_json(settings: &AnimeSettings, ctx: &GuildContext) -> Value {
    let channel_name = if settings.channel_id.trim().is_empty() {
        None
    } else {
        settings
            .channel_id
            .trim()
            .parse::<u64>()
            .ok()
            .and_then(|raw| {
                ctx.guild
                    .viewable_channels
                    .get(&serenity::all::ChannelId::new(raw))
            })
            .map(|channel| channel.base.name.to_string())
    };
    json!({
        "channelId": settings.channel_id,
        "channelName": channel_name,
        "hour": settings.hour,
        "minute": settings.minute,
        "timezone": settings.timezone,
        "autoUpdate": settings.auto_update,
        "updateMinutes": settings.update_minutes,
        "defaultView": settings.default_view,
        "perPage": settings.per_page,
        "accentColor": settings.accent_color,
        "headerIcon": settings.header_icon,
        "showCovers": settings.show_covers,
        "showGenres": settings.show_genres,
        "showScores": settings.show_scores,
        "showPlatforms": settings.show_platforms,
        "showSummary": settings.show_summary,
        "showNextPremiere": settings.show_next_premiere,
        "showFooter": settings.show_footer,
        "allowedFormats": settings.allowed_formats,
        "allowAdult": settings.allow_adult,
        "publicViewSwitching": settings.public_view_switching,
        "cacheScheduleSeconds": settings.cache_schedule_seconds,
        "cacheWeekSeconds": settings.cache_week_seconds,
        "cacheListSeconds": settings.cache_list_seconds,
        "cacheMediaSeconds": settings.cache_media_seconds,
        "notificationsEnabled": settings.notifications_enabled,
        "notifyBeforeMinutes": settings.notify_before_minutes,
        "notifyAfterMinutes": settings.notify_after_minutes,
    })
}

fn last_sent() -> Option<String> {
    let state = state();
    let latest = crate::commands::anime::latest_publication();
    if let Some(latest) = latest
        && latest.status != "failed"
        && !latest.schedule_date.trim().is_empty()
    {
        return Some(latest.schedule_date);
    }
    let file = state.data_dir.join("last-anime-date.txt");
    if let Ok(text) = std::fs::read_to_string(file) {
        return Some(text.trim().to_string());
    }
    None
}

fn next_publication(settings: &AnimeSettings, tz: Tz) -> i64 {
    let now = Utc::now().with_timezone(&tz);
    let hour = settings.hour.clamp(0, 23) as u32;
    let minute = settings.minute.clamp(0, 59) as u32;
    let today = now.date_naive();
    let candidate = crate::commands::anime::local_dt(tz, today, hour, minute);
    let target = match candidate {
        Some(dt) if dt > now => dt,
        _ => crate::commands::anime::local_dt(
            tz,
            today + ChronoDuration::days(1),
            hour,
            minute,
        )
        .unwrap_or_else(|| now + ChronoDuration::days(1)),
    };
    target.timestamp()
}

fn latest_publication() -> Option<Publication> {
    state().anime.read(|data| {
        data.publications
            .iter()
            .max_by_key(|item| item.published_at)
            .cloned()
    })
}

fn publishing_now() -> bool {
    latest_publication()
        .map(|item| item.status == "pending")
        .unwrap_or(false)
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

fn no_runtime_publication() -> Publication {
    failed_publication("Bot nie jest polaczony z Discordem.")
}

fn parse_json_object(body: &Bytes) -> Result<Value, Response> {
    if body.iter().all(|byte| byte.is_ascii_whitespace()) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_json",
            "Nieprawidlowy JSON.",
        ));
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(value) if value.is_object() => Ok(value),
        _ => Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_json",
            "Nieprawidlowy JSON.",
        )),
    }
}

fn parse_json_object_lenient(body: &Bytes) -> Option<Value> {
    serde_json::from_slice::<Value>(body)
        .ok()
        .filter(|value| value.is_object())
}

fn blank_to_null(value: Option<&String>) -> Option<&str> {
    value
        .map(String::as_str)
        .filter(|text| !text.trim().is_empty())
}

fn parse_date(value: &str, tz: Tz) -> NaiveDate {
    if value.trim().is_empty() {
        return crate::commands::anime::today_in(tz);
    }
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d")
        .unwrap_or_else(|_| crate::commands::anime::today_in(tz))
}

fn string_list_with_fallback(
    payload: &Value,
    key: &str,
    fallback: &[String],
) -> Vec<String> {
    let Some(array) = payload.get(key).and_then(Value::as_array) else {
        return fallback.to_vec();
    };
    let mut result = Vec::new();
    for element in array {
        match element {
            Value::String(text) => result.push(text.clone()),
            Value::Number(number) => result.push(number.to_string()),
            Value::Bool(flag) => result.push(flag.to_string()),
            _ => {}
        }
    }
    result
}

fn weekday_pl(date: NaiveDate) -> &'static str {
    match date.weekday() {
        chrono::Weekday::Mon => "Poniedzialek",
        chrono::Weekday::Tue => "Wtorek",
        chrono::Weekday::Wed => "Sroda",
        chrono::Weekday::Thu => "Czwartek",
        chrono::Weekday::Fri => "Piatek",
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
        9 => "wrzesnia",
        10 => "pazdziernika",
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

fn page_size(
    settings: &AnimeSettings,
    has_next: bool,
    pagination: bool,
    extra_rows: i64,
) -> i64 {
    let fixed = 1
        + 3
        + if settings.show_summary { 1 } else { 0 }
        + if settings.show_next_premiere && has_next {
            3
        } else {
            0
        }
        + 6
        + 2
        + if settings.show_footer { 1 } else { 0 }
        + 2
        + extra_rows
        + if pagination { 4 } else { 0 };
    let available = 38 - fixed;
    let requested = clamp_i64(settings.per_page as i64, 1, 4);
    let available_limit = (available / 3).max(1);
    requested.min(available_limit).max(1)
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

fn preview_from_media(media: &Media) -> PreviewItem {
    let (airing_at, episode) = media.next_airing.unwrap_or((0, 0));
    PreviewItem {
        id: media.id,
        title: media.title.clone(),
        genres: media.genres.clone(),
        airing_at,
        episode,
        platform: streaming_names(media),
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

async fn build_preview(view_key: &str, settings: &AnimeSettings) -> Result<Preview, String> {
    let tz = parse_timezone(&settings.timezone);
    let today = crate::commands::anime::today_in(tz);
    let now = Utc::now().timestamp();
    let requested_per_page = clamp_i64(settings.per_page as i64, 1, 10);
    let list_per_page = page_size(settings, false, true, 0);
    let season_per_page = page_size(settings, false, true, 2);

    match view_key {
        "week" => {
            let week = week_data(today, None, None, tz, settings).await?;
            let selected_items = week
                .iter()
                .find(|(day, _)| *day == today)
                .map(|(_, items)| items.clone())
                .unwrap_or_default();
            let aired = selected_items
                .iter()
                .filter(|item| item.airing_at <= now)
                .count() as i64;
            let next_airing = selected_items
                .iter()
                .filter(|item| item.airing_at > now)
                .min_by_key(|item| item.airing_at)
                .cloned();
            let total = selected_items.len() as i64;
            let mut per_page = requested_per_page;
            if total > 0 {
                let no_pagination =
                    page_size(settings, settings.show_next_premiere && next_airing.is_some(), false, 2);
                per_page = no_pagination;
                if total > per_page {
                    per_page = page_size(
                        settings,
                        settings.show_next_premiere && next_airing.is_some(),
                        true,
                        2,
                    );
                }
                per_page = clamp_i64(per_page, 1, total);
            }
            let last_page = ((total + per_page - 1) / per_page).max(1);
            let page = clamp_i64(1, 1, last_page);
            let from = ((page - 1) * per_page) as usize;
            let to = ((page * per_page) as usize).min(selected_items.len());
            let items: Vec<PreviewItem> = selected_items[from..to]
                .iter()
                .map(preview_from_airing)
                .collect();
            let day_summary = week
                .iter()
                .map(|(day, list)| format!("{}: {}", day_short(*day), list.len()))
                .collect::<Vec<_>>()
                .join("  \u{2022}  ");
            let stats = format!(
                "**{}** premier  \u{2022}  **{}** wyemitowane  \u{2022}  **{}** nadchodzacych\n-# {}",
                total,
                aired,
                total - aired,
                day_summary
            );
            let subtitle = format!(
                "{}, {}\n-# {} - {}",
                weekday_pl(today),
                long_date_pl(today),
                day_short(today),
                day_short(today + ChronoDuration::days(6))
            );
            Ok(Preview {
                view: "week".to_string(),
                title: "Harmonogram tygodniowy".to_string(),
                subtitle,
                stats,
                note: "Widok tygodniowy grupuje premiery po dniach. Wybierz dzien w menu, aby zobaczyc godziny i odcinki. Dostepnosc platform nie jest potwierdzona regionalnie.".to_string(),
                items,
                page,
                last_page,
                total,
            })
        }
        "season" | "nextseason" => {
            let next = view_key == "nextseason";
            let current = current_season_warsaw();
            let season = if next { next_season(current) } else { current };
            let warsaw_today = crate::commands::anime::today_in(chrono_tz::Europe::Warsaw);
            let year = if next {
                next_season_year(warsaw_today, current)
            } else {
                today.year() as i64
            };
            let sort = "POPULARITY_DESC";
            let page = media_query(
                1,
                season_per_page,
                sort,
                Some(season),
                Some(year),
                None,
                None,
                None,
                None,
                None,
                None,
                ttl_media(settings),
            )
            .await?;
            let items: Vec<PreviewItem> = page.items.iter().map(preview_from_media).collect();
            let label = format!("{} {}", season_label(season), year);
            let stats = format!(
                "**{}** wynikow  \u{2022}  strona **{}/{}**",
                page.total, page.page, page.last_page
            );
            Ok(Preview {
                view: view_key.to_string(),
                title: "Sezon anime".to_string(),
                subtitle: format!("{label}  \u{2022}  {}", sort_label(sort)),
                stats,
                note: "Sezon kalendarzowy to lista anime przypisanych do sezonu, a nie lista aktualnie emitowanych odcinkow.".to_string(),
                items,
                page: page.page,
                last_page: page.last_page,
                total: page.total,
            })
        }
        "trending" | "popular" | "top" | "search" => {
            let (sort, title, subtitle, ttl) = match view_key {
                "trending" => (
                    "TRENDING_DESC",
                    "Trending",
                    "Obecnie popularne na AniList".to_string(),
                    ttl_list(settings),
                ),
                "popular" => (
                    "POPULARITY_DESC",
                    "Najpopularniejsze",
                    "Ranking popularnosci AniList".to_string(),
                    ttl_media(settings),
                ),
                "top" => (
                    "SCORE_DESC",
                    "Najwyzej oceniane",
                    "Ranking ocen AniList".to_string(),
                    ttl_media(settings),
                ),
                _ => (
                    "SEARCH_MATCH",
                    "Wyniki wyszukiwania",
                    "Fraza: ".to_string(),
                    ttl_list(settings),
                ),
            };
            let page = media_query(
                1,
                list_per_page,
                sort,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                ttl,
            )
            .await?;
            let items: Vec<PreviewItem> = page.items.iter().map(preview_from_media).collect();
            let stats = format!(
                "**{}** wynikow  \u{2022}  strona **{}/{}**",
                page.total, page.page, page.last_page
            );
            Ok(Preview {
                view: view_key.to_string(),
                title: title.to_string(),
                subtitle,
                stats,
                note: "Dane pochodza z AniList i moga sie zmieniac miedzy odswiezeniami.".to_string(),
                items,
                page: page.page,
                last_page: page.last_page,
                total: page.total,
            })
        }
        "recommendation" => match daily_recommendation().await {
            Ok(Some(media)) => {
                let item = preview_from_media(&media);
                let score = if media.average_score > 0 {
                    format!("{}/100", media.average_score)
                } else {
                    "brak".to_string()
                };
                Ok(Preview {
                    view: "recommendation".to_string(),
                    title: "Rekomendacja dnia".to_string(),
                    subtitle: long_date_pl(today),
                    stats: format!("**Ocena AniList:** {score}"),
                    note: "Rekomendacja jest wybierana raz dziennie i zapisywana w historii."
                        .to_string(),
                    items: vec![item],
                    page: 1,
                    last_page: 1,
                    total: 1,
                })
            }
            Ok(None) => Ok(Preview {
                view: "recommendation".to_string(),
                title: "Rekomendacja dnia".to_string(),
                subtitle: "Brak kandydatow".to_string(),
                stats: "**Status:** brak rekomendacji".to_string(),
                note: "Nie znaleziono anime spelniajacego filtry rekomendacji.".to_string(),
                items: Vec::new(),
                page: 1,
                last_page: 1,
                total: 0,
            }),
            Err(_) => Ok(Preview {
                view: "recommendation".to_string(),
                title: "Rekomendacja dnia".to_string(),
                subtitle: "Nie udalo sie pobrac danych".to_string(),
                stats: "**Blad:** AniList nie odpowiedzial poprawnie".to_string(),
                note: "Sprobuj ponownie pozniej.".to_string(),
                items: Vec::new(),
                page: 1,
                last_page: 1,
                total: 0,
            }),
        },
        key => {
            let date = match key {
                "tomorrow" => today + ChronoDuration::days(1),
                "yesterday" => today - ChronoDuration::days(1),
                _ => today,
            };
            let data = day_data(date, settings, None, None, tz).await?;
            let total = data.filtered.len() as i64;
            let next = data.next.as_ref().map(preview_from_airing);
            let mut per_page = requested_per_page;
            if total > 0 {
                let has_next = settings.show_next_premiere && next.is_some();
                let no_pagination = page_size(settings, has_next, false, 0);
                per_page = no_pagination;
                if total > per_page {
                    per_page = page_size(settings, has_next, true, 0);
                }
                per_page = clamp_i64(per_page, 1, total);
            }
            let last_page = if total == 0 {
                1
            } else {
                ((total + per_page - 1) / per_page).max(1)
            };
            let page = clamp_i64(1, 1, last_page);
            let from = ((page - 1) * per_page) as usize;
            let to = ((page * per_page) as usize).min(data.filtered.len());
            let items: Vec<PreviewItem> = data.filtered[from..to]
                .iter()
                .map(preview_from_airing)
                .collect();
            let stats = format!(
                "**{}** premier  \u{2022}  **{}** wyemitowane  \u{2022}  **{}** nadchodzacych",
                data.all.len(),
                data.aired,
                data.upcoming
            );
            Ok(Preview {
                view: key.to_string(),
                title: "Harmonogram premier".to_string(),
                subtitle: long_date_pl(date),
                stats,
                note: "Godziny sa prezentowane w Twojej strefie czasowej. Czas z AniList nie musi odpowiadac godzinie dostepnosci na polskich platformach.".to_string(),
                items,
                page,
                last_page,
                total,
            })
        }
    }
}

// ============================================================================
// Handlers
// ============================================================================

pub async fn handle(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    if !ctx.has(security::DASHBOARD_VIEW) {
        return error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Brak uprawnien do panelu anime.",
        );
    }
    let sub = rest.first().copied().unwrap_or("");
    let second = rest.get(1).copied().unwrap_or("");
    match sub {
        "" => overview(ctx).await,
        "settings" => {
            if *method == Method::PATCH {
                update_settings(ctx, body)
            } else {
                settings_get(ctx)
            }
        }
        "schedule" => schedule_endpoint(query).await,
        "search" => search_endpoint(query).await,
        "media" => media_endpoint(query).await,
        "recommendations" => {
            if *method == Method::POST || *method == Method::PATCH {
                recommendations_mutation(ctx, method, body).await
            } else {
                recommendations_endpoint(ctx).await
            }
        }
        "publications" => {
            if second == "retry" {
                if *method == Method::POST {
                    retry_publication(ctx, body).await
                } else {
                    error(
                        StatusCode::METHOD_NOT_ALLOWED,
                        "method_not_allowed",
                        "Ponowienie wymaga POST.",
                    )
                }
            } else {
                publications_endpoint(ctx)
            }
        }
        "preview" => preview_endpoint(query).await,
        "actions" => {
            if *method == Method::POST {
                action_endpoint(ctx, body).await
            } else {
                error(
                    StatusCode::METHOD_NOT_ALLOWED,
                    "method_not_allowed",
                    "Uzyj POST.",
                )
            }
        }
        "notifications" => {
            if *method == Method::POST {
                test_notification_endpoint(ctx).await
            } else {
                error(
                    StatusCode::METHOD_NOT_ALLOWED,
                    "method_not_allowed",
                    "Uzyj POST.",
                )
            }
        }
        _ => error(
            StatusCode::NOT_FOUND,
            "not_found",
            "Nie znaleziono endpointu anime.",
        ),
    }
}

async fn overview(ctx: &GuildContext) -> Response {
    let state = state();
    let settings = state.anime.settings();
    let tz = parse_timezone(&settings.timezone);
    let today = crate::commands::anime::today_in(tz);
    let mut body = Map::new();
    body.insert("moduleActive".into(), json!(true));
    body.insert("settings".into(), settings_json(&settings, ctx));
    body.insert("lastSent".into(), json!(last_sent()));
    body.insert("nextPublication".into(), json!(next_publication(&settings, tz)));
    body.insert("publishing".into(), json!(publishing_now()));
    let subscriptions = state.anime.read(|data| {
        data.subscriptions
            .values()
            .map(|map| map.len())
            .sum::<usize>()
    });
    let watchlist_users = state.anime.read(|data| data.watchlists.len());
    body.insert("subscriptions".into(), json!(subscriptions));
    body.insert("watchlistUsers".into(), json!(watchlist_users));
    body.insert("aniList".into(), anilist::status());
    body.insert(
        "latestPublication".into(),
        latest_publication()
            .map(|publication| publication_json(&publication))
            .unwrap_or(Value::Null),
    );
    let recommendation = state
        .anime
        .read(|data| data.recommendation.clone())
        .map(|item| recommendation_json(&item))
        .unwrap_or(Value::Null);
    body.insert("recommendation".into(), recommendation);
    match day_schedule(
        today,
        1,
        settings.per_page as i64,
        None,
        None,
        tz,
        &settings,
    )
    .await
    {
        Ok(day) => {
            body.insert(
                "today".into(),
                json!({
                    "date": today.to_string(),
                    "total": day.all_total,
                    "aired": day.aired,
                    "upcoming": day.upcoming,
                    "next": day.next.as_ref().map(airing_json).unwrap_or(Value::Null),
                }),
            );
            body.insert("aniListOk".into(), json!(true));
        }
        Err(message) => {
            body.insert("aniListOk".into(), json!(false));
            body.insert("aniListError".into(), json!(message));
        }
    }
    ok(Value::Object(body))
}

fn settings_get(ctx: &GuildContext) -> Response {
    let settings = state().anime.settings();
    let tz = parse_timezone(&settings.timezone);
    ok(json!({
        "settings": settings_json(&settings, ctx),
        "lastSent": last_sent(),
        "nextPublication": next_publication(&settings, tz),
    }))
}

fn valid_snowflake(value: &str) -> bool {
    let len = value.len();
    (17..=20).contains(&len) && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn update_settings(ctx: &GuildContext, body: &Bytes) -> Response {
    if !ctx.has(security::CONFIG_MANAGE) {
        return error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Brak uprawnien do zmiany konfiguracji anime.",
        );
    }
    let payload = match parse_json_object(body) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let current = state().anime.settings();
    let mut next = current.clone();

    if has(&payload, "channelId") {
        let value = str_of(&payload, "channelId", "");
        if !value.trim().is_empty() {
            if !valid_snowflake(&value) {
                return error(
                    StatusCode::BAD_REQUEST,
                    "validation_error",
                    "Nieprawidlowy channel ID.",
                );
            }
            let numeric = value.parse::<u64>().ok();
            let valid_channel = numeric
                .and_then(|raw| {
                    ctx.guild
                        .viewable_channels
                        .get(&serenity::all::ChannelId::new(raw))
                })
                .map(|channel| {
                    matches!(
                        channel.base.kind,
                        serenity::all::ChannelType::Text | serenity::all::ChannelType::News
                    )
                })
                .unwrap_or(false);
            if !valid_channel {
                return error(
                    StatusCode::BAD_REQUEST,
                    "validation_error",
                    "Kanal nie istnieje na tym serwerze albo nie jest kanalem tekstowym.",
                );
            }
        }
        next.channel_id = value;
    }
    if has(&payload, "hour") {
        next.hour = clamp_i32(i32_of(&payload, "hour", next.hour), 0, 23);
    }
    if has(&payload, "minute") {
        next.minute = clamp_i32(i32_of(&payload, "minute", next.minute), 0, 59);
    }
    if has(&payload, "timezone") {
        let zone = str_of(&payload, "timezone", "Europe/Warsaw");
        if zone.parse::<Tz>().is_err() {
            return error(
                StatusCode::BAD_REQUEST,
                "validation_error",
                &format!("Nieprawidlowa strefa czasowa: {zone}"),
            );
        }
        next.timezone = zone;
    }
    if has(&payload, "autoUpdate") {
        next.auto_update = bool_of(&payload, "autoUpdate", next.auto_update);
    }
    if has(&payload, "updateMinutes") {
        next.update_minutes =
            clamp_i32(i32_of(&payload, "updateMinutes", next.update_minutes), 5, 1440);
    }
    if has(&payload, "defaultView") {
        let view = str_of(&payload, "defaultView", "today");
        if !view_labels().iter().any(|(key, _)| *key == view.as_str()) {
            return error(
                StatusCode::BAD_REQUEST,
                "validation_error",
                "Nieznany domyslny widok.",
            );
        }
        next.default_view = view;
    }
    if has(&payload, "perPage") {
        next.per_page = clamp_i32(i32_of(&payload, "perPage", next.per_page), 1, 4);
    }
    if has(&payload, "accentColor") {
        let value = str_of(&payload, "accentColor", "#EE266F");
        let valid = value.len() == 7
            && value.starts_with('#')
            && value[1..].bytes().all(|byte| byte.is_ascii_hexdigit());
        if !valid {
            return error(
                StatusCode::BAD_REQUEST,
                "validation_error",
                "Kolor akcentu musi miec format #RRGGBB.",
            );
        }
        next.accent_color = value;
    }
    if has(&payload, "headerIcon") {
        let value = str_of(&payload, "headerIcon", "");
        if !value.trim().is_empty() && !safe_url(&value) {
            return error(
                StatusCode::BAD_REQUEST,
                "validation_error",
                "Ikona naglowka musi byc adresem http(s).",
            );
        }
        next.header_icon = value;
    }
    if has(&payload, "showCovers") {
        next.show_covers = bool_of(&payload, "showCovers", next.show_covers);
    }
    if has(&payload, "showGenres") {
        next.show_genres = bool_of(&payload, "showGenres", next.show_genres);
    }
    if has(&payload, "showScores") {
        next.show_scores = bool_of(&payload, "showScores", next.show_scores);
    }
    if has(&payload, "showPlatforms") {
        next.show_platforms = bool_of(&payload, "showPlatforms", next.show_platforms);
    }
    if has(&payload, "showSummary") {
        next.show_summary = bool_of(&payload, "showSummary", next.show_summary);
    }
    if has(&payload, "showNextPremiere") {
        next.show_next_premiere =
            bool_of(&payload, "showNextPremiere", next.show_next_premiere);
    }
    if has(&payload, "showFooter") {
        next.show_footer = bool_of(&payload, "showFooter", next.show_footer);
    }
    if let Some(array) = payload.get("allowedFormats").and_then(Value::as_array) {
        let mut formats = Vec::new();
        for element in array {
            let value = match element {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                Value::Bool(flag) => flag.to_string(),
                _ => continue,
            };
            if !matches!(
                value.as_str(),
                "TV" | "ONA" | "OVA" | "MOVIE" | "SPECIAL"
            ) {
                return error(
                    StatusCode::BAD_REQUEST,
                    "validation_error",
                    &format!("Nieznany format anime: {value}"),
                );
            }
            formats.push(value);
        }
        if formats.is_empty() {
            return error(
                StatusCode::BAD_REQUEST,
                "validation_error",
                "Wybierz przynajmniej jeden format anime.",
            );
        }
        next.allowed_formats = formats;
    }
    if has(&payload, "allowAdult") {
        next.allow_adult = bool_of(&payload, "allowAdult", next.allow_adult);
    }
    if has(&payload, "publicViewSwitching") {
        next.public_view_switching =
            bool_of(&payload, "publicViewSwitching", next.public_view_switching);
    }
    if has(&payload, "cacheScheduleSeconds") {
        next.cache_schedule_seconds = clamp_i32(
            i32_of(&payload, "cacheScheduleSeconds", next.cache_schedule_seconds),
            30,
            86400,
        );
    }
    if has(&payload, "cacheWeekSeconds") {
        next.cache_week_seconds = clamp_i32(
            i32_of(&payload, "cacheWeekSeconds", next.cache_week_seconds),
            30,
            86400,
        );
    }
    if has(&payload, "cacheListSeconds") {
        next.cache_list_seconds = clamp_i32(
            i32_of(&payload, "cacheListSeconds", next.cache_list_seconds),
            30,
            86400,
        );
    }
    if has(&payload, "cacheMediaSeconds") {
        next.cache_media_seconds = clamp_i32(
            i32_of(&payload, "cacheMediaSeconds", next.cache_media_seconds),
            30,
            86400,
        );
    }
    if has(&payload, "notificationsEnabled") {
        next.notifications_enabled =
            bool_of(&payload, "notificationsEnabled", next.notifications_enabled);
    }
    if has(&payload, "notifyBeforeMinutes") {
        next.notify_before_minutes = clamp_i32(
            i32_of(&payload, "notifyBeforeMinutes", next.notify_before_minutes),
            0,
            1440,
        );
    }
    if has(&payload, "notifyAfterMinutes") {
        next.notify_after_minutes = clamp_i32(
            i32_of(&payload, "notifyAfterMinutes", next.notify_after_minutes),
            0,
            1440,
        );
    }
    let state = state();
    state.anime.update_settings(next.clone());
    state.anime.save();
    ok(json!({ "settings": settings_json(&next, ctx) }))
}

async fn schedule_endpoint(query: &HashMap<String, String>) -> Response {
    let settings = state().anime.settings();
    let tz = parse_timezone(&settings.timezone);
    let date_text = query
        .get("date")
        .map(|value| value.as_str())
        .unwrap_or("");
    let date = parse_date(date_text, tz);
    let page = clamp_i64(q_int(query, "page", 1), 1, 999);
    let per_page = clamp_i64(
        q_int(query, "perPage", settings.per_page as i64),
        1,
        10,
    );
    let format = blank_to_null(query.get("format"));
    let filter = blank_to_null(query.get("filter"));
    if query.get("mode").map(|value| value.as_str()) == Some("week") {
        match week_data(date, format, filter, tz, &settings).await {
            Ok(week) => {
                let days: Vec<Value> = week
                    .iter()
                    .map(|(day, items)| {
                        json!({
                            "date": day.to_string(),
                            "count": items.len(),
                            "items": items.iter().map(airing_json).collect::<Vec<_>>(),
                        })
                    })
                    .collect();
                return ok(json!({
                    "mode": "week",
                    "start": date.to_string(),
                    "days": days,
                }));
            }
            Err(message) => {
                return error(StatusCode::BAD_GATEWAY, "anilist_error", &message);
            }
        }
    }
    match day_schedule(date, page, per_page, format, filter, tz, &settings).await {
        Ok(day) => ok(json!({
            "date": day.date.to_string(),
            "total": day.total,
            "allTotal": day.all_total,
            "aired": day.aired,
            "upcoming": day.upcoming,
            "page": day.page,
            "perPage": day.per_page,
            "lastPage": day.last_page,
            "next": day.next.as_ref().map(airing_json).unwrap_or(Value::Null),
            "items": day.items.iter().map(airing_json).collect::<Vec<_>>(),
        })),
        Err(message) => error(StatusCode::BAD_GATEWAY, "anilist_error", &message),
    }
}

async fn search_endpoint(query: &HashMap<String, String>) -> Response {
    let term = query.get("q").map(|value| value.trim()).unwrap_or("");
    if term.chars().count() < 2 {
        return error(
            StatusCode::BAD_REQUEST,
            "validation_error",
            "Fraza musi miec co najmniej 2 znaki.",
        );
    }
    let page = clamp_i64(q_int(query, "page", 1), 1, 50);
    let per_page = clamp_i64(q_int(query, "perPage", 10), 1, 25);
    let settings = state().anime.settings();
    match media_query(
        page,
        per_page,
        "SEARCH_MATCH",
        None,
        None,
        None,
        None,
        Some(term),
        None,
        None,
        None,
        ttl_list(&settings),
    )
    .await
    {
        Ok(result) => ok(media_page_json(&result)),
        Err(message) => error(StatusCode::BAD_GATEWAY, "anilist_error", &message),
    }
}

async fn media_endpoint(query: &HashMap<String, String>) -> Response {
    let raw = query
        .get("id")
        .map(|value| value.as_str())
        .unwrap_or("0");
    let parsed = raw.trim().parse::<i64>().unwrap_or(0);
    if parsed <= 0 {
        return error(
            StatusCode::BAD_REQUEST,
            "validation_error",
            "Brak poprawnego media ID.",
        );
    }
    let settings = state().anime.settings();
    match media_details(parsed, &settings).await {
        Ok(Some(media)) => ok(media_json(&media)),
        Ok(None) => error(
            StatusCode::NOT_FOUND,
            "not_found",
            "Nie znaleziono anime w AniList.",
        ),
        Err(message) => error(StatusCode::BAD_GATEWAY, "anilist_error", &message),
    }
}

async fn recommendations_endpoint(ctx: &GuildContext) -> Response {
    let _ = ctx;
    let state = state();
    let settings = state.anime.settings();
    let current = state.anime.read(|data| data.recommendation.clone());
    let current_media = match &current {
        Some(item) => media_details(item.media_id, &settings)
            .await
            .ok()
            .flatten()
            .map(|media| media_json(&media)),
        None => None,
    };
    let queue_ids = state.anime.read(|data| data.recommendation_queue.clone());
    let mut queue = Vec::new();
    for id in queue_ids {
        let mut entry = json!({ "mediaId": id });
        if let Ok(Some(media)) = media_details(id, &settings).await
            && let Some(obj) = entry.as_object_mut()
        {
            obj.insert("title".into(), json!(media.title));
            obj.insert("cover".into(), json!(media.cover));
            obj.insert("score".into(), json!(media.average_score));
        }
        queue.push(entry);
    }
    let history = state
        .anime
        .read(|data| data.recommendation_history.clone())
        .iter()
        .map(recommendation_json)
        .collect::<Vec<_>>();
    let rec_settings = state
        .anime
        .read(|data| data.recommendation_settings.clone());
    let mut ranking = state.anime.read(|data| {
        data.ratings
            .iter()
            .filter_map(|(media_id, map)| {
                let scores: Vec<i32> = map.values().map(|rating| rating.score).collect();
                if scores.is_empty() {
                    return None;
                }
                let sum: i64 = scores.iter().map(|score| *score as i64).sum();
                let average = ((sum as f64 / scores.len() as f64) * 10.0).round() / 10.0;
                let media_id = media_id.trim().parse::<i64>().ok()?;
                Some((media_id, map.len() as i64, average))
            })
            .collect::<Vec<_>>()
    });
    ranking.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    ranking.truncate(20);
    let mut ranking_json = Vec::new();
    for (media_id, votes, average) in ranking {
        let mut row = json!({
            "mediaId": media_id,
            "votes": votes,
            "average": average,
        });
        if let Ok(Some(media)) = media_details(media_id, &settings).await
            && let Some(obj) = row.as_object_mut()
        {
            obj.insert("title".into(), json!(media.title));
            obj.insert("cover".into(), json!(media.cover));
            obj.insert("siteUrl".into(), json!(media.site_url));
        }
        ranking_json.push(row);
    }
    let mut body = Map::new();
    body.insert(
        "current".into(),
        current
            .as_ref()
            .map(recommendation_json)
            .unwrap_or(Value::Null),
    );
    if let Some(media) = current_media {
        body.insert("currentMedia".into(), media);
    }
    body.insert("queue".into(), json!(queue));
    body.insert("history".into(), json!(history));
    body.insert("settings".into(), recommendation_settings_json(&rec_settings));
    body.insert("ratingRanking".into(), json!(ranking_json));
    ok(Value::Object(body))
}

async fn recommendations_mutation(
    ctx: &GuildContext,
    method: &Method,
    body: &Bytes,
) -> Response {
    if !ctx.has(security::CONFIG_MANAGE) {
        return error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Brak uprawnien do rekomendacji.",
        );
    }
    let payload = match parse_json_object(body) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let state = state();
    let action = str_of(&payload, "action", "");
    if *method == Method::PATCH || action == "settings" {
        let current = state
            .anime
            .read(|data| data.recommendation_settings.clone());
        let next = RecommendationSettings {
            min_score: if has(&payload, "minScore") {
                clamp_i32(
                    i32_of(&payload, "minScore", current.min_score),
                    0,
                    100,
                )
            } else {
                current.min_score
            },
            min_popularity: if has(&payload, "minPopularity") {
                i32_of(&payload, "minPopularity", current.min_popularity).max(0)
            } else {
                current.min_popularity
            },
            max_popularity: if has(&payload, "maxPopularity") {
                i32_of(&payload, "maxPopularity", current.max_popularity).max(0)
            } else {
                current.max_popularity
            },
            genres: string_list_with_fallback(&payload, "genres", &current.genres),
            excluded_genres: string_list_with_fallback(
                &payload,
                "excludedGenres",
                &current.excluded_genres,
            ),
            format: str_of(&payload, "format", &current.format),
            status: str_of(&payload, "status", &current.status),
            year_from: if has(&payload, "yearFrom") {
                clamp_i32(
                    i32_of(&payload, "yearFrom", current.year_from),
                    1900,
                    2100,
                )
            } else {
                current.year_from
            },
            year_to: if has(&payload, "yearTo") {
                clamp_i32(i32_of(&payload, "yearTo", current.year_to), 1900, 2100)
            } else {
                current.year_to
            },
            block_days: if has(&payload, "blockDays") {
                clamp_i32(
                    i32_of(&payload, "blockDays", current.block_days),
                    1,
                    3650,
                )
            } else {
                current.block_days
            },
        };
        state
            .anime
            .write(|data| data.recommendation_settings = next.clone());
        state.anime.save();
        return ok(json!({ "settings": recommendation_settings_json(&next) }));
    }
    let action = if action.trim().is_empty() {
        "set".to_string()
    } else {
        action
    };
    let media_id = if has(&payload, "mediaId") {
        i64_of(&payload, "mediaId", 0)
    } else {
        0
    };
    if media_id <= 0 {
        return error(
            StatusCode::BAD_REQUEST,
            "validation_error",
            "Brak poprawnego mediaId.",
        );
    }
    match action.as_str() {
        "queue" => {
            state.anime.write(|data| {
                if media_id > 0 && !data.recommendation_queue.contains(&media_id) {
                    data.recommendation_queue.push(media_id);
                    if data.recommendation_queue.len() > 100 {
                        data.recommendation_queue.truncate(100);
                    }
                }
            });
            state.anime.save();
        }
        "dequeue" => {
            state.anime.write(|data| {
                if let Some(index) = data
                    .recommendation_queue
                    .iter()
                    .position(|item| *item == media_id)
                {
                    data.recommendation_queue.remove(index);
                }
            });
            state.anime.save();
        }
        _ => {
            let settings = state.anime.settings();
            let media = match media_details(media_id, &settings).await {
                Ok(Some(media)) => media,
                Ok(None) => {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "validation_error",
                        "Nie znaleziono anime albo jest niedostepne.",
                    );
                }
                Err(message) => {
                    return error(StatusCode::BAD_GATEWAY, "anilist_error", &message);
                }
            };
            if media.adult {
                return error(
                    StatusCode::BAD_REQUEST,
                    "validation_error",
                    "Nie znaleziono anime albo jest niedostepne.",
                );
            }
            let today = crate::commands::anime::today_in(chrono_tz::Europe::Warsaw)
                .format("%Y-%m-%d")
                .to_string();
            store_recommendation(&today, &media, true);
        }
    }
    let current = state
        .anime
        .read(|data| data.recommendation.clone())
        .map(|item| recommendation_json(&item))
        .unwrap_or(Value::Null);
    ok(json!({ "current": current }))
}

fn publications_endpoint(ctx: &GuildContext) -> Response {
    let _ = ctx;
    let mut list = state()
        .anime
        .read(|data| data.publications.clone());
    list.sort_by_key(|a| std::cmp::Reverse(a.published_at));
    list.truncate(100);
    let items: Vec<Value> = list.iter().map(publication_json).collect();
    ok(json!({ "items": items }))
}

async fn retry_publication(ctx: &GuildContext, body: &Bytes) -> Response {
    if !ctx.has(security::CONFIG_MANAGE) {
        return error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Brak uprawnien do ponowienia publikacji.",
        );
    }
    let payload = parse_json_object_lenient(body);
    let id = payload
        .as_ref()
        .filter(|value| has(value, "id"))
        .map(|value| str_of(value, "id", ""))
        .unwrap_or_default();
    if id.trim().is_empty() {
        return error(
            StatusCode::BAD_REQUEST,
            "validation_error",
            "Brak ID publikacji.",
        );
    }
    let result = match crate::runtime::context() {
        Some(runtime) => {
            crate::commands::anime::scheduler_publish(runtime, Some(ctx.guild.id), true).await
        }
        None => no_runtime_publication(),
    };
    ok(publication_json(&result))
}

async fn preview_endpoint(query: &HashMap<String, String>) -> Response {
    let key = query
        .get("view")
        .map(|value| value.as_str())
        .unwrap_or("today");
    if !preview_views().contains(&key) {
        return error(
            StatusCode::BAD_REQUEST,
            "validation_error",
            "Nieznany widok podgladu.",
        );
    }
    let settings = state().anime.settings();
    match build_preview(key, &settings).await {
        Ok(preview) => ok(preview_json(&preview)),
        Err(message) => error(StatusCode::BAD_GATEWAY, "anilist_error", &message),
    }
}

fn preview_views() -> [&'static str; 11] {
    [
        "today",
        "tomorrow",
        "yesterday",
        "week",
        "season",
        "nextseason",
        "trending",
        "popular",
        "top",
        "recommendation",
        "search",
    ]
}

fn view_labels() -> Vec<(&'static str, &'static str)> {
    vec![
        ("today", "Dzisiaj"),
        ("tomorrow", "Jutro"),
        ("yesterday", "Wczoraj"),
        ("week", "Najblizsze 7 dni"),
        ("season", "Aktualny sezon"),
        ("nextseason", "Nadchodzacy sezon"),
        ("trending", "Trending"),
        ("popular", "Najpopularniejsze"),
        ("top", "Najwyzej oceniane"),
        ("recommendation", "Rekomendacja dnia"),
        ("search", "Wyszukiwanie"),
    ]
}

async fn action_endpoint(ctx: &GuildContext, body: &Bytes) -> Response {
    if !ctx.has(security::CONFIG_MANAGE) {
        return error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Brak uprawnien do akcji anime.",
        );
    }
    let payload = match parse_json_object(body) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let action = str_of(&payload, "action", "");
    let mut result = Map::new();
    result.insert("action".into(), json!(action));
    match action.as_str() {
        "publish" | "test-panel" => {
            let publication = match crate::runtime::context() {
                Some(runtime) => {
                    crate::commands::anime::scheduler_publish(
                        runtime,
                        Some(ctx.guild.id),
                        true,
                    )
                    .await
                }
                None => no_runtime_publication(),
            };
            let ok_value = publication.status == "success";
            result.insert("ok".into(), json!(ok_value));
            result.insert("publication".into(), publication_json(&publication));
        }
        "refresh" => {
            let publication = match crate::runtime::context() {
                Some(runtime) => crate::commands::anime::scheduler_refresh(runtime).await,
                None => no_runtime_publication(),
            };
            let ok_value = publication.status == "success";
            result.insert("ok".into(), json!(ok_value));
            result.insert("publication".into(), publication_json(&publication));
        }
        "clear-cache" => {
            anilist::clear();
            result.insert("ok".into(), json!(true));
            result.insert("aniList".into(), anilist::status());
        }
        "test-connection" => {
            let settings = state().anime.settings();
            let started = Instant::now();
            match media_query(
                1,
                1,
                "TRENDING_DESC",
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                ttl_list(&settings),
            )
            .await
            {
                Ok(page) => {
                    result.insert("ok".into(), json!(!page.items.is_empty()));
                    result.insert(
                        "latencyMs".into(),
                        json!(started.elapsed().as_millis() as i64),
                    );
                    result.insert("items".into(), json!(page.items.len()));
                }
                Err(message) => {
                    result.insert("ok".into(), json!(false));
                    result.insert("error".into(), json!(message));
                }
            }
        }
        "preview" => {
            let settings = state().anime.settings();
            match build_preview("today", &settings).await {
                Ok(preview) => {
                    result.insert("ok".into(), json!(true));
                    result.insert("title".into(), json!(preview.title.clone()));
                    result.insert("stats".into(), json!(preview.stats.clone()));
                    result.insert("total".into(), json!(preview.total));
                }
                Err(message) => {
                    result.insert("ok".into(), json!(false));
                    result.insert("error".into(), json!(message));
                }
            }
        }
        _ => {
            return error(
                StatusCode::BAD_REQUEST,
                "validation_error",
                &format!("Nieznana akcja: {action}"),
            );
        }
    }
    ok(Value::Object(result))
}

async fn test_notification_endpoint(ctx: &GuildContext) -> Response {
    if !ctx.has(security::CONFIG_MANAGE) {
        return error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Brak uprawnien do testu powiadomien.",
        );
    }
    let sent = match crate::runtime::context() {
        Some(runtime) => match ctx.member_id().parse::<u64>() {
            Ok(user_id) => {
                crate::commands::anime::send_test_notification(runtime, user_id).await
            }
            Err(_) => false,
        },
        None => false,
    };
    let message = if sent {
        "Wyslano test na DM."
    } else {
        "Nie mozna wyslac DM - sprawdz ustawienia prywatnosci."
    };
    ok(json!({
        "ok": sent,
        "message": message,
    }))
}
