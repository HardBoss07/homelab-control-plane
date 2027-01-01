//! Web wizard commit: manifest cache refresh and retryable identity failures.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use hl_core::{BuildMode, Exposure, SourceType};
use hl_inspect::{InspectedSource, ServiceInfo, SourceStrategy};
use hl_secrets::VaultIdentity;
use hl_wizard::{WizardEvent, WizardSession, save_session};
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, call, context, manifest, request, web_state};

pub(super) fn complete_add_session(env: &TestEnv, id: &str, stack_name: &str) -> Result<()> {
    let mut session = WizardSession::start_add_stack(id, homelab_d::clock::now_unix());
    let mut inspected = InspectedSource::new(SourceStrategy::ComposeRepo);
    let mut web = ServiceInfo::new("web", Some("ghcr.io/example/web:1".to_owned()));
    web.ports = vec![8080];
    inspected.services.push(web);
    session.apply_event(
        WizardEvent::SourceSelected {
            stack_name: stack_name.to_owned(),
            source_type: SourceType::Git,
            location: "https://example.com/web.git".to_owned(),
            build_mode: BuildMode::Ghcr,
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::ServicesSelected {
            inspected,
            services: vec!["web".to_owned()],
            published_port: 8080,
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::ExposureSelected {
            exposure: Exposure::Tailscale,
            subdomain: "app".to_owned(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::SecretsProvided {
            secrets: BTreeMap::new(),
        },
        None,
    )?;
    session.apply_event(WizardEvent::VolumesSelected { volumes: vec![] }, None)?;
    session.apply_event(WizardEvent::BackupHookSelected { hook: None }, None)?;
    session.apply_event(
        WizardEvent::DeploymentSelected {
            auto_deploy: true,
            branch: Some("main".to_owned()),
        },
        None,
    )?;
    save_session(env.layout(), &session)?;
    Ok(())
}

fn has_stack(body: &serde_json::Value, name: &str) -> bool {
    body["stacks"]
        .as_array()
        .is_some_and(|stacks| stacks.iter().any(|stack| stack["name"] == name))
}

#[tokio::test]
async fn commit_refreshes_manifest_for_stacks_endpoint() -> Result<()> {
    let env = TestEnv::new()?;
    std::fs::write(env.layout().manifest_path(), manifest().to_toml_string()?)?;
    hl_cli::identity::save_identity(env.layout(), &VaultIdentity::generate())?;
    complete_add_session(&env, "commit-refresh-01", "wizard_app")?;
    let state = web_state(context(&env, Arc::new(ImageDeployer::default()))?);
    let app = homelab_d::web_router(state.clone());

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/resume",
            Some("test-token"),
            Some(json!({ "id": "commit-refresh-01" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, before) = call(
        &app,
        request("GET", "/api/stacks", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert!(!has_stack(&before, "wizard_app"));

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/commit-refresh-01/commit",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["committed"], true);

    let (status, after) = call(
        &app,
        request("GET", "/api/stacks", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert!(has_stack(&after, "wizard_app"));
    assert!(
        state
            .context()
            .manifest_snapshot()
            .await
            .stacks
            .contains_key("wizard_app")
    );
    assert_eq!(state.session_secret_counts().await, (0, 0, 0));
    Ok(())
}

#[tokio::test]
async fn commit_identity_failure_keeps_session_for_retry() -> Result<()> {
    let env = TestEnv::new()?;
    std::fs::write(env.layout().manifest_path(), manifest().to_toml_string()?)?;
    let identity_path = hl_secrets::identity_path(env.layout());
    hl_cli::identity::save_identity(env.layout(), &VaultIdentity::generate())?;
    let identity_bytes = std::fs::read(&identity_path)?;
    complete_add_session(&env, "commit-retry-01", "retry_app")?;
    let state = web_state(context(&env, Arc::new(ImageDeployer::default()))?);
    let app = homelab_d::web_router(state.clone());

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/resume",
            Some("test-token"),
            Some(json!({ "id": "commit-retry-01" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{body}");

    std::fs::remove_file(&identity_path)?;
    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/commit-retry-01/commit",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_ne!(status, StatusCode::OK, "{body}");
    assert_eq!(state.session_secret_counts().await.0, 1);
    let (status, inspected) = call(
        &app,
        request(
            "GET",
            "/api/wizard/commit-retry-01",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{inspected}");
    assert!(
        !state
            .context()
            .manifest_snapshot()
            .await
            .stacks
            .contains_key("retry_app")
    );

    std::fs::write(&identity_path, identity_bytes)?;
    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/commit-retry-01/commit",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        state
            .context()
            .manifest_snapshot()
            .await
            .stacks
            .contains_key("retry_app")
    );
    assert_eq!(state.session_secret_counts().await, (0, 0, 0));
    Ok(())
}
