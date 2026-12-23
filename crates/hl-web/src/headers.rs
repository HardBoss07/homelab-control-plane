//! Security headers and compile-time ETag validation for console responses.

use axum::http::{HeaderMap, HeaderValue, header};

const COOP: header::HeaderName = header::HeaderName::from_static("cross-origin-opener-policy");
const CORP: header::HeaderName = header::HeaderName::from_static("cross-origin-resource-policy");
const PERMISSIONS_POLICY: header::HeaderName =
    header::HeaderName::from_static("permissions-policy");

pub(crate) const ETAG_LEN: usize = 18;

pub(crate) fn csp_header(nonce: &str) -> Option<HeaderValue> {
    let csp = format!(
        "default-src 'none'; style-src 'self' 'nonce-{nonce}'; \
         script-src 'self' 'nonce-{nonce}'; connect-src 'self'; img-src 'self' data:; \
         object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    );
    HeaderValue::from_str(&csp).ok()
}

pub(crate) fn asset_headers(headers: &mut HeaderMap, etag: Option<HeaderValue>) {
    if let Some(tag) = etag {
        headers.insert(header::ETAG, tag);
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-cache"),
        );
    } else {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(CORP, HeaderValue::from_static("same-origin"));
}

pub(crate) fn secure_headers(headers: &mut HeaderMap) {
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(COOP, HeaderValue::from_static("same-origin"));
    headers.insert(CORP, HeaderValue::from_static("same-origin"));
    headers.insert(
        PERMISSIONS_POLICY,
        HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=(), usb=()"),
    );
}

pub(crate) fn etag_matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .any(|candidate| {
            candidate == "*" || candidate.strip_prefix("W/").unwrap_or(candidate) == etag
        })
}

pub(crate) const fn etag_bytes(bytes: &[u8]) -> [u8; ETAG_LEN] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let hash = fnv1a_64(bytes);
    let mut out = [b'"'; ETAG_LEN];
    let mut i = 0;
    while i < 16 {
        let shift = (15 - i) * 4;
        out[1 + i] = HEX[((hash >> shift) & 0xf) as usize];
        i += 1;
    }
    out
}

const fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        i += 1;
    }
    hash
}
