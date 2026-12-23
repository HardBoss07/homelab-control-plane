//! Platform gating lint: flags platform conditional compilation forbidden by
//! AGENTS.md rule 9. This workspace targets Linux only.

use std::path::Path;

use anyhow::Result;

const GATE: &str = "cfg";
const CFG_ATTR: &str = "cfg_attr";
const PLATFORM_TOKENS: [&str; 2] = ["unix", "windows"];
const FAMILY_KEY: &str = "target_family";
const OS_KEY: &str = "target_os";
const OS_LINUX: &str = "linux";
const NOT_KEY: &str = "not";
const COMPILE_ERROR: &str = "compile_error";

type AttrSpan = (usize, usize, usize);

/// Flags platform gating attributes and macros forbidden by AGENTS.md rule 9.
/// A target assertion gate is compliant only when every asserted value is the
/// Linux value, which keeps the compile-time assertion gate in safe_open.rs
/// legal while blocking other platform branches.
pub fn check_platform_gating(
    path: &Path,
    content: &str,
    violations: &mut Vec<String>,
) -> Result<()> {
    let masked = mask_comment_lines(content);
    for offset in cfg_macro_offsets(&masked) {
        let line = line_number(&masked, offset);
        violations.push(format!(
            "{}:{line}: platform macro form is forbidden (AGENTS.md rule 9)",
            path.display()
        ));
    }
    for (start, keyword_end, end) in cfg_attribute_spans(&masked) {
        if let Some(reason) = attribute_reason(&masked, keyword_end, end) {
            let line = line_number(&masked, start);
            violations.push(format!(
                "{}:{line}: {reason} (AGENTS.md rule 9)",
                path.display()
            ));
        }
    }
    Ok(())
}

/// Replaces pure `//` comment lines with spaces so comments that discuss
/// platform gates never trigger the scanner while byte offsets stay stable.
fn mask_comment_lines(content: &str) -> String {
    let mut masked = String::with_capacity(content.len());
    for segment in content.split_inclusive('\n') {
        let line = segment.strip_suffix('\n').unwrap_or(segment);
        if line.trim_start().starts_with("//") {
            for byte in segment.bytes() {
                masked.push(if byte == b'\n' { '\n' } else { ' ' });
            }
        } else {
            masked.push_str(segment);
        }
    }
    masked
}

fn cfg_macro_offsets(text: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut offsets = Vec::new();
    for offset in token_offsets(text, GATE) {
        if let Some(cursor) = skip_ascii_ws(bytes, offset + GATE.len())
            && bytes.get(cursor) == Some(&b'!')
            && let Some(argument) = skip_ascii_ws(bytes, cursor + 1)
            && bytes.get(argument) == Some(&b'(')
        {
            offsets.push(offset);
        }
    }
    offsets
}

fn cfg_attribute_spans(text: &str) -> Vec<AttrSpan> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut cursor = 0;
    while let Some(relative) = text.get(cursor..).and_then(|rest| rest.find('#')) {
        let hash = cursor + relative;
        let mut bracket = hash + 1;
        if bytes.get(bracket) == Some(&b'!') {
            bracket += 1;
        }
        if bytes.get(bracket) != Some(&b'[') {
            cursor = hash + 1;
            continue;
        }
        let Some(name_start) = skip_ascii_ws(bytes, bracket + 1) else {
            break;
        };
        let name_end = ident_end(bytes, name_start);
        let name = text.get(name_start..name_end).unwrap_or("");
        if name != GATE && name != CFG_ATTR {
            cursor = hash + 1;
            continue;
        }
        let Some(close) = find_matching(bytes, bracket, b'[', b']') else {
            break;
        };
        spans.push((hash, name_end, close));
        cursor = close + 1;
    }
    spans
}

fn attribute_reason(text: &str, keyword_end: usize, end: usize) -> Option<&'static str> {
    let body = text.get(keyword_end..end).unwrap_or("");
    if PLATFORM_TOKENS
        .iter()
        .any(|token| contains_token(body, token))
    {
        return Some("platform gating attribute is forbidden");
    }
    if contains_token(body, FAMILY_KEY) {
        return Some("family gating attribute is forbidden");
    }
    if contains_token(body, OS_KEY) {
        let following = text.get(end.saturating_add(1)..).unwrap_or("").trim_start();
        let is_compile_error = following.starts_with(COMPILE_ERROR);
        if has_bad_target(body) || (has_negated_linux_target(body) && !is_compile_error) {
            return Some("target assertion does not pin the Linux value");
        }
    }
    None
}

/// Returns true when a target assertion gate does not pin the Linux value.
fn has_bad_target(text: &str) -> bool {
    for offset in token_offsets(text, OS_KEY) {
        let after = text.get(offset + OS_KEY.len()..).unwrap_or("");
        match parse_assign_value(after) {
            Some((value, _)) if value == OS_LINUX => {}
            _ => return true,
        }
    }
    false
}

/// Returns true when `not(...)` encloses a target_os Linux assertion.
fn has_negated_linux_target(text: &str) -> bool {
    let bytes = text.as_bytes();
    for offset in token_offsets(text, NOT_KEY) {
        if let Some(open) = skip_ascii_ws(bytes, offset + NOT_KEY.len())
            && bytes.get(open) == Some(&b'(')
            && let Some(close) = find_matching(bytes, open, b'(', b')')
        {
            let inner = text.get(open + 1..close).unwrap_or("");
            for inner_offset in token_offsets(inner, OS_KEY) {
                let after = inner.get(inner_offset + OS_KEY.len()..).unwrap_or("");
                if let Some((value, _)) = parse_assign_value(after)
                    && value == OS_LINUX
                {
                    return true;
                }
            }
        }
    }
    false
}

fn contains_token(text: &str, token: &str) -> bool {
    token_offsets(text, token).next().is_some()
}

fn token_offsets<'a>(text: &'a str, token: &'a str) -> impl Iterator<Item = usize> + 'a {
    let bytes = text.as_bytes();
    text.match_indices(token)
        .map(|(offset, _)| offset)
        .filter(move |offset| {
            let before = offset
                .checked_sub(1)
                .and_then(|index| bytes.get(index))
                .is_none_or(|byte| !is_ident_char(*byte));
            let after = bytes
                .get(offset + token.len())
                .is_none_or(|byte| !is_ident_char(*byte));
            before && after
        })
}

fn is_ident_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn ident_end(bytes: &[u8], start: usize) -> usize {
    let mut end = start;
    while bytes.get(end).is_some_and(|byte| is_ident_char(*byte)) {
        end += 1;
    }
    end
}

fn skip_ascii_ws(bytes: &[u8], mut index: usize) -> Option<usize> {
    while let Some(byte) = bytes.get(index) {
        if byte.is_ascii_whitespace() {
            index += 1;
        } else {
            return Some(index);
        }
    }
    None
}

fn find_matching(bytes: &[u8], open: usize, opener: u8, closer: u8) -> Option<usize> {
    let mut depth = 0usize;
    let mut index = open;
    while let Some(byte) = bytes.get(index) {
        if *byte == opener {
            depth += 1;
        } else if *byte == closer {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(index);
            }
        }
        index += 1;
    }
    None
}

fn line_number(text: &str, offset: usize) -> usize {
    text.get(..offset).map_or(1, |prefix| {
        prefix.bytes().filter(|byte| *byte == b'\n').count() + 1
    })
}

/// Parses `= "value"` after optional whitespace, returning the value and the
/// remainder after the closing quote.
fn parse_assign_value(input: &str) -> Option<(&str, &str)> {
    let input = input.trim_start();
    let input = input.strip_prefix('=')?;
    let input = input.trim_start();
    let input = input.strip_prefix('"')?;
    let end = input.find('"')?;
    let (value, remainder) = input.split_at(end);
    Some((value, &remainder[1..]))
}
