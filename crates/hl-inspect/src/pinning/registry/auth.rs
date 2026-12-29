//! Anonymous OCI Bearer challenge parsing and token request helpers.

use crate::pinning::transport::HttpRequest;

/// Parsed `WWW-Authenticate: Bearer` challenge from an OCI registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BearerChallenge {
    pub(crate) realm: String,
    pub(crate) service: Option<String>,
    pub(crate) scope: Option<String>,
}

/// Parses a Bearer challenge header, returning `None` for other schemes.
pub(crate) fn parse_bearer_challenge(header: &str) -> Option<BearerChallenge> {
    let trimmed = header.trim();
    let (scheme, parameters) = trimmed.split_once(char::is_whitespace)?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let mut realm = None;
    let mut service = None;
    let mut scope = None;
    for parameter in split_parameters(parameters) {
        let Some((name, value)) = parameter.trim().split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"').to_owned();
        if value.is_empty() {
            continue;
        }
        match name.trim().to_ascii_lowercase().as_str() {
            "realm" => realm = Some(value),
            "service" => service = Some(value),
            "scope" => scope = Some(value),
            _ => {}
        }
    }
    Some(BearerChallenge {
        realm: realm?,
        service,
        scope,
    })
}

fn split_parameters(parameters: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    let mut escaped = false;
    for (index, character) in parameters.char_indices() {
        if quoted {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                quoted = false;
            }
        } else if character == '"' {
            quoted = true;
        } else if character == ',' {
            parts.push(&parameters[start..index]);
            start = index + 1;
        }
    }
    parts.push(&parameters[start..]);
    parts
}

/// Builds the anonymous token endpoint request for one challenge.
pub(crate) fn token_request(challenge: &BearerChallenge) -> HttpRequest {
    let mut url = challenge.realm.clone();
    let mut separator = if url.contains('?') { '&' } else { '?' };
    if let Some(service) = challenge.service.as_deref() {
        url.push(separator);
        url.push_str("service=");
        url.push_str(&encode_query_value(service));
        separator = '&';
    }
    if let Some(scope) = challenge.scope.as_deref() {
        url.push(separator);
        url.push_str("scope=");
        url.push_str(&encode_query_value(scope));
    }
    HttpRequest {
        url,
        headers: vec![("Accept".to_owned(), "application/json".to_owned())],
    }
}

fn encode_query_value(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut encoded = String::with_capacity(value.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'%'
            && index + 2 < bytes.len()
            && bytes[index + 1].is_ascii_hexdigit()
            && bytes[index + 2].is_ascii_hexdigit()
        {
            encoded.push('%');
            encoded.push(bytes[index + 1] as char);
            encoded.push(bytes[index + 2] as char);
            index += 3;
            continue;
        }
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
        index += 1;
    }
    encoded
}

/// Extracts the bearer token from a token endpoint JSON response body.
pub(crate) fn parse_token_response(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    ["token", "access_token"]
        .into_iter()
        .find_map(|key| value.get(key).and_then(serde_json::Value::as_str))
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
}
