//! Quote-aware `.env` reader that mirrors `hl_secrets::escape_env_value`.

const PROTECTED_KEYS: [&str; 2] = ["STAGING_DIR", "COMPOSE_PROJECT_NAME"];

/// Parses rendered `.env` text into key-value pairs, preserving quoted content.
pub fn parse_env(text: &str) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    let mut line = String::new();
    let mut quote: Option<char> = None;
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        match quote {
            Some(active) => {
                line.push(character);
                if active == '"' && character == '\\' {
                    if let Some(escaped) = characters.next() {
                        line.push(escaped);
                    }
                } else if character == active {
                    quote = None;
                }
            }
            None => match character {
                '\'' | '"' => {
                    quote = Some(character);
                    line.push(character);
                }
                '\n' => {
                    parse_line(&line, &mut entries);
                    line.clear();
                }
                _ => line.push(character),
            },
        }
    }
    parse_line(&line, &mut entries);
    entries
}

fn parse_line(line: &str, entries: &mut Vec<(String, String)>) {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return;
    }
    let Some((key, value)) = line.split_once('=') else {
        return;
    };
    let key = key.trim();
    if key.is_empty() || PROTECTED_KEYS.contains(&key) {
        return;
    }
    entries.push((key.to_owned(), parse_value(value.trim())));
}

fn parse_value(value: &str) -> String {
    if value.len() >= 2 && value.starts_with('\'') && value.ends_with('\'') {
        return value[1..value.len() - 1].to_owned();
    }
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        return unescape(&value[1..value.len() - 1]);
    }
    value.to_owned()
}

fn unescape(value: &str) -> String {
    let mut result = String::new();
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            result.push(character);
            continue;
        }
        match characters.next() {
            Some('n') => result.push('\n'),
            Some('r') => result.push('\r'),
            Some('t') => result.push('\t'),
            Some('"') => result.push('"'),
            Some('\\') => result.push('\\'),
            Some('$') => result.push('$'),
            Some(other) => {
                result.push('\\');
                result.push(other);
            }
            None => result.push('\\'),
        }
    }
    result
}
