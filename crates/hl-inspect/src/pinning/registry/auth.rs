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
    for parameter in parameters.split(',') {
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

/// Builds the anonymous token endpoint request for one challenge.
pub(crate) fn token_request(challenge: &BearerChallenge) -> HttpRequest {
    let mut url = challenge.realm.clone();
    let mut separator = if url.contains('?') { '&' } else { '?' };
    if let Some(service) = challenge.service.as_deref() {
        url.push(separator);
        url.push_str("service=");
        url.push_str(service);
        separator = '&';
    }
    if let Some(scope) = challenge.scope.as_deref() {
        url.push(separator);
        url.push_str("scope=");
        url.push_str(scope);
    }
    HttpRequest {
        url,
        headers: vec![("Accept".to_owned(), "application/json".to_owned())],
    }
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
