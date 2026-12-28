use std::path::PathBuf;

use anyhow::Result;
use hl_cli::commands::{add, apply};
use hl_cli::identity::identity_path;
use hl_core::{Exposure, Manifest};
use homelab_d::{DaemonState, DeploymentRecord, TriggerSource};
use homelab_tests::TestEnv;

use super::common::{Reply, ScriptedPrompt, add_script, initialized};

#[test]
fn init_creates_identity_vault_and_manifest() -> Result<()> {
    let (env, identity) = initialized()?;
    let layout = env.layout();

    assert!(identity_path(layout).is_file());
    assert!(layout.vault_path().is_file());
    assert!(layout.totp_path().is_file());
    assert!(!layout.transactions_dir().join("init.wizard.tmp").exists());

    let manifest = Manifest::from_toml_str(&std::fs::read_to_string(layout.manifest_path())?)?;
    assert_eq!(manifest.node.name, "node-01");
    assert_eq!(manifest.node.domain, "example.com");
    assert_eq!(manifest.node.tailscale_ip, "100.64.0.10");
    assert!(manifest.backup.is_some());

    let vault = hl_secrets::load_vault(layout, &identity)?;
    assert_eq!(vault.admin_value("RESTIC_REPOSITORY"), Some("local:/repo"));
    assert!(
        vault
            .admin_value("WEB_API_TOKEN")
            .is_some_and(|token| token.len() == 64),
        "init must persist a generated WEB_API_TOKEN"
    );
    assert!(
        vault
            .admin_value("GITHUB_WEBHOOK_SECRET")
            .is_some_and(|secret| secret.len() == 64),
        "init must persist a generated GITHUB_WEBHOOK_SECRET"
    );
    Ok(())
}

#[test]
fn init_resume_detects_interrupted_node_journal_at_saved_step() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut session = hl_wizard::WizardSession::start_init("resume-01", 1_700_000_000);
    session.apply_event(
        hl_wizard::WizardEvent::HostPrerequisitesVerified { verified: true },
        None,
    )?;
    session.apply_event(
        hl_wizard::WizardEvent::MasterKeyConfirmed { confirmed: true },
        None,
    )?;
    session.apply_event(
        hl_wizard::WizardEvent::NodeIdentity {
            name: "node-resume".into(),
        },
        None,
    )?;
    hl_wizard::save_session(layout, &session)?;

    let mut prompt = ScriptedPrompt::new(vec![Reply::Select(0)]);
    let transaction = hl_cli::commands::session::offer_init_resume(layout, &mut prompt)?
        .expect("interrupted init journal must be offered");
    assert_eq!(
        transaction.session.current_step(),
        Some(hl_wizard::WizardStep::RootDomain)
    );
    assert!(prompt.messages().contains("Resuming node initialization"));

    let engine = hl_wizard::WizardEngine::resume(layout.clone(), &transaction.path)?;
    assert_eq!(
        engine.session().current_step(),
        Some(hl_wizard::WizardStep::RootDomain)
    );
    Ok(())
}

#[tokio::test]
async fn add_preset_stack_writes_route_volume_and_compose() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = add_script();
    add::run(layout, &mut prompt).await?;

    let manifest = Manifest::from_toml_str(&std::fs::read_to_string(layout.manifest_path())?)?;
    let stack = manifest.stacks.get("media").expect("media stack");
    assert_eq!(stack.routes[0].exposure, Exposure::Tailscale);
    assert_eq!(stack.routes[0].subdomain, "media");
    assert_eq!(stack.volumes.len(), 1);
    assert_eq!(stack.volumes[0].container_path, "/cache");
    assert_eq!(stack.source_type, hl_core::SourceType::Preset);

    let identity = hl_cli::identity::load_identity(layout)?;
    let vault = hl_secrets::load_vault(layout, &identity)?;
    let report = apply::render_runtime(layout, &manifest, &vault)?;
    assert_eq!(report.stacks, vec!["media".to_owned()]);
    assert_eq!(report.env_files, 1);
    assert!(hl_docker::standalone_file_path(layout, "media").is_file());
    assert!(
        layout.stack_data_dir("media").join("cache").is_dir(),
        "apply must create stack volume directories before Compose starts"
    );
    let media_env_dir = layout.stack_env_dir("media");
    assert!(
        media_env_dir.is_dir(),
        "zero-secret stack must still get a per-service env directory"
    );
    let env_entries: Vec<_> = std::fs::read_dir(&media_env_dir)?.collect();
    assert!(
        env_entries
            .iter()
            .any(|entry| entry.as_ref().ok().is_some_and(|entry| entry
                .path()
                .extension()
                .and_then(|ext| ext.to_str())
                == Some("env"))),
        "zero-secret stack must still get a .env file"
    );
    assert!(layout.traefik_dynamic_path().is_file());
    Ok(())
}

#[test]
fn render_runtime_writes_core_ingress_files_and_dns_token() -> Result<()> {
    let (env, identity) = initialized()?;
    let layout = env.layout();
    let mut vault = hl_secrets::load_vault(layout, &identity)?;
    vault.set_admin("CF_API_TOKEN", "cf-token-value");
    vault.set_admin("CF_TUNNEL_ID", "tunnel-123");
    hl_secrets::save_vault(layout, &identity, &vault)?;

    let manifest = Manifest::from_toml_str(&std::fs::read_to_string(layout.manifest_path())?)?;
    apply::render_runtime(layout, &manifest, &vault)?;

    assert!(layout.traefik_static_path().is_file());
    assert!(layout.traefik_dynamic_path().is_file());
    assert!(layout.cloudflared_config_path().is_file());
    assert!(layout.cf_dns_token_path().is_file());
    assert!(layout.cloudflared_secrets_dir().is_dir());
    assert!(layout.acme_dir().is_dir());
    assert_eq!(
        std::fs::read_to_string(layout.cf_dns_token_path())?,
        "cf-token-value"
    );

    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(layout.cf_dns_token_path())?
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
    Ok(())
}

#[tokio::test]
async fn apply_snapshots_previous_and_rollback_restores_it() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = add_script();
    add::run(layout, &mut prompt).await?;
    let manifest = Manifest::from_toml_str(&std::fs::read_to_string(layout.manifest_path())?)?;
    let identity = hl_cli::identity::load_identity(layout)?;
    let vault = hl_secrets::load_vault(layout, &identity)?;

    apply::render_runtime(layout, &manifest, &vault)?;
    let compose = hl_docker::standalone_file_path(layout, "media");
    std::fs::write(&compose, b"sentinel: true\n")?;

    apply::render_runtime(layout, &manifest, &vault)?;
    assert_ne!(std::fs::read(&compose)?, b"sentinel: true\n");

    let restored: PathBuf = apply::restore_previous(layout, "media")?;
    assert_eq!(restored, compose);
    assert_eq!(std::fs::read(&compose)?, b"sentinel: true\n");
    Ok(())
}

#[tokio::test]
async fn rollback_pins_the_recorded_digest_from_state() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = add_script();
    add::run(layout, &mut prompt).await?;

    let mut state = DaemonState::load(layout)?;
    state.save_deployment(
        layout,
        "media",
        DeploymentRecord {
            image: "ghcr.io/jellyfin/jellyfin:10".to_owned(),
            digest: "ghcr.io/jellyfin/jellyfin@sha256:previous".to_owned(),
            timestamp: 1,
            trigger: TriggerSource::Manual,
        },
    )?;
    state.save_deployment(
        layout,
        "media",
        DeploymentRecord {
            image: "ghcr.io/jellyfin/jellyfin:11".to_owned(),
            digest: "ghcr.io/jellyfin/jellyfin@sha256:latest".to_owned(),
            timestamp: 2,
            trigger: TriggerSource::Webhook,
        },
    )?;

    let mut prompt = ScriptedPrompt::new(Vec::new());
    apply::run_rollback(layout, &mut prompt, "media", true).await?;

    let compose = std::fs::read_to_string(hl_docker::standalone_file_path(layout, "media"))?;
    assert!(
        compose.contains("ghcr.io/jellyfin/jellyfin@sha256:previous"),
        "rollback must pin the recorded digest, got:\n{compose}"
    );
    assert!(prompt.messages().contains("Pinned stack 'media'"));
    Ok(())
}

#[tokio::test]
async fn add_apply_confirmation_creates_stack_volume_directory() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(1),
        Reply::Select(1),
        Reply::Text("media".into()),
        Reply::Multi(vec![0]),
        Reply::Select(0),
        Reply::Select(2),
        Reply::Text("media".into()),
        Reply::Confirm(false),
        Reply::Multi(vec![0]),
        Reply::Text(String::new()),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Confirm(true),
    ]);
    // Container startup fails when no Docker Engine is reachable, but render
    // creates the stack volume directories before that step.
    let _ = add::run(layout, &mut prompt).await;
    assert!(
        layout.stack_data_dir("media").join("cache").is_dir(),
        "confirming apply in hl-cli add must render and create stack volume directories"
    );
    assert!(
        prompt
            .messages()
            .contains("Rendered 1 stack(s), 1 scoped .env file(s), and Traefik dynamic.yml.")
    );
    Ok(())
}

#[test]
fn post_deploy_guidance_mentions_first_boot_502_dns_and_health_none() {
    let guidance = add::POST_DEPLOY_GUIDANCE;
    assert!(guidance.contains("1-2+ minutes"));
    assert!(guidance.contains("502 Bad Gateway"));
    assert!(guidance.contains("DNS"));
    assert!(guidance.contains("health=none"));
    assert!(guidance.contains("HEALTHCHECK"));
}
