use std::collections::BTreeMap;

use anyhow::{Context, Result};
use hl_core::{BuildMode, Exposure, Manifest, SourceType, VolumeMapping};
use hl_inspect::{InspectedSource, ServiceInfo, SourceStrategy};
use hl_secrets::{VaultIdentity, load_vault};
use hl_wizard::{
    StepOutcome, WizardEngine, WizardEvent, WizardSession, commit_session, journal_path,
    list_pending_transactions, save_session,
};
use homelab_tests::TestEnv;

use super::common::{answered_init_session, sample_inspected};

#[test]
fn engine_persists_transitions_and_secrets_are_not_journaled() -> Result<()> {
    let env = TestEnv::new()?;
    let mut engine =
        WizardEngine::start_add_stack(env.layout().clone(), "engine-01", 1_700_000_000)?;

    engine.apply(
        WizardEvent::SourceSelected {
            stack_name: "web_app".to_owned(),
            source_type: SourceType::Git,
            location: "https://example.com/web.git".to_owned(),
            build_mode: BuildMode::Ghcr,
        },
        None,
    )?;

    let path = journal_path(env.layout(), engine.session());
    let reloaded = WizardEngine::resume(env.layout().clone(), &path)?;
    assert_eq!(reloaded.session().next_step, 1);

    engine.apply(
        WizardEvent::ServicesSelected {
            inspected: sample_inspected(),
            services: vec!["web".to_owned()],
            published_port: 8080,
        },
        None,
    )?;
    engine.apply(
        WizardEvent::ExposureSelected {
            exposure: Exposure::Tailscale,
            subdomain: "web".to_owned(),
        },
        None,
    )?;
    engine.apply(
        WizardEvent::SecretsProvided {
            secrets: BTreeMap::from([("JWT_SECRET".to_owned(), "super-secret-value".to_owned())]),
        },
        None,
    )?;
    let journal_text = std::fs::read_to_string(&path)?;
    assert!(
        !journal_text.contains("super-secret-value"),
        "journals must never contain secret values"
    );

    let pending = list_pending_transactions(env.layout())?;
    assert_eq!(pending.len(), 1);
    assert!(
        pending[0]
            .session
            .add_stack_data()
            .is_some_and(|data| data.secrets.is_empty())
    );

    engine.discard()?;
    assert!(list_pending_transactions(env.layout())?.is_empty());
    Ok(())
}

#[test]
fn add_stack_flow_commits_manifest_and_scoped_vault_secrets() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    let init = answered_init_session()?;
    commit_session(env.layout(), &identity, &init)?;

    let mut session = WizardSession::start_add_stack("stack-01", 1_700_000_100);
    save_session(env.layout(), &session)?;
    session.apply_event(
        WizardEvent::SourceSelected {
            stack_name: "web_app".to_owned(),
            source_type: SourceType::Git,
            location: "https://example.com/web.git".to_owned(),
            build_mode: BuildMode::Local,
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::ServicesSelected {
            inspected: sample_inspected(),
            services: vec!["web".to_owned()],
            published_port: 8080,
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::ExposureSelected {
            exposure: Exposure::Tailscale,
            subdomain: "web".to_owned(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::SecretsProvided {
            secrets: BTreeMap::from([
                ("DATABASE_URL".to_owned(), "postgres://db/app".to_owned()),
                ("JWT_SECRET".to_owned(), "jwt".to_owned()),
            ]),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::VolumesSelected {
            volumes: vec![VolumeMapping {
                container_service: "web".to_owned(),
                container_path: "/app/data".to_owned(),
                host_subpath: "data".to_owned(),
                uid: None,
                gid: None,
            }],
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::BackupHookSelected {
            hook: Some("pg_dump -U app app".to_owned()),
        },
        None,
    )?;
    let outcome = session.apply_event(
        WizardEvent::DeploymentSelected {
            auto_deploy: true,
            branch: Some("release".to_owned()),
        },
        None,
    )?;
    assert_eq!(outcome, StepOutcome::Advanced(None));

    commit_session(env.layout(), &identity, &session)?;
    let manifest =
        Manifest::from_toml_str(&std::fs::read_to_string(env.layout().manifest_path())?)?;
    let stack = manifest
        .stacks
        .get("web_app")
        .context("committed stack missing")?;
    assert_eq!(stack.source_type, SourceType::Git);
    assert_eq!(stack.build_mode, BuildMode::Local);
    assert_eq!(stack.repo.as_deref(), Some("https://example.com/web.git"));
    assert_eq!(stack.branch.as_deref(), Some("release"));
    assert!(stack.auto_deploy);
    assert_eq!(stack.secrets, vec!["DATABASE_URL", "JWT_SECRET"]);
    assert_eq!(stack.volumes.len(), 1);
    assert_eq!(stack.routes[0].exposure, Exposure::Tailscale);
    assert_eq!(stack.routes[0].service, "web");
    assert_eq!(stack.routes[0].port, 8080);
    assert_eq!(
        stack
            .backup
            .as_ref()
            .and_then(|backup| backup.pre_hook.as_deref()),
        Some("pg_dump -U app app")
    );

    let vault = load_vault(env.layout(), &identity)?;
    assert_eq!(vault.stack_secret("web_app", "JWT_SECRET"), Some("jwt"));
    assert!(vault.stack_secret("web_app", "RESTIC_PASSWORD").is_none());
    assert!(list_pending_transactions(env.layout())?.is_empty());
    Ok(())
}

#[test]
fn preset_image_matches_the_selected_service() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    let init = answered_init_session()?;
    commit_session(env.layout(), &identity, &init)?;

    let mut inspected = InspectedSource::new(SourceStrategy::ComposeRepo);
    inspected
        .services
        .push(ServiceInfo::new("db", Some("postgres:16".to_owned())));
    inspected.services.push(ServiceInfo::new(
        "web",
        Some("ghcr.io/example/web:1".to_owned()),
    ));

    let mut session = WizardSession::start_add_stack("preset-01", 1_700_000_100);
    session.apply_event(
        WizardEvent::SourceSelected {
            stack_name: "preset_app".to_owned(),
            source_type: SourceType::Preset,
            location: "custom".to_owned(),
            build_mode: BuildMode::Local,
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
            subdomain: "preset".to_owned(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::SecretsProvided {
            secrets: BTreeMap::new(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::VolumesSelected {
            volumes: Vec::new(),
        },
        None,
    )?;
    session.apply_event(WizardEvent::BackupHookSelected { hook: None }, None)?;
    session.apply_event(
        WizardEvent::DeploymentSelected {
            auto_deploy: false,
            branch: None,
        },
        None,
    )?;

    commit_session(env.layout(), &identity, &session)?;
    let manifest =
        Manifest::from_toml_str(&std::fs::read_to_string(env.layout().manifest_path())?)?;
    let stack = manifest
        .stacks
        .get("preset_app")
        .context("preset stack missing")?;
    assert_eq!(stack.image.as_deref(), Some("ghcr.io/example/web:1"));
    assert_eq!(stack.routes[0].service, "web");
    Ok(())
}
