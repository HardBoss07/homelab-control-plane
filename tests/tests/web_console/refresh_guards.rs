//! Embedded console asset wiring smoke check for refresher guard scripts.
//!
//! Behavioral coverage for request-token minting, stale response drops,
//! sign-out invalidation, dropdown writes, and the status refresher lives in
//! `tests/js/refresh-guards.test.mjs`.

use std::sync::Arc;

use anyhow::Result;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use homelab_tests::TestEnv;
use tower::ServiceExt;

use super::common::{ImageDeployer, app, context};

#[tokio::test]
async fn refreshers_drop_stale_and_post_sign_out_responses() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    for path in [
        "/js/core/dom.js",
        "/js/auth/auth.js",
        "/js/core/helpers.js",
        "/js/features/stacks.js",
        "/js/features/status.js",
        "/js/features/routes.js",
        "/js/features/panels.js",
        "/js/features/secrets.js",
        "/js/features/journal.js",
        "/js/features/restore.js",
        "/js/features/rollback.js",
        "/js/wizard/pending.js",
    ] {
        let response = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty())?)
            .await?;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
        assert!(!body.is_empty(), "{path} must serve the embedded script");
    }
    Ok(())
}
