//! Scoped `.env` lifecycle for CLI apply rendering and command cleanup.

use anyhow::{Context, Result};
use hl_cli::commands::{add, apply, backup};
use hl_secrets::{TotpSeed, VaultData, export_recovery_bundle};
use homelab_d::{DaemonState, DeploymentRecord, TriggerSource};
use homelab_tests::TestEnv;
use zeroize::Zeroizing;

use super::common::{Reply, ScriptedPrompt, add_script, initialized};

#[tokio::test]
async fn apply_no_start_unlinks_scoped_env_after_render() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = add_script();
    add::run(layout, &mut prompt).await?;

    let mut apply_prompt = ScriptedPrompt::new(Vec::new());
    apply::run_apply(layout, &mut apply_prompt, true).await?;

    assert!(
        hl_docker::standalone_file_path(layout, "media").is_file(),
        "apply must still render the Compose file"
    );
    assert!(
        !layout.runtime_env_dir().join("media.env").exists(),
        "apply --no-start must unlink the scoped .env before returning"
    );
    Ok(())
}

#[tokio::test]
async fn render_runtime_error_unlinks_partially_materialized_envs() -> Result<()> {
    let (env, identity) = initialized()?;
    let layout = env.layout();
    let mut prompt = add_script();
    add::run(layout, &mut prompt).await?;

    let mut manifest = hl_core::load_manifest(layout)?;
    let media = manifest
        .stacks
        .get("media")
        .cloned()
        .context("media stack was not committed")?;
    let mut invalid = media;
    invalid.secrets = vec!["BAD-KEY".to_owned()];
    manifest.stacks.insert("zz_bad".to_owned(), invalid);

    let mut vault = hl_secrets::load_vault(layout, &identity)?;
    vault.set_stack_secret("zz_bad", "BAD-KEY", "value");
    let outcome = apply::render_runtime(layout, &manifest, &vault);

    assert!(
        outcome.is_err(),
        "an invalid secret key must fail rendering after earlier stacks"
    );
    assert!(
        !layout.runtime_env_dir().join("media.env").exists(),
        "a failed render must unlink earlier materialized stack .env files"
    );
    assert!(
        !layout.runtime_env_dir().join("zz_bad.env").exists(),
        "the failing stack must not leave a scoped .env"
    );
    Ok(())
}

#[tokio::test]
async fn rollback_restart_unlinks_scoped_env_when_compose_fails() -> Result<()> {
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

    let mut rollback_prompt = ScriptedPrompt::new(Vec::new());
    let outcome = apply::run_rollback(layout, &mut rollback_prompt, "media", false).await;

    assert!(
        rollback_prompt.messages().contains("Pinned stack 'media'"),
        "rollback must reach the restart path: {}",
        rollback_prompt.messages()
    );
    let err = outcome.expect_err("a placeholder digest cannot pass a compose restart on any host");
    assert!(
        !layout.runtime_env_dir().join("media.env").exists(),
        "StackEnvGuard must unlink the scoped .env when the compose restart fails: {err}"
    );
    Ok(())
}

#[test]
fn backup_rejects_missing_vault_instead_of_treating_it_as_empty() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    std::fs::remove_file(layout.vault_path())?;
    let mut prompt = ScriptedPrompt::new(Vec::new());
    let error = backup::run_backup_command(layout, &mut prompt)
        .expect_err("a missing vault must fail the backup command");
    let detail = format!("{error:#}");
    assert!(
        detail.contains("vault") || detail.contains("No such file"),
        "backup must report the missing vault: {detail}"
    );
    assert!(
        !layout.vault_path().exists(),
        "backup must not recreate an empty vault"
    );
    Ok(())
}

#[tokio::test]
async fn bootstrap_rejects_missing_vault_after_bundle_import() -> Result<()> {
    let (source, identity) = initialized()?;
    std::fs::remove_file(source.layout().vault_path())?;
    let workspace = tempfile::TempDir::new()?;
    let bundle = workspace.path().join("recovery.age");
    let passphrase = Zeroizing::new("bootstrap-passphrase".to_owned());
    let now = hl_cli::util::now_unix();
    let seed = TotpSeed::from_slice(&[7_u8; 20])?;
    let code = seed.generate_code(hl_wizard::TOTP_ISSUER, hl_wizard::TOTP_ACCOUNT, now)?;
    export_recovery_bundle(source.layout(), &identity, &passphrase, &code, now, &bundle)?;

    let target = TestEnv::new()?;
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Password(passphrase.as_str().to_owned()),
        Reply::Text(code),
        Reply::Password(identity.secret_key().as_str().to_owned()),
    ]);
    let error = backup::bootstrap(target.layout(), &mut prompt, &bundle, None)
        .await
        .expect_err("bootstrap must fail when vault.age is missing after import");
    let detail = format!("{error:#}");
    assert!(
        detail.contains("failed to decrypt the vault"),
        "bootstrap must report the missing vault: {detail}"
    );
    assert!(
        !target.layout().vault_path().exists(),
        "bootstrap must not recreate an empty vault"
    );
    Ok(())
}

#[test]
fn case_tolerant_admin_lookup_prefers_declared_spelling() {
    let mut vault = VaultData::new();
    vault.set_admin("CF_API_TOKEN", "uppercase");
    vault.set_admin("cf_api_token", "lowercase");
    assert_eq!(
        vault.admin_value_case_tolerant("CF_API_TOKEN"),
        Some("uppercase")
    );
    assert_eq!(
        vault.admin_value_case_tolerant("cf_api_token"),
        Some("lowercase")
    );
}
