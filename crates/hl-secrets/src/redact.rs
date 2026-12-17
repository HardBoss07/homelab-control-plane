//! Shared redaction engine for secret material in text and JSON payloads.

use hl_core::MIN_REDACTABLE_SECRET_LEN;
use regex::Regex;
use serde_json::Value;
use zeroize::Zeroizing;

/// Replacement marker used for every detected secret.
pub const REDACTED: &str = "[REDACTED]";

/// Keyword fragments that trigger masking of `KEY=value` assignments.
const SENSITIVE: [&str; 8] = [
    "PASSWORD",
    "PASSWD",
    "TOKEN",
    "SECRET",
    "API_KEY",
    "APIKEY",
    "PRIVATE_KEY",
    "CREDENTIAL",
];

const ARMORED_AGE: &str =
    r"(?s)-----BEGIN AGE ENCRYPTED FILE-----.*?-----END AGE ENCRYPTED FILE-----";
const AGE_SECRET_KEY: &str = r"AGE-SECRET-KEY-[0-9A-Z]+";

/// Collects known secret values and replaces them in arbitrary text.
#[derive(Debug, Clone, Default)]
pub struct Redactor {
    secrets: Vec<Zeroizing<String>>,
    armored: Option<Regex>,
    secret_key: Option<Regex>,
    mask_assignments: bool,
}

impl Redactor {
    /// Creates an empty redactor with no pattern based filtering.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Enables age-armored block and `AGE-SECRET-KEY` pattern masks.
    #[must_use]
    pub fn with_age_patterns(mut self) -> Self {
        self.armored = Regex::new(ARMORED_AGE).ok();
        self.secret_key = Regex::new(AGE_SECRET_KEY).ok();
        self
    }

    /// Enables masking of sensitive `KEY=value` assignments.
    #[must_use]
    pub fn with_assignment_masking(mut self) -> Self {
        self.mask_assignments = true;
        self
    }

    /// Registers one secret value for replacement.
    pub fn add_secret(&mut self, value: impl Into<String>) {
        let raw = Zeroizing::new(value.into());
        let trimmed = raw.trim();
        if trimmed.len() < MIN_REDACTABLE_SECRET_LEN || trimmed == REDACTED {
            return;
        }
        if self.secrets.iter().any(|seen| seen.as_str() == trimmed) {
            return;
        }
        self.secrets.push(Zeroizing::new(trimmed.to_owned()));
        self.secrets
            .sort_by_key(|secret| std::cmp::Reverse(secret.len()));
    }

    /// Returns the number of registered literal secrets.
    #[must_use]
    pub fn secret_count(&self) -> usize {
        self.secrets.len()
    }

    /// Replaces every known secret, plus any enabled pattern masks, in `input`.
    #[must_use]
    pub fn redact(&self, input: &str) -> String {
        let mut output = input.to_owned();
        for secret in &self.secrets {
            if output.contains(secret.as_str()) {
                output = output.replace(secret.as_str(), REDACTED);
            }
        }
        if let Some(pattern) = &self.armored {
            output = pattern.replace_all(&output, REDACTED).into_owned();
        }
        if let Some(pattern) = &self.secret_key {
            output = pattern.replace_all(&output, REDACTED).into_owned();
        }
        if self.mask_assignments {
            output = mask_assignments(&output);
        }
        output
    }

    /// Recursively redacts every string in a JSON value.
    pub fn redact_value(&self, value: &mut Value) {
        match value {
            Value::String(text) => {
                *text = self.redact(text);
            }
            Value::Array(items) => {
                for item in items {
                    self.redact_value(item);
                }
            }
            Value::Object(map) => {
                for item in map.values_mut() {
                    self.redact_value(item);
                }
            }
            _ => {}
        }
    }
}

fn mask_assignments(input: &str) -> String {
    input
        .split(' ')
        .map(mask_assignment)
        .collect::<Vec<_>>()
        .join(" ")
}

fn mask_assignment(token: &str) -> String {
    let Some((key, value)) = token.split_once('=') else {
        return token.to_owned();
    };
    if value.is_empty() {
        return token.to_owned();
    }
    let upper = key.to_ascii_uppercase();
    if SENSITIVE.iter().any(|marker| upper.contains(marker)) {
        format!("{key}={REDACTED}")
    } else {
        token.to_owned()
    }
}
