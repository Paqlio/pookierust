use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, USER_AGENT};

pub const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
pub const USER_AGENT_VALUE: &str = "PookieChan/4.0 (+https://www.stridemc.pl)";

struct SafeResolver;

impl Resolve for SafeResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let normalized = host.trim().trim_end_matches('.').to_lowercase();
            if let Ok(ip) = normalized
                .trim_start_matches('[')
                .trim_end_matches(']')
                .parse::<IpAddr>()
            {
                if !is_public_ip(ip) {
                    return Err("Adres URL prowadzi do sieci prywatnej.".into());
                }
                let addrs: Addrs = Box::new(std::iter::once(SocketAddr::new(ip, 0)));
                return Ok(addrs);
            }
            if blocked_hostname(&normalized) {
                return Err("Adres URL prowadzi do sieci lokalnej.".into());
            }
            let resolved = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|err| -> Box<dyn std::error::Error + Send + Sync> { Box::new(err) })?;
            let mut addrs = Vec::new();
            for addr in resolved {
                if !is_public_ip(addr.ip()) {
                    return Err("Adres URL prowadzi do sieci prywatnej.".into());
                }
                addrs.push(addr);
            }
            if addrs.is_empty() {
                return Err("Nie udalo sie rozwiazac nazwy hosta.".into());
            }
            let addrs: Addrs = Box::new(addrs.into_iter());
            Ok(addrs)
        })
    }
}

pub fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .redirect(reqwest::redirect::Policy::none())
            .dns_resolver(Arc::new(SafeResolver))
            .user_agent(USER_AGENT_VALUE)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

fn blocked_hostname(host: &str) -> bool {
    if host.is_empty() || !host.contains('.') {
        return true;
    }
    host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".localdomain")
        || host.ends_with(".internal")
        || host.ends_with(".home")
        || host.ends_with(".lan")
        || host.ends_with(".intranet")
        || host.ends_with(".corp")
}

pub fn validate(url: &str) -> Result<reqwest::Url, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("Pusty adres URL.".into());
    }
    let parsed =
        reqwest::Url::parse(trimmed).map_err(|_| "Nieprawidlowy adres URL.".to_string())?;
    let scheme = parsed.scheme().to_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err("Dozwolone sa tylko adresy HTTP i HTTPS.".into());
    }
    if parsed.host_str().is_none() {
        return Err("Adres URL nie zawiera hosta.".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Adres URL nie moze zawierac danych logowania.".into());
    }
    let host = parsed
        .host_str()
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_lowercase();
    if let Ok(ip) = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
    {
        if !is_public_ip(ip) {
            return Err("Adres URL prowadzi do sieci prywatnej.".into());
        }
        return Ok(parsed);
    }
    if blocked_hostname(&host) {
        return Err("Adres URL prowadzi do sieci lokalnej.".into());
    }
    Ok(parsed)
}

fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

fn is_public_v4(v4: Ipv4Addr) -> bool {
    let [a, b, c, _] = v4.octets();
    if a == 0
        || a == 10
        || a == 127
        || a >= 224
        || (a == 100 && (64..=127).contains(&b))
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 168)
        || (a == 192 && b == 0 && (c == 0 || c == 2))
        || (a == 198 && (18..=19).contains(&b))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
    {
        return false;
    }
    true
}

fn is_public_v6(v6: Ipv6Addr) -> bool {
    if v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() {
        return false;
    }
    let segments = v6.segments();
    let first = segments[0];
    if segments[..6] == [0, 0, 0, 0, 0, 0xffff] {
        let v4 = Ipv4Addr::new(
            (segments[6] >> 8) as u8,
            segments[6] as u8,
            (segments[7] >> 8) as u8,
            segments[7] as u8,
        );
        return is_public_v4(v4);
    }
    if (first & 0xfe00) == 0xfc00
        || (first & 0xffc0) == 0xfe80
        || (first & 0xffc0) == 0xfec0
        || (first == 0x2001 && segments[1] == 0x0db8)
        || (first == 0x0100 && segments[1] == 0 && segments[2] == 0 && segments[3] == 0)
    {
        return false;
    }
    if segments[..6] == [0, 0, 0, 0, 0, 0] {
        let v4 = Ipv4Addr::new(
            (segments[6] >> 8) as u8,
            segments[6] as u8,
            (segments[7] >> 8) as u8,
            segments[7] as u8,
        );
        return is_public_v4(v4);
    }
    if first == 0x0064 && segments[1] == 0xff9b {
        let v4 = Ipv4Addr::new(
            (segments[6] >> 8) as u8,
            segments[6] as u8,
            (segments[7] >> 8) as u8,
            segments[7] as u8,
        );
        return is_public_v4(v4);
    }
    if first == 0x2002 {
        let v4 = Ipv4Addr::new(
            (segments[1] >> 8) as u8,
            segments[1] as u8,
            (segments[2] >> 8) as u8,
            segments[2] as u8,
        );
        return is_public_v4(v4);
    }
    true
}

async fn read_limited(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    if let Some(length) = response.content_length()
        && length > max_bytes as u64
    {
        return Err(format!("Odpowiedz przekracza limit {max_bytes} B"));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if bytes.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("Odpowiedz przekracza limit {max_bytes} B"));
        }
        bytes.extend_from_slice(chunk.as_ref());
    }
    Ok(bytes)
}

async fn send_timed(request: reqwest::RequestBuilder) -> Result<reqwest::Response, String> {
    let started = Instant::now();
    let result = request.send().await;
    crate::metrics::metrics()
        .external_http
        .record(started.elapsed());
    result.map_err(|err| err.to_string())
}

pub async fn get_bytes(url: &str, timeout: Duration, max_bytes: usize) -> Result<Vec<u8>, String> {
    let parsed = validate(url)?;
    let response = send_timed(client().get(parsed).timeout(timeout)).await?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(format!("HTTP {}", response.status()));
    }
    read_limited(response, max_bytes).await
}

pub async fn get_string(url: &str, timeout: Duration, max_bytes: usize) -> Result<String, String> {
    let bytes = get_bytes(url, timeout, max_bytes).await?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

pub async fn post_json(url: &str, json: &str, timeout: Duration) -> Result<String, String> {
    let parsed = validate(url)?;
    let response = send_timed(
        client()
            .post(parsed)
            .timeout(timeout)
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json")
            .header(USER_AGENT, USER_AGENT_VALUE)
            .body(json.to_string()),
    )
    .await?;
    let status = response.status();
    let bytes = read_limited(response, MAX_TEXT_BYTES).await?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if status != reqwest::StatusCode::OK {
        return Err(format!("HTTP {status}: {}", abbreviate(&text)));
    }
    Ok(text)
}

pub async fn post_form(url: &str, form: &str, timeout: Duration) -> Result<String, String> {
    let parsed = validate(url)?;
    let response = send_timed(
        client()
            .post(parsed)
            .timeout(timeout)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(ACCEPT, "application/json")
            .header(USER_AGENT, USER_AGENT_VALUE)
            .body(form.to_string()),
    )
    .await?;
    let status = response.status();
    let bytes = read_limited(response, MAX_TEXT_BYTES).await?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if status != reqwest::StatusCode::OK {
        return Err(format!("HTTP {status}: {}", abbreviate(&text)));
    }
    Ok(text)
}

pub async fn get_json(url: &str, bearer: &str, timeout: Duration) -> Result<String, String> {
    let parsed = validate(url)?;
    let response = send_timed(
        client()
            .get(parsed)
            .timeout(timeout)
            .header(ACCEPT, "application/json")
            .header(AUTHORIZATION, format!("Bearer {bearer}")),
    )
    .await?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(format!("HTTP {}", response.status()));
    }
    let bytes = read_limited(response, MAX_TEXT_BYTES).await?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

fn abbreviate(value: &str) -> String {
    let mut out: String = value.chars().take(300).collect();
    if value.chars().count() > 300 {
        out.push('.');
    }
    out
}
