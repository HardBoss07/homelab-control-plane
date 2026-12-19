//! Scoped `.env` lifecycle for CLI apply rendering and command cleanup.

use anyhow::{Context, Result};
use hl_cli::commands::{add, apply};
use hl_secrets::VaultData;

use super::common::{ScriptedPrompt, add_script, initialized};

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
