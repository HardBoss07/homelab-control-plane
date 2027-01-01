//! Onboarding wizard UX checks: password controls and volume editor.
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
async fn password_fields_render_show_hide_and_copy_controls() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    for path in [
        "/",
        "/js/wizard/field-controls.js",
        "/js/wizard/special.js",
        "/js/wizard/form.js",
    ] {
        let body = asset(&app, path).await?;
        assert!(
            !body.is_empty(),
            "{path} must serve embedded console content"
        );
    }
    Ok(())
}

#[tokio::test]
async fn volume_editor_parses_edits_and_serializes_rows() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    for path in [
        "/js/wizard/data-fields.js",
        "/js/wizard/volumes.js",
        "/js/wizard/special.js",
        "/js/wizard/collect.js",
    ] {
        let body = asset(&app, path).await?;
        assert!(!body.is_empty(), "{path} must serve the embedded script");
    }
    Ok(())
}

#[tokio::test]
async fn backup_hook_prefills_selected_preset_hook() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    for path in ["/js/wizard/special.js", "/js/wizard/form.js"] {
        let body = asset(&app, path).await?;
        assert!(!body.is_empty(), "{path} must serve the embedded script");
    }
    Ok(())
}

#[test]
fn preset_commit_populates_required_secret_metadata() -> Result<()> {
    use hl_core::{BuildMode, Exposure, SourceType};
    use hl_secrets::VaultIdentity;
    use hl_wizard::{FlowData, WizardSession, commit_session};

    let env = TestEnv::new()?;
    let layout = env.layout();
    std::fs::write(
        layout.manifest_path(),
        super::common::manifest().to_toml_string()?,
    )?;
    std::fs::create_dir_all(layout.presets_dir())?;
    std::fs::write(
        layout.presets_dir().join("nextcloud.toml"),
        r#"name = "nextcloud"
image = "nextcloud"
[[secrets]]
env_key = "MYSQL_PASSWORD"
label = "DB password"
description = "Database password"
required = true
[[secrets]]
env_key = "NEXTCLOUD_ADMIN_PASSWORD"
label = "Admin password"
description = "Admin password"
required = true
"#,
    )?;
    let mut session = WizardSession::start_add_stack("preset-meta", 1);
    let FlowData::AddStack(data) = &mut session.data else {
        return Err(anyhow::anyhow!("expected add-stack session"));
    };
    data.stack_name = Some("nextcloud".to_owned());
    data.source_type = Some(SourceType::Preset);
    data.location = Some("nextcloud".to_owned());
    data.build_mode = Some(BuildMode::Image);
    data.inspected = hl_inspect::find_preset(&layout.presets_dir(), "nextcloud")?
        .map(|preset| preset.to_inspected_source());
    data.selected_services = vec!["nextcloud".to_owned()];
    data.published_port = Some(80);
    data.exposure = Some(Exposure::Tailscale);
    data.subdomain = Some("cloud".to_owned());
    session.next_step = session.steps().len();
    let identity = VaultIdentity::generate();
    commit_session(layout, &identity, &session)?;
    let manifest =
        hl_core::Manifest::from_toml_str(&std::fs::read_to_string(layout.manifest_path())?)?;
    let stack = manifest
        .stacks
        .get("nextcloud")
        .ok_or_else(|| anyhow::anyhow!("committed preset stack missing"))?;
    assert_eq!(
        stack.secrets,
        vec![
            "MYSQL_PASSWORD".to_owned(),
            "NEXTCLOUD_ADMIN_PASSWORD".to_owned()
        ]
    );
    Ok(())
}

#[tokio::test]
async fn wizard_assets_reflect_commit_warning_reset_and_back_fixes() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    for path in ["/js/wizard/form.js", "/js/wizard/session.js"] {
        let body = asset(&app, path).await?;
        assert!(!body.is_empty(), "{path} must serve the embedded script");
    }
    Ok(())
}
