//! Crash-safe wizard state machine behavior.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use hl_core::{BuildMode, Exposure, Manifest, SourceType, VolumeMapping};
use hl_inspect::{InspectedSource, ServiceInfo, SourceStrategy};
use hl_secrets::{VaultData, VaultIdentity, load_totp, load_vault};
use hl_wizard::{
    StepOutcome, WizardEngine, WizardEvent, WizardSession, WizardStep, commit_session,
    journal_path, list_pending_transactions, resume_transaction, save_session,
    secrets_contain_cloudflare, vault_has_cloudflare,
};
use homelab_tests::TestEnv;

fn cloudflare_secrets() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("CF_API_TOKEN".to_owned(), "token".to_owned()),
        ("CF_ACCOUNT_ID".to_owned(), "account".to_owned()),
        ("CF_ZONE_ID".to_owned(), "zone".to_owned()),
        ("CF_TUNNEL_ID".to_owned(), "tunnel".to_owned()),
    ])
}

fn sample_inspected() -> InspectedSource {
    let mut source = InspectedSource::new(SourceStrategy::ComposeRepo);
    let mut web = ServiceInfo::new("web", Some("ghcr.io/example/web:1".to_owned()));
    web.ports = vec![8080];
    source.services.push(web);
    source
}

fn answered_init_session() -> Result<WizardSession> {
    let mut session = WizardSession::start_init("init-test", 1_700_000_000);
    session.apply_event(
        WizardEvent::NodeIdentity {
            name: "node-01".to_owned(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::RootDomain {
            domain: "example.com".to_owned(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::TailscaleIp {
            ip: "100.64.0.10".to_owned(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::TotpEnrollment {
            seed: vec![7_u8; 20],
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::AdminCredentials {
            secrets: BTreeMap::from([("RESTIC_PASSWORD".to_owned(), "pass".to_owned())]),
            restic_repository: Some("s3:https://example.com/bucket".to_owned()),
        },
        None,
    )?;
    Ok(session)
}

#[test]
fn init_flow_journals_each_step_and_commits_atomically() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    let mut session = WizardSession::start_init("init-01", 1_700_000_000);

    save_session(env.layout(), &session)?;
    let journal = journal_path(env.layout(), &session);
    assert!(journal.is_file());

    let outcome = session.apply_event(
        WizardEvent::NodeIdentity {
            name: "node-01".to_owned(),
        },
        None,
    )?;
    assert_eq!(outcome, StepOutcome::Advanced(Some(WizardStep::RootDomain)));
    save_session(env.layout(), &session)?;

    session.apply_event(
        WizardEvent::RootDomain {
            domain: "example.com".to_owned(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::TailscaleIp {
            ip: "100.64.0.10".to_owned(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::TotpEnrollment {
            seed: vec![7_u8; 20],
        },
        None,
    )?;
    let outcome = session.apply_event(
        WizardEvent::AdminCredentials {
            secrets: BTreeMap::from([("RESTIC_PASSWORD".to_owned(), "pass".to_owned())]),
            restic_repository: Some("s3:https://example.com/bucket".to_owned()),
        },
        None,
    )?;
    assert_eq!(outcome, StepOutcome::Advanced(None));
    assert!(session.is_complete());

    commit_session(env.layout(), &identity, &session)?;
    assert!(!journal.exists(), "journal must be removed after commit");

    let manifest =
        Manifest::from_toml_str(&std::fs::read_to_string(env.layout().manifest_path())?)?;
    assert_eq!(manifest.node.name, "node-01");
    assert_eq!(manifest.node.domain, "example.com");
    assert_eq!(manifest.node.tailscale_ip, "100.64.0.10");
    assert_eq!(manifest.node.proxy_network, "proxy-net");
    assert!(manifest.backup.is_some());
    assert_eq!(manifest.ingress.cf_api_token_key, "CF_API_TOKEN");

    let vault = load_vault(env.layout(), &identity)?;
    assert_eq!(
        vault.admin_value("RESTIC_REPOSITORY").as_deref(),
        Some("s3:https://example.com/bucket")
    );
    let totp = load_totp(env.layout(), &identity)?;
    assert_eq!(totp.secret_bytes(), &[7_u8; 20]);
    Ok(())
}

#[test]
fn crashed_wizard_resumes_at_saved_step_and_discard_cleans_up() -> Result<()> {
    let env = TestEnv::new()?;
    let mut session = WizardSession::start_init("crash-01", 1_700_000_000);
    save_session(env.layout(), &session)?;

    session.apply_event(
        WizardEvent::NodeIdentity {
            name: "node-02".to_owned(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::RootDomain {
            domain: "homelab.dev".to_owned(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::TailscaleIp {
            ip: "100.64.0.20".to_owned(),
        },
        None,
    )?;
    save_session(env.layout(), &session)?;
    drop(session);

    let pending = list_pending_transactions(env.layout())?;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].session.next_step, 3);
    assert_eq!(
        pending[0].session.current_step(),
        Some(WizardStep::TotpEnrollment)
    );

    let resumed = resume_transaction(&pending[0].path)?;
    assert_eq!(
        resumed
            .node_data()
            .and_then(|data| data.node_name.as_deref()),
        Some("node-02")
    );
    assert_eq!(
        resumed
            .node_data()
            .and_then(|data| data.root_domain.as_deref()),
        Some("homelab.dev")
    );

    assert!(hl_wizard::discard_transaction(&pending[0].path).is_ok());
    assert!(list_pending_transactions(env.layout())?.is_empty());
    assert!(hl_wizard::discard_transaction(&pending[0].path).is_ok());
    Ok(())
}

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
fn cloudflare_gate_interrupts_and_resumes_exposure_step() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout().clone();
    let mut engine = WizardEngine::start_add_stack(layout.clone(), "cf-01", 1_700_000_000)?;

    engine.apply(
        WizardEvent::SourceSelected {
            stack_name: "web_app".to_owned(),
            source_type: SourceType::Git,
            location: "https://example.com/web.git".to_owned(),
            build_mode: BuildMode::Ghcr,
        },
        None,
    )?;
    engine.apply(
        WizardEvent::ServicesSelected {
            inspected: sample_inspected(),
            services: vec!["web".to_owned()],
            published_port: 8080,
        },
        None,
    )?;

    let outcome = engine.apply(
        WizardEvent::ExposureSelected {
            exposure: Exposure::Public,
            subdomain: "app".to_owned(),
        },
        None,
    )?;
    assert_eq!(outcome, StepOutcome::NeedsCloudflareCredentials);
    assert_eq!(
        engine.session().current_step(),
        Some(WizardStep::ExposureTier)
    );
    assert!(journal_path(&layout, engine.session()).is_file());

    let outcome = engine.apply(
        WizardEvent::CloudflareCredentials {
            secrets: cloudflare_secrets(),
            verified: true,
        },
        None,
    )?;
    assert_eq!(
        outcome,
        StepOutcome::Advanced(Some(WizardStep::ScopedSecrets))
    );
    assert!(
        engine
            .session()
            .add_stack_data()
            .is_some_and(|data| secrets_contain_cloudflare(&data.cloudflare_credentials))
    );
    engine.discard()?;
    Ok(())
}

#[test]
fn existing_vault_credentials_satisfy_cloudflare_gate() -> Result<()> {
    let mut vault = VaultData::new();
    for (key, value) in cloudflare_secrets() {
        vault.set_admin(key, value);
    }
    assert!(vault_has_cloudflare(&vault));

    let mut session = WizardSession::start_add_stack("cf-02", 1_700_000_000);
    session.apply_event(
        WizardEvent::SourceSelected {
            stack_name: "web_app".to_owned(),
            source_type: SourceType::Image,
            location: "ghcr.io/example/web:1".to_owned(),
            build_mode: BuildMode::Image,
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
    let outcome = session.apply_event(
        WizardEvent::ExposureSelected {
            exposure: Exposure::ZeroTrust,
            subdomain: "private".to_owned(),
        },
        Some(&vault),
    )?;
    assert_eq!(
        outcome,
        StepOutcome::Advanced(Some(WizardStep::ScopedSecrets))
    );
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
            }],
        },
        None,
    )?;
    let outcome = session.apply_event(
        WizardEvent::BackupHookSelected {
            hook: Some("pg_dump -U app app".to_owned()),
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
    assert_eq!(
        vault.stack_secret("web_app", "JWT_SECRET").as_deref(),
        Some("jwt")
    );
    assert!(vault.stack_secret("web_app", "RESTIC_PASSWORD").is_none());
    assert!(list_pending_transactions(env.layout())?.is_empty());
    Ok(())
}

#[test]
fn invalid_transitions_and_auto_generated_secrets_are_rejected_or_safe() -> Result<()> {
    let mut session = WizardSession::start_init("bad-01", 1_700_000_000);
    assert!(
        session
            .apply_event(
                WizardEvent::RootDomain {
                    domain: "x.dev".into()
                },
                None
            )
            .is_err()
    );
    assert!(
        session
            .apply_event(
                WizardEvent::NodeIdentity {
                    name: "bad name".into()
                },
                None
            )
            .is_err()
    );
    assert!(session.apply_event(WizardEvent::Back, None).is_err());

    let secret = hl_wizard::generate_secret(16);
    assert_eq!(secret.len(), 32);
    assert!(
        secret
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    );
    assert_ne!(secret, hl_wizard::generate_secret(16));

    let missing = hl_wizard::missing_cloudflare_keys(&BTreeMap::new());
    assert_eq!(missing.len(), 4);
    Ok(())
}
