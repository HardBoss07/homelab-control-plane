//! F-25: wizard hint copy must reference actions that exist in the console.

use std::sync::Arc;

use anyhow::Result;
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use homelab_tests::TestEnv;
use tower::ServiceExt;

use super::common::{ImageDeployer, app, context};

async fn asset(app: &Router, path: &str) -> Result<String> {
    let response = app
        .clone()
        .oneshot(Request::builder().uri(path).body(Body::empty())?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    Ok(String::from_utf8(body.to_vec())?)
}

#[tokio::test]
async fn auto_deploy_hint_references_available_console_actions() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let fields = asset(&app, "/js/wizard/data-fields.js").await?;
    assert!(
        fields.contains("use Start on the stack row or run Apply from the Apply panel"),
        "auto_deploy hint must name actions that exist in the console"
    );
    assert!(
        !fields.contains("run Deploy from the Stacks panel"),
        "auto_deploy hint must not reference the removed Deploy action"
    );
    Ok(())
}

#[tokio::test]
async fn backup_hook_hint_matches_autofill_behavior() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let fields = asset(&app, "/js/wizard/data-fields.js").await?;
    assert!(
        fields.contains(
            "it is filled automatically; use the button above to restore it after editing"
        ),
        "backup-hook hint must describe the automatic prefill"
    );
    assert!(
        !fields.contains("a button above fills this field with it"),
        "backup-hook hint must not contradict unconditional prefill"
    );
    Ok(())
}

#[tokio::test]
async fn volume_mapping_hint_describes_row_editor() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let fields = asset(&app, "/js/wizard/data-fields.js").await?;
    assert!(
        fields.contains("Use the row editor below to add mappings"),
        "volume-mapping hint must describe the row editor"
    );
    assert!(
        !fields.contains("One mapping per line"),
        "volume-mapping hint must not describe a raw textarea"
    );
    Ok(())
}
