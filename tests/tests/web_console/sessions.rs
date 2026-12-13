//! Bounded and expiring web wizard session state.

use std::sync::Arc;

use anyhow::Result;
use hl_wizard::WizardEngine;
use homelab_d::web::sessions::{MAX_ACTIVE_SESSIONS, SESSION_TTL_SECS, TotpSeeds, WizardSessions};
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, app, call, context, request};

fn engine(env: &TestEnv, id: &str) -> Result<WizardEngine> {
    Ok(WizardEngine::start_init(env.layout().clone(), id, 0)?)
}

#[test]
fn wizard_sessions_are_capped_and_expire() -> Result<()> {
    let env = TestEnv::new()?;
    let mut sessions = WizardSessions::default();
    for index in 0..MAX_ACTIVE_SESSIONS {
        let id = format!("session-{index}");
        assert!(sessions.insert(id.clone(), engine(&env, &id)?, 0).is_ok());
    }
    let overflow = engine(&env, "overflow")?;
    assert!(sessions.insert("overflow".into(), overflow, 0).is_err());
    assert_eq!(sessions.len(), MAX_ACTIVE_SESSIONS);
    assert!(
        sessions.get_mut("session-0", SESSION_TTL_SECS).is_none(),
        "idle sessions must expire at the TTL boundary"
    );
    assert_eq!(sessions.len(), 0);
    Ok(())
}

#[test]
fn pending_seeds_expire_and_are_capped() {
    let mut seeds = TotpSeeds::default();
    let first = seeds.get_or_create("a", 0);
    assert_eq!(seeds.len(), 1);

    let refreshed = seeds.get_or_create("a", SESSION_TTL_SECS);
    assert_ne!(
        first.as_slice(),
        refreshed.as_slice(),
        "an expired seed must be regenerated, not reused"
    );
    assert_eq!(seeds.len(), 1);

    for index in 0..MAX_ACTIVE_SESSIONS + 4 {
        seeds.get_or_create(&format!("seed-{index}"), 1);
    }
    assert_eq!(seeds.len(), MAX_ACTIVE_SESSIONS);
}

#[tokio::test]
async fn wizard_session_ids_are_random() -> Result<()> {
    let env = TestEnv::new()?;
    hl_cli::identity::save_identity(env.layout(), &hl_secrets::VaultIdentity::generate())?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let mut ids = Vec::new();
    for _ in 0..2 {
        let (status, started) = call(
            &app,
            request(
                "POST",
                "/api/wizard",
                Some("test-token"),
                Some(json!({ "flow": "init" })),
            )?,
        )
        .await?;
        assert_eq!(status, axum::http::StatusCode::OK);
        let id = started["session_id"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("session id missing"))?
            .to_owned();
        let random = id
            .strip_prefix("web-")
            .ok_or_else(|| anyhow::anyhow!("unexpected session id prefix: {id}"))?;
        assert_eq!(random.len(), 32);
        assert!(random.bytes().all(|byte| byte.is_ascii_hexdigit()));
        ids.push(id);
    }
    assert_ne!(ids[0], ids[1]);
    Ok(())
}
