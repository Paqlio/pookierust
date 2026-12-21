use std::collections::HashMap;

use axum::body::Bytes;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Json, Response};
use serde_json::{json, Value};

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn json_response(status: StatusCode, value: Value) -> Response {
    (status, Json(value)).into_response()
}

pub fn ok(value: Value) -> Response {
    json_response(StatusCode::OK, value)
}

pub fn error(status: StatusCode, code: &str, message: &str) -> Response {
    json_response(
        status,
        json!({
            "error": {
                "code": code,
                "message": message,
            }
        }),
    )
}

pub fn field_error(
    status: StatusCode,
    code: &str,
    message: &str,
    field: &str,
    field_message: &str,
) -> Response {
    json_response(
        status,
        json!({
            "error": {
                "code": code,
                "message": message,
                "fields": { field: field_message },
            }
        }),
    )
}

pub fn forbidden() -> Response {
    error(StatusCode::FORBIDDEN, "forbidden", "Brak uprawnień.")
}

pub fn method_not_allowed(allow: Option<&str>) -> Response {
    let mut response = error(StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed", "Nieobsługiwana metoda.");
    if let Some(allow) = allow
        && let Ok(value) = HeaderValue::from_str(allow)
    {
        response.headers_mut().insert(header::ALLOW, value);
    }
    response
}

pub fn bytes_response(
    status: StatusCode,
    content_type: &str,
    data: Vec<u8>,
    headers: &[(&str, String)],
) -> Response {
    let mut response = (status, data).into_response();
    if let Ok(value) = HeaderValue::from_str(content_type) {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    for (name, value) in headers {
        if let Ok(header_value) = HeaderValue::from_str(value) {
            response
                .headers_mut()
                .insert(axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap_or(header::CONTENT_TYPE), header_value);
        }
    }
    response
}

pub fn parse_body(body: &Bytes) -> Result<Value, Response> {
    if body.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(json!({}));
    }
    serde_json::from_slice::<Value>(body)
        .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid_json", "Nieprawidłowy JSON."))
}

pub fn parse_body_object(body: &Bytes) -> Result<Value, Response> {
    let value = parse_body(body)?;
    if value.is_object() || value.is_null() {
        Ok(value)
    } else {
        Err(error(StatusCode::BAD_REQUEST, "invalid_json", "Nieprawidłowy JSON."))
    }
}

pub fn parse_query(raw: Option<&str>) -> HashMap<String, String> {
    let mut result = HashMap::new();
    let Some(raw) = raw else {
        return result;
    };
    for part in raw.split('&') {
        if part.is_empty() {
            continue;
        }
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        let key = urlencoding::decode(key).map(|v| v.into_owned()).unwrap_or_else(|_| key.to_string());
        let value = urlencoding::decode(value).map(|v| v.into_owned()).unwrap_or_else(|_| value.to_string());
        result.insert(key, value);
    }
    result
}

pub fn q<'a>(query: &'a HashMap<String, String>, key: &str, fallback: &'a str) -> &'a str {
    query.get(key).map(String::as_str).unwrap_or(fallback)
}

pub fn q_int(query: &HashMap<String, String>, key: &str, fallback: i64) -> i64 {
    query
        .get(key)
        .and_then(|value| value.trim().parse::<i64>().ok())
        .unwrap_or(fallback)
}

pub fn q_bool(query: &HashMap<String, String>, key: &str) -> bool {
    matches!(query.get(key).map(String::as_str), Some("true") | Some("1"))
}

pub fn number_value(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_u64().map(|v| v as i64))
            .or_else(|| number.as_f64().map(|v| v as i64)),
        Value::String(text) => text.trim().parse().ok(),
        Value::Bool(flag) => Some(if *flag { 1 } else { 0 }),
        _ => None,
    }
}

pub fn f64_value(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

pub fn bool_value(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(flag) => Some(*flag),
        Value::String(text) => match text.to_lowercase().as_str() {
            "true" | "1" | "yes" => Some(true),
            "false" | "0" | "no" => Some(false),
            _ => None,
        },
        Value::Number(number) => Some(number.as_i64().unwrap_or(0) != 0),
        _ => None,
    }
}

pub fn string_value(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

pub fn str_of(value: &Value, key: &str, fallback: &str) -> String {
    value
        .get(key)
        .and_then(string_value)
        .unwrap_or_else(|| fallback.to_string())
}

pub fn str_opt(value: &Value, key: &str) -> Option<String> {
    match value.get(key) {
        None | Some(Value::Null) => None,
        Some(item) => string_value(item),
    }
}

pub fn i64_of(value: &Value, key: &str, fallback: i64) -> i64 {
    value.get(key).and_then(number_value).unwrap_or(fallback)
}

pub fn i32_of(value: &Value, key: &str, fallback: i32) -> i32 {
    i64_of(value, key, fallback as i64) as i32
}

pub fn f64_of(value: &Value, key: &str, fallback: f64) -> f64 {
    value.get(key).and_then(f64_value).unwrap_or(fallback)
}

pub fn bool_of(value: &Value, key: &str, fallback: bool) -> bool {
    value.get(key).and_then(bool_value).unwrap_or(fallback)
}

pub fn has(value: &Value, key: &str) -> bool {
    value.get(key).is_some()
}

pub fn has_non_null(value: &Value, key: &str) -> bool {
    !matches!(value.get(key), None | Some(Value::Null))
}

pub fn str_list(value: &Value, key: &str) -> Vec<String> {
    let mut result = Vec::new();
    let Some(items) = value.get(key).and_then(Value::as_array) else {
        return result;
    };
    for item in items {
        if let Some(text) = string_value(item)
            && !text.trim().is_empty() && !result.contains(&text) {
                result.push(text);
            }
    }
    result
}

pub fn valid_id(value: &str) -> bool {
    let len = value.len();
    (15..=19).contains(&len) && value.bytes().all(|b| b.is_ascii_digit())
}

pub fn csv_field(value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    let mut safe = value.to_string();
    if let Some(first) = safe.chars().next()
        && "=+-@\t\r".contains(first)
    {
        safe = format!("'{safe}");
    }
    if !safe.contains(',')
        && !safe.contains('"')
        && !safe.contains('\n')
        && !safe.contains('\r')
    {
        return safe;
    }
    format!("\"{}\"", safe.replace('"', "\"\""))
}

pub fn csv_quote(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

pub fn slug(value: &str) -> String {
    let mut mapped = String::new();
    for ch in value.to_lowercase().chars() {
        let ch = if ch == 'ł' { 'l' } else { ch };
        if ch.is_ascii_alphanumeric() {
            mapped.push(ch);
        } else if !mapped.ends_with('_') {
            mapped.push('_');
        }
    }
    mapped.trim_matches('_').to_string()
}

pub fn clamp_i64(value: i64, min: i64, max: i64) -> i64 {
    value.max(min).min(max)
}

pub fn clamp_i32(value: i32, min: i32, max: i32) -> i32 {
    value.max(min).min(max)
}

pub fn clamp_f64(value: f64, min: f64, max: f64) -> f64 {
    value.max(min).min(max)
}

pub fn random_token(bytes: usize) -> String {
    use base64::Engine;
    let mut data = vec![0u8; bytes];
    for chunk in data.chunks_mut(8) {
        let value = rand::random::<u64>().to_le_bytes();
        for (index, byte) in chunk.iter_mut().enumerate() {
            *byte = value[index % 8];
        }
    }
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
}

pub fn constant_time_eq(left: &str, right: &str) -> bool {
    let a = left.as_bytes();
    let b = right.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn safe_download_name(name: &str) -> String {
    if name.trim().is_empty() {
        return "attachment.bin".to_string();
    }
    name.chars()
        .map(|ch| if matches!(ch, '\r' | '\n' | '"' | '\\' | '/') { '_' } else { ch })
        .collect()
}

pub fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn truncate_chars(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.to_string();
    }
    let mut out: String = value.chars().take(max.saturating_sub(3)).collect();
    out.push_str("...");
    out
}

pub fn truncate_suffix(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.to_string();
    }
    let mut out: String = value.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}
