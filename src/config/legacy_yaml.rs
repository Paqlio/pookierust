use serde_json::{Map, Number, Value};

struct Line {
    indent: usize,
    text: String,
}

pub fn parse(text: &str) -> Value {
    let mut lines = Vec::new();
    for raw in text.lines() {
        let without_comment = strip_comment(raw);
        let trimmed = without_comment.trim();
        if trimmed.is_empty() {
            continue;
        }
        let indent = raw.chars().take_while(|c| *c == ' ').count();
        lines.push(Line {
            indent,
            text: trimmed.to_string(),
        });
    }
    if lines.is_empty() {
        return Value::Object(Map::new());
    }
    let first_indent = lines[0].indent;
    let mut index = 0;
    parse_block(&lines, &mut index, first_indent)
}

fn parse_block(lines: &[Line], index: &mut usize, indent: usize) -> Value {
    if *index >= lines.len() {
        return Value::Object(Map::new());
    }
    let first = &lines[*index];
    if first.indent == indent && first.text.starts_with('-') {
        return parse_list(lines, index, indent);
    }
    let mut map = Map::new();
    while *index < lines.len() {
        let line = &lines[*index];
        if line.indent != indent || line.text.starts_with('-') {
            break;
        }
        let Some(colon) = find_colon(&line.text) else {
            *index += 1;
            continue;
        };
        let key = unquote(line.text[..colon].trim());
        let rest = line.text[colon + 1..].trim().to_string();
        *index += 1;
        let value = if rest.is_empty() {
            if *index < lines.len() && lines[*index].indent > indent {
                let next_indent = lines[*index].indent;
                parse_block(lines, index, next_indent)
            } else {
                Value::Object(Map::new())
            }
        } else {
            scalar(&rest)
        };
        map.insert(key, value);
    }
    Value::Object(map)
}

fn parse_list(lines: &[Line], index: &mut usize, indent: usize) -> Value {
    let mut list = Vec::new();
    while *index < lines.len() {
        let line = &lines[*index];
        if line.indent != indent || !line.text.starts_with('-') {
            break;
        }
        let value = if line.text.len() > 1 {
            line.text[1..].trim().to_string()
        } else {
            String::new()
        };
        *index += 1;
        if value.is_empty() && *index < lines.len() && lines[*index].indent > indent {
            let next_indent = lines[*index].indent;
            list.push(parse_block(lines, index, next_indent));
        } else {
            list.push(scalar(&value));
        }
    }
    Value::Array(list)
}

fn scalar(value: &str) -> Value {
    if value == "[]" {
        return Value::Array(Vec::new());
    }
    if value == "{}" {
        return Value::Object(Map::new());
    }
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        let inner = &value[1..value.len() - 1];
        return Value::String(
            inner
                .replace("\\\"", "\"")
                .replace("\\\\", "\\")
                .replace("\\n", "\n"),
        );
    }
    if value.len() >= 2 && value.starts_with('\'') && value.ends_with('\'') {
        return Value::String(value[1..value.len() - 1].replace("''", "'"));
    }
    if value.eq_ignore_ascii_case("true") {
        return Value::Bool(true);
    }
    if value.eq_ignore_ascii_case("false") {
        return Value::Bool(false);
    }
    if value.eq_ignore_ascii_case("null") || value == "~" {
        return Value::Null;
    }
    if let Ok(integer) = value.parse::<i64>() {
        return Value::Number(Number::from(integer));
    }
    if let Ok(float) = value.parse::<f64>()
        && value.contains('.')
        && let Some(number) = Number::from_f64(float)
    {
        return Value::Number(number);
    }
    Value::String(value.to_string())
}

fn strip_comment(line: &str) -> &str {
    let chars: Vec<char> = line.chars().collect();
    let mut single = false;
    let mut double = false;
    for (index, ch) in chars.iter().enumerate() {
        match ch {
            '\'' if !double => single = !single,
            '"' if !single => double = !double,
            '#' if !single && !double && (index == 0 || chars[index - 1].is_whitespace()) => {
                let byte_index: usize = chars[..index].iter().map(|c| c.len_utf8()).sum();
                return &line[..byte_index];
            }
            _ => {}
        }
    }
    line
}

fn find_colon(line: &str) -> Option<usize> {
    let mut single = false;
    let mut double = false;
    for (index, ch) in line.char_indices() {
        match ch {
            '\'' if !double => single = !single,
            '"' if !single => double = !double,
            ':' if !single && !double => return Some(index),
            _ => {}
        }
    }
    None
}

fn unquote(value: &str) -> String {
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        return value[1..value.len() - 1].to_string();
    }
    if value.len() >= 2 && value.starts_with('\'') && value.ends_with('\'') {
        return value[1..value.len() - 1].replace("''", "'");
    }
    value.to_string()
}
