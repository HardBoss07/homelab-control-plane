//! Free-text validation exercised by `hl-cli init` and `hl-cli add`.

use anyhow::Result;
use hl_cli::commands::add;
use homelab_tests::TestEnv;

use super::common::{Reply, ScriptedPrompt, initialized};

#[test]
fn restic_repository_validation_accepts_backends_and_rejects_words() {
    for valid in [
        "local:/repo",
        "s3:bucket/path",
        "/srv/homelab/backups/restic",
        "/mnt/backups/restic",
        "rest:",
        "/srv/homelab/backups",
    ] {
        assert!(
            hl_cli::util::valid_restic_repository(valid),
            "{valid} must be accepted"
        );
    }
    for invalid in [
        "",
        "yes",
        "backup",
        "./repo",
        "../repo",
        "~/backups",
        "repo",
        "/srv/homelab/data/foo",
        "/srv/homelab/staging/foo",
        "https://example.com",
    ] {
        assert!(
            !hl_cli::util::valid_restic_repository(invalid),
            "{invalid} must be rejected"
        );
    }
    // Component-boundary check: a sibling directory that merely shares the
    // protected prefix must still be accepted.
    assert!(hl_cli::util::valid_restic_repository(
        "/srv/homelab/datastore/restic"
    ));
}

#[tokio::test]
async fn add_accepts_masked_custom_secret() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(1),
        Reply::Select(1),
        Reply::Text("media".into()),
        Reply::Multi(vec![0]),
        Reply::Select(0),
        Reply::Confirm(true),
        Reply::Select(2),
        Reply::Text("media".into()),
        Reply::Confirm(true),
        Reply::Text("MYSQL_DATABASE".into()),
        Reply::Password("nextcloud-db-password-2026".into()),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Multi(vec![0]),
        Reply::Text(String::new()),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Confirm(false),
        Reply::Confirm(true),
        Reply::Confirm(false),
    ]);
    add::run(layout, &mut prompt).await?;

    let identity = hl_cli::identity::load_identity(layout)?;
    let vault = hl_secrets::load_vault(layout, &identity)?;
    assert_eq!(
        vault.stack_secret("media", "MYSQL_DATABASE"),
        Some("nextcloud-db-password-2026")
    );
    Ok(())
}

#[test]
fn restic_display_redaction_stops_at_quotes_and_whitespace() -> Result<()> {
    let env = TestEnv::new()?;
    let mut prompt = ScriptedPrompt::new_non_interactive(Vec::new());
    let repository = "relative \"s3://user:secret@host\" note @tail";
    let error =
        hl_cli::commands::init::preflight_restic_root(env.layout(), &mut prompt, repository, false)
            .expect_err("relative repository must be rejected");
    let detail = error.to_string();
    assert!(
        detail.contains("relative \"s3://<redacted>@host\" note @tail"),
        "{detail}"
    );
    assert!(!detail.contains("secret"), "{detail}");
    Ok(())
}

#[test]
fn custom_secret_key_parser_rejects_inline_values_and_bad_names() {
    assert_eq!(
        hl_cli::util::parse_custom_secret_key("  MYSQL_DATABASE  "),
        Some("MYSQL_DATABASE".to_owned())
    );
    assert_eq!(hl_cli::util::parse_custom_secret_key("KEY=VALUE"), None);
    assert_eq!(hl_cli::util::parse_custom_secret_key("1BAD"), None);
    assert_eq!(hl_cli::util::parse_custom_secret_key(""), None);
}
