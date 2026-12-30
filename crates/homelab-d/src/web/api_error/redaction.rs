//! Redaction for error messages shared by JSON responses and server logs.
//!
//! Bare 32+ character hex runs, age keys and recipients, and high-entropy
//! base64-like tokens are masked. Context-qualified diagnostic hex values
//! such as `sha256:<hex>`, Restic `data/<2hex>/<64hex>`, `index/<hex>`,
//! `snapshots/<hex>`, `snapshot <hex>`, and `pack <hex>` stay readable.

const REDACTED: &str = "<redacted>";
const MIN_HEX_SECRET_LEN: usize = 32;
const MIN_BASE64_SECRET_LEN: usize = 32;
const MIN_AGE_RECIPIENT_LEN: usize = 12;
const MIN_BASE64_ENTROPY: f64 = 3.5;
const AGE_BLOCK_BEGIN: &str = "-----BEGIN AGE ENCRYPTED FILE-----";
const AGE_BLOCK_END: &str = "-----END AGE ENCRYPTED FILE-----";

/// Redacts sensitive tokens in one error message.
pub(super) fn redact_sensitive(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut index = 0;
    while index < message.len() {
        let Some(ch) = message[index..].chars().next() else {
            break;
        };
        if message[index..].starts_with(AGE_BLOCK_BEGIN)
            && let Some(end_offset) = message[index..].find(AGE_BLOCK_END)
        {
            out.push_str(REDACTED);
            index += end_offset + AGE_BLOCK_END.len();
            continue;
        }
        if is_token_char(ch) {
            let start = index;
            index += ch.len_utf8();
            while let Some(next) = message[index..].chars().next() {
                if !is_token_char(next) {
                    break;
                }
                index += next.len_utf8();
            }
            write_token(&message[start..index], &mut out);
        } else {
            out.push(ch);
            index += ch.len_utf8();
        }
    }
    out
}

fn is_token_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '+' | '/' | '=' | '_' | '-')
}

fn write_token(token: &str, out: &mut String) {
    if is_age_secret_key(token) || is_age_recipient(token) {
        out.push_str(REDACTED);
        return;
    }
    if is_restic_diagnostic_token(token) {
        out.push_str(token);
        return;
    }
    if is_hex_secret_token(token) {
        if is_qualified_hex_diagnostic(token, out) {
            out.push_str(token);
        } else {
            out.push_str(REDACTED);
        }
        return;
    }
    if looks_like_base64_secret(token) {
        out.push_str(REDACTED);
    } else {
        out.push_str(token);
    }
}

fn is_age_secret_key(token: &str) -> bool {
    token.strip_prefix("AGE-SECRET-KEY-").is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
    })
}

fn is_age_recipient(token: &str) -> bool {
    token.strip_prefix("age1").is_some_and(|rest| {
        rest.len() + 4 >= MIN_AGE_RECIPIENT_LEN
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    })
}

fn is_hex_run(token: &str) -> bool {
    !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn is_hex_secret_token(token: &str) -> bool {
    token.len() >= MIN_HEX_SECRET_LEN && is_hex_run(token)
}

fn is_restic_diagnostic_token(token: &str) -> bool {
    let segments: Vec<&str> = token
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    let Some(last) = segments.last() else {
        return false;
    };
    if !is_hex_run(last) || !(32..=64).contains(&last.len()) {
        return false;
    }
    let Some(previous) = segments
        .len()
        .checked_sub(2)
        .and_then(|index| segments.get(index))
    else {
        return false;
    };
    if *previous == "index" || *previous == "snapshots" {
        return true;
    }
    previous.len() == 2
        && is_hex_run(previous)
        && segments
            .len()
            .checked_sub(3)
            .and_then(|index| segments.get(index))
            .is_some_and(|segment| *segment == "data")
}

fn is_qualified_hex_diagnostic(token: &str, out: &str) -> bool {
    if token.len() >= MIN_HEX_SECRET_LEN && ends_with_ascii_case_insensitive(out, "sha256:") {
        return true;
    }
    if (8..=64).contains(&token.len()) && out.ends_with("snapshot ") {
        return true;
    }
    (32..=64).contains(&token.len()) && out.ends_with("pack ")
}

fn ends_with_ascii_case_insensitive(text: &str, suffix: &str) -> bool {
    text.len() >= suffix.len()
        && text.as_bytes()[text.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
}

fn looks_like_base64_secret(token: &str) -> bool {
    if token.len() < MIN_BASE64_SECRET_LEN {
        return false;
    }
    if matches!(token.as_bytes().first(), Some(b'/' | b'.' | b'-'))
        || token.contains("://")
        || token.contains("..")
    {
        return false;
    }
    let mut has_lower = false;
    let mut has_upper = false;
    let mut has_digit = false;
    let mut has_symbol = false;
    for byte in token.bytes() {
        match byte {
            b'a'..=b'z' => has_lower = true,
            b'A'..=b'Z' => has_upper = true,
            b'0'..=b'9' => has_digit = true,
            b'+' | b'/' | b'=' | b'-' | b'_' => has_symbol = true,
            _ => return false,
        }
    }
    let classes =
        u8::from(has_lower) + u8::from(has_upper) + u8::from(has_digit) + u8::from(has_symbol);
    if classes < 3 {
        return false;
    }
    if token.contains('/')
        && !token
            .bytes()
            .any(|byte| matches!(byte, b'+' | b'=' | b'_' | b'-'))
    {
        return false;
    }
    shannon_entropy(token) >= MIN_BASE64_ENTROPY
}

fn shannon_entropy(token: &str) -> f64 {
    let mut counts = [0_usize; 256];
    for &byte in token.as_bytes() {
        counts[byte as usize] += 1;
    }
    let len = token.len() as f64;
    let mut entropy = 0.0;
    for count in counts {
        if count > 0 {
            let probability = count as f64 / len;
            entropy -= probability * probability.log2();
        }
    }
    entropy
}
