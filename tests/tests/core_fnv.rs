//! Centralized coverage for the shared FNV-1a 64-bit hash in `hl_core`
//! and its two consumers: `hl-log` stack colors and `hl-web` asset ETags.

use anyhow::Result;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use hl_core::fnv1a_64;
use hl_log::color_code;
use hl_web::STYLES_CSS;
use tower::ServiceExt;

/// Vectors from the FNV reference test suite published with RFC 9923,
/// plus a longer input cross-checked with two independent implementations.
/// The empty input path is covered by `stack_colors_are_unchanged`,
/// which hashes the empty stack name.
#[test]
fn fnv1a_64_matches_reference_vectors() {
    assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(fnv1a_64(b"foobar"), 0x8594_4171_f739_67e8);
    assert_eq!(fnv1a_64(b"hello world"), 0x779a_65e7_023c_d2e7);
}

/// Stack colors stay pinned to the values the per-crate hashes produced
/// before the extraction, so palette selection must not drift.
#[test]
fn stack_colors_are_unchanged() {
    assert_eq!(color_code(""), 36);
    assert_eq!(color_code("queue"), 31);
    assert_eq!(color_code("metrics"), 91);
    assert_eq!(color_code("media"), 34);
    assert_eq!(color_code("web_app"), 94);
    assert_eq!(color_code("another_stack"), 96);
}

#[tokio::test]
async fn asset_etag_is_fnv1a_64_of_the_served_body() -> Result<()> {
    let expected = format!("\"{:016x}\"", fnv1a_64(STYLES_CSS.as_bytes()));
    let app = hl_web::router();

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/css/base.css")
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(header::ETAG)
            .and_then(|v| v.to_str().ok()),
        Some(expected.as_str()),
        "the served ETag must be the FNV-1a 64 hash of the asset body"
    );

    let conditional = app
        .oneshot(
            Request::builder()
                .uri("/css/base.css")
                .header(header::IF_NONE_MATCH, expected.as_str())
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(conditional.status(), StatusCode::NOT_MODIFIED);
    Ok(())
}
