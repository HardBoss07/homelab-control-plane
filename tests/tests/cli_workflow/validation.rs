//! Free-text validation exercised by `hl-cli init` and `hl-cli add`.

use anyhow::Result;
use hl_cli::commands::add;

use super::common::{Reply, ScriptedPrompt, initialized};

#[test]
fn restic_repository_validation_accepts_backends_and_rejects_words() {
    for valid in [
        "local:/repo",
        "s3:bucket/path",
        "/srv/restic",
        "./repo",
        "rest:",
    ] {
        assert!(
            hl_cli::util::valid_restic_repository(valid),
            "{valid} must be accepted"
        );
    }
    for invalid in ["", "yes", "backup", "https://example.com"] {
        assert!(
            !hl_cli::util::valid_restic_repository(invalid),
            "{invalid} must be rejected"
        );
    }
}

#[tokio::test]
async fn add_accepts_inline_key_value_secret() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(1),
        Reply::Text("media".into()),
        Reply::Text("jellyfin".into()),
        Reply::Multi(vec![0]),
        Reply::Select(0),
        Reply::Select(2),
        Reply::Text("media".into()),
        Reply::Confirm(true),
        Reply::Text("MYSQL_DATABASE=nextcloud".into()),
        Reply::Text(String::new()),
        Reply::Multi(vec![0]),
        Reply::Text(String::new()),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Confirm(false),
    ]);
    add::run(layout, &mut prompt).await?;

    let identity = hl_cli::identity::load_identity(layout)?;
    let vault = hl_secrets::load_vault(layout, &identity)?;
    assert_eq!(
        vault.stack_secret("media", "MYSQL_DATABASE"),
        Some("nextcloud")
    );
    Ok(())
}
