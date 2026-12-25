//! Origin and Fetch Metadata checks guarding cookie-authenticated mutations.
//!
//! Bearer tokens are immune to cross-site requests because browsers cannot
//! attach an `Authorization` header without a CORS preflight. Session
//! cookies ride along on cross-site subresource requests unless the
//! `SameSite=Strict` attribute stops them, so every mutating request that
//! relies on the cookie gets an explicit origin verdict here. No request
//! header value is ever logged.

use axum::http::{HeaderMap, HeaderValue, Method, header};

/// True for methods that change state and therefore require the CSRF check.
pub(crate) fn is_mutating(method: &Method) -> bool {
    matches!(
        *method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    )
}

/// Returns true when a cookie-authenticated mutating request must be
/// rejected as cross-origin or mismatched.
///
/// Rules, in order:
/// 1. Non-mutating methods always pass.
/// 2. A `Sec-Fetch-Site` header, when present, must be exactly `same-origin`
///    (case-insensitive). `same-site`, `cross-site`, and `none` are rejected.
/// 3. An `Origin` header, when present, must not be `null` and its
///    scheme-qualified host with default port removed must equal the request
///    `Host` header. A missing or malformed `Host` is rejected.
/// 4. When neither header is present the request passes; `SameSite=Strict`
///    already blocks browser cross-site sends and non-browser clients are
///    not a CSRF vector.
pub(crate) fn rejects_cookie_mutation(method: &Method, headers: &HeaderMap) -> bool {
    if !is_mutating(method) {
        return false;
    }
    if let Some(site) = headers.get("sec-fetch-site") {
        let same_origin = site
            .to_str()
            .is_ok_and(|value| value.eq_ignore_ascii_case("same-origin"));
        if !same_origin {
            return true;
        }
    }
    if let Some(origin) = headers.get("origin") {
        return !origin_matches_host(origin, headers.get(header::HOST));
    }
    false
}

/// Compares an `Origin` header against the request `Host` header after
/// lowercasing and dropping default ports (`:80` for http, `:443` for https).
fn origin_matches_host(origin: &HeaderValue, host: Option<&HeaderValue>) -> bool {
    let Some(host_raw) = host.and_then(|value| value.to_str().ok()) else {
        return false;
    };
    let Ok(origin_raw) = origin.to_str() else {
        return false;
    };
    if origin_raw.eq_ignore_ascii_case("null") {
        return false;
    }
    let Some((scheme, rest)) = origin_raw.split_once("://") else {
        return false;
    };
    let authority: String = rest
        .chars()
        .take_while(|character| !matches!(character, '/' | '?' | '#'))
        .collect();
    let default_port = match scheme.to_ascii_lowercase().as_str() {
        "http" => ":80",
        "https" => ":443",
        _ => "",
    };
    normalize(&authority, default_port) == normalize(host_raw.trim(), default_port)
}

fn normalize(value: &str, default_port: &str) -> String {
    let lowered = value.to_ascii_lowercase();
    match default_port {
        "" => lowered,
        port => lowered.strip_suffix(port).unwrap_or(&lowered).to_owned(),
    }
}
