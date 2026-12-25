//! Manual parsing of the hardened `hl-session` cookie.
//!
//! No cookie crate is used: the console sets `HttpOnly; SameSite=Strict;
//! Path=/` on a single opaque token, so reading one named cookie from the
//! `Cookie` header is a small, dependency-free parse. Never log the header
//! value or the extracted token.

use axum::http::{HeaderMap, HeaderValue, header};

use super::session_store::SESSION_TOKEN_LEN;

/// Name of the hardened session cookie.
pub const SESSION_COOKIE_NAME: &str = "hl-session";

/// Extracts the opaque session token from the `Cookie` header.
///
/// Returns `None` when the header is absent, malformed, or carries no
/// non-empty `hl-session` pair. The returned string is only ever used for
/// a store lookup, never logged or echoed.
pub(crate) fn session_cookie_token(headers: &HeaderMap) -> Option<String> {
    for header_value in headers.get_all(header::COOKIE) {
        let Ok(raw) = header_value.to_str() else {
            continue;
        };
        for pair in raw.split(';') {
            let mut parts = pair.splitn(2, '=');
            let name = parts.next()?.trim();
            if name != SESSION_COOKIE_NAME {
                continue;
            }
            let value = parts.next().map(str::trim).unwrap_or("");
            let unquoted = value
                .strip_prefix('"')
                .and_then(|inner| inner.strip_suffix('"'))
                .unwrap_or(value);
            if unquoted.len() == SESSION_TOKEN_LEN
                && unquoted.chars().all(|c| c.is_ascii_hexdigit())
            {
                return Some(unquoted.to_owned());
            }
        }
    }
    None
}

/// Builds the `Set-Cookie` value that grants an operator session.
///
/// The cookie is `HttpOnly` so page scripts cannot read it, `SameSite=Strict`
/// so cross-site requests never carry it, and root-path scoped. `Secure` is
/// added only when the reverse proxy signalled an HTTPS client connection, so
/// the cookie is withheld on plain-HTTP hops. `max_age_secs` is the remaining
/// session lifetime in whole seconds.
pub(crate) fn session_set_cookie(token: &str, max_age_secs: u64, https: bool) -> HeaderValue {
    let secure = if https { "; Secure" } else { "" };
    let cookie = format!(
        "{SESSION_COOKIE_NAME}={token}; Max-Age={max_age_secs}; HttpOnly; SameSite=Strict; Path=/{secure}"
    );
    // Every component is ASCII by construction, so parsing cannot fail; an
    // empty header value is the only non-panicking fallback.
    HeaderValue::from_str(&cookie).unwrap_or(HeaderValue::from_static(""))
}

/// Builds the `Set-Cookie` value that clears the operator session cookie.
///
/// The expired cookie keeps the same flags so browsers replace, rather than
/// keep, any stale value.
pub(crate) fn session_clear_cookie(https: bool) -> HeaderValue {
    let secure = if https { "; Secure" } else { "" };
    let cookie =
        format!("{SESSION_COOKIE_NAME}=; Max-Age=0; HttpOnly; SameSite=Strict; Path=/{secure}");
    HeaderValue::from_str(&cookie).unwrap_or(HeaderValue::from_static(""))
}
