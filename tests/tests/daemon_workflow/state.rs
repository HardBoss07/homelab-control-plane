use anyhow::Result;
use hl_secrets::{VaultData, save_vault, vault_identity};
use homelab_d::{
    AuditEvent, AuditKind, AuditLogger, DaemonContext, DaemonState, DeploymentRecord,
    MAX_DEPLOYMENTS_PER_STACK, TriggerSource,
};
use homelab_tests::TestEnv;

use crate::common::{RecordingDeployer, test_manifest};

#[test]
fn cloudflare_snapshot_accepts_case_insensitive_vault_keys() -> Result<()> {
    for (manifest_uppercase, vault_uppercase) in [(true, false), (false, true)] {
        let env = TestEnv::new()?;
        let layout = env.layout();
        let identity = vault_identity();
        hl_cli::identity::save_identity(layout, &identity)?;

        let mut vault = VaultData::new();
        let key = |name: &str| {
            if vault_uppercase {
                name.to_ascii_uppercase()
            } else {
                name.to_ascii_lowercase()
            }
        };
        vault.set_admin(key("CF_API_TOKEN"), "token");
        vault.set_admin(key("CF_ACCOUNT_ID"), "account");
        vault.set_admin(key("CF_ZONE_ID"), "zone");
        vault.set_admin(key("CF_TUNNEL_ID"), "tunnel-abc");
        save_vault(layout, &identity, &vault)?;

        let mut manifest = test_manifest(false);
        if !manifest_uppercase {
            manifest.ingress.cf_api_token_key = "cf_api_token".to_owned();
            manifest.ingress.cf_account_id_key = "cf_account_id".to_owned();
            manifest.ingress.cf_zone_id_key = "cf_zone_id".to_owned();
            manifest.ingress.cf_tunnel_id_key = "cf_tunnel_id".to_owned();
        }
        let context = DaemonContext::new(
            layout.clone(),
            manifest.clone(),
            std::sync::Arc::new(RecordingDeployer::default()),
        )?
        .use_ephemeral_secrets();
        let runtime = context
            .cloudflare_snapshot(&manifest)?
            .expect("Cloudflare runtime must resolve mixed-case keys");
        assert_eq!(runtime.tunnel_id, "tunnel-abc");
    }
    Ok(())
}

#[test]
fn state_persists_capped_history_and_previous_digest() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut state = DaemonState::load(layout)?;

    for index in 0..12 {
        let record = DeploymentRecord {
            image: format!("image:{index}"),
            digest: format!("digest-{index}"),
            timestamp: index,
            trigger: TriggerSource::Manual,
        };
        state.save_deployment(layout, "web_app", record)?;
    }

    let reloaded = DaemonState::load(layout)?;
    assert_eq!(reloaded.history("web_app").len(), MAX_DEPLOYMENTS_PER_STACK);
    assert_eq!(
        reloaded
            .history("web_app")
            .first()
            .map(|r| r.digest.as_str()),
        Some("digest-2")
    );
    assert_eq!(
        reloaded.current("web_app").map(|r| r.digest.as_str()),
        Some("digest-11")
    );
    assert_eq!(reloaded.previous_digest("web_app"), Some("digest-10"));
    assert!(layout.state_path().is_file());
    let temporary = layout.runtime_dir().join("state.json.tmp");
    assert!(
        !temporary.exists(),
        "atomic write must rename its temp file"
    );
    Ok(())
}

#[test]
fn audit_log_appends_across_writes() -> Result<()> {
    let env = TestEnv::new()?;
    let logger = AuditLogger::for_layout(env.layout());

    logger.append(&AuditEvent {
        timestamp: 10,
        kind: AuditKind::WebhookDeploy,
        stack: Some("web_app".to_owned()),
        actor: None,
        detail: "first deployment".to_owned(),
    })?;
    logger.append(&AuditEvent {
        timestamp: 20,
        kind: AuditKind::DriftRepair,
        stack: None,
        actor: None,
        detail: "rewrote dynamic.yml".to_owned(),
    })?;

    let text = std::fs::read_to_string(logger.path())?;
    assert_eq!(text.lines().count(), 2, "append mode must not rewrite");
    assert!(text.contains("\"kind\":\"webhook-deploy\""));
    assert!(text.contains("\"kind\":\"drift-repair\""));

    let events = logger.read_all()?;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].timestamp, 10);
    assert_eq!(events[1].kind, AuditKind::DriftRepair);
    Ok(())
}

#[tokio::test]
async fn access_emails_warning_fires_only_on_the_closed_transition() -> Result<()> {
    let env = TestEnv::new()?;
    let context = DaemonContext::new(
        env.layout().clone(),
        test_manifest(false),
        std::sync::Arc::new(RecordingDeployer::default()),
    )?
    .use_ephemeral_secrets();

    // While emails are configured nothing is reported.
    assert!(!context.note_access_emails_state(false).await);

    // Entering the closed state fires exactly once.
    assert!(context.note_access_emails_state(true).await);
    // Remaining closed does not repeat the warning on every reconcile tick.
    assert!(!context.note_access_emails_state(true).await);

    // Configuring emails again resets the tracker, so a later closure warns.
    assert!(!context.note_access_emails_state(false).await);
    assert!(context.note_access_emails_state(true).await);

    Ok(())
}

#[test]
fn corrupt_state_is_quarantined_and_backup_is_used() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut state = DaemonState::load(layout)?;
    state.save_deployment(
        layout,
        "web_app",
        DeploymentRecord {
            image: "ghcr.io/example/app:1".to_owned(),
            digest: "sha256:abc".to_owned(),
            timestamp: 1,
            trigger: TriggerSource::Manual,
        },
    )?;

    std::fs::write(layout.state_path(), b"{ not json")?;
    let recovered = DaemonState::load(layout)?;
    assert_eq!(
        recovered.current("web_app").map(|r| r.digest.as_str()),
        Some("sha256:abc"),
        "backup copy must rescue the state"
    );
    let quarantined = std::fs::read_dir(layout.runtime_dir())?
        .flatten()
        .any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("state.json.corrupt.")
        });
    assert!(quarantined, "corrupt state must be kept for inspection");

    std::fs::remove_file(layout.runtime_dir().join("state.json.bak"))?;
    std::fs::write(layout.state_path(), b"still broken")?;
    let empty = DaemonState::load(layout)?;
    assert!(empty.current("web_app").is_none());
    Ok(())
}
