use anyhow::Result;
use homelab_d::{
    AuditEvent, AuditKind, AuditLogger, DaemonState, DeploymentRecord, MAX_DEPLOYMENTS_PER_STACK,
    TriggerSource,
};
use homelab_tests::TestEnv;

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
