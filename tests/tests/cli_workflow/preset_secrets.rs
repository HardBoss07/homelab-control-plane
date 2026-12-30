//! Preset catalog selection, generated secrets, manual warnings, and apply skip.

use anyhow::Result;
use hl_cli::commands::add;
use hl_core::Manifest;
use hl_inspect::SAFE_PASSWORD_ALPHABET;
use homelab_tests::strip_ansi;

use super::common::{Reply, ScriptedPrompt, initialized};

#[path = "preset_secrets/apply_skip.rs"]
mod apply_skip;

fn redaction_markers(messages: &str) -> usize {
    messages
        .lines()
        .filter(|line| *line == "Value: [generated, stored encrypted]")
        .count()
}

#[tokio::test]
async fn add_nextcloud_generates_and_saves_preset_secrets() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(1),
        Reply::Select(0),
        Reply::Text("cloud".into()),
        Reply::Multi(vec![0]),
        Reply::Select(0),
        Reply::Confirm(true),
        Reply::Select(2),
        Reply::Text("cloud".into()),
        Reply::Confirm(true),
        Reply::Select(0),
        Reply::Select(0),
        Reply::Select(0),
        Reply::Text(String::new()),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Multi(Vec::new()),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Confirm(false),
        Reply::Confirm(true),
        Reply::Confirm(false),
    ]);
    add::run(layout, &mut prompt).await?;

    assert!(
        prompt
            .confirm_labels()
            .iter()
            .any(|label| label == "Apply changes and start/restart affected services now?"),
        "apply prompt must ask whether to start or restart affected services"
    );
    assert_eq!(
        prompt.default_for("Stack name"),
        Some("nextcloud".to_owned()),
        "preset flow must prompt for stack name after preset selection with the preset name as default"
    );
    let messages = strip_ansi(&prompt.messages());
    assert!(messages.contains("Available vendored presets:"));
    assert!(
        messages.contains("This is your MariaDB root password (MYSQL_ROOT_PASSWORD)."),
        "generated note must show label and env key"
    );
    assert!(messages.contains("This is your Nextcloud admin password (NEXTCLOUD_ADMIN_PASSWORD)."));
    assert!(
        !messages.contains("Make sure to save it somewhere safe"),
        "generated values must not promise a visible one-time save"
    );
    assert_eq!(
        redaction_markers(&messages),
        3,
        "every generated value must print the redaction marker"
    );
    assert!(
        messages.contains("MYSQL_ROOT_PASSWORD: [generated, stored encrypted]"),
        "summary must record generated secret provenance without the value"
    );

    let manifest_text = std::fs::read_to_string(layout.manifest_path())?;
    let manifest = Manifest::from_toml_str(&manifest_text)?;
    let stack = manifest.stacks.get("cloud").expect("cloud stack");
    assert_eq!(
        stack.secrets,
        vec![
            "MYSQL_PASSWORD".to_owned(),
            "MYSQL_ROOT_PASSWORD".to_owned(),
            "NEXTCLOUD_ADMIN_PASSWORD".to_owned(),
            "NEXTCLOUD_ADMIN_USER".to_owned()
        ]
    );

    let identity = hl_cli::identity::load_identity(layout)?;
    let vault = hl_secrets::load_vault(layout, &identity)?;
    for key in [
        "MYSQL_ROOT_PASSWORD",
        "MYSQL_PASSWORD",
        "NEXTCLOUD_ADMIN_PASSWORD",
    ] {
        let value = vault
            .stack_secret("cloud", key)
            .expect("generated secret must be stored in the vault");
        assert_eq!(value.len(), hl_inspect::GENERATED_PASSWORD_LENGTH);
        assert!(
            value.chars().all(|ch| SAFE_PASSWORD_ALPHABET.contains(ch)),
            "generated secret {key} contains unsafe characters"
        );
        assert!(
            !messages.contains(value),
            "generated secret {key} must never be echoed in CLI output"
        );
        assert!(
            !manifest_text.contains(value),
            "secret values must never be stored in homelab.toml"
        );
    }
    assert_eq!(
        vault.stack_secret("cloud", "NEXTCLOUD_ADMIN_USER"),
        Some("admin")
    );
    assert_eq!(
        prompt.default_for("Nextcloud admin user (NEXTCLOUD_ADMIN_USER)"),
        Some("admin".to_owned())
    );
    Ok(())
}

#[tokio::test]
async fn add_manual_secret_warns_and_marks_weak_values() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(1),
        Reply::Select(0),
        Reply::Text("cloud".into()),
        Reply::Multi(vec![0]),
        Reply::Select(0),
        Reply::Confirm(true),
        Reply::Select(2),
        Reply::Text("cloud".into()),
        Reply::Confirm(true),
        Reply::Select(1),
        Reply::Password("short".into()),
        Reply::Select(0),
        Reply::Select(0),
        Reply::Text(String::new()),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Multi(Vec::new()),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Confirm(false),
        Reply::Confirm(true),
        Reply::Confirm(false),
    ]);
    add::run(layout, &mut prompt).await?;
    let messages = strip_ansi(&prompt.messages());
    assert!(
        messages.contains("Warning:"),
        "short manual secrets must trigger a visible warning"
    );
    assert!(
        messages.contains("[WARN] weak value"),
        "weak manual secrets must be marked in the step summary"
    );
    let identity = hl_cli::identity::load_identity(layout)?;
    let vault = hl_secrets::load_vault(layout, &identity)?;
    assert_eq!(
        vault.stack_secret("cloud", "MYSQL_ROOT_PASSWORD"),
        Some("short")
    );
    Ok(())
}

#[tokio::test]
async fn add_preset_optional_secrets_can_be_skipped() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(1),
        Reply::Select(2),
        Reply::Text("vault".into()),
        Reply::Multi(vec![0]),
        Reply::Select(0),
        Reply::Confirm(true),
        Reply::Select(2),
        Reply::Text("vault".into()),
        Reply::Confirm(true),
        Reply::Select(0),
        Reply::Select(0),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Multi(Vec::new()),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Confirm(false),
        Reply::Confirm(true),
        Reply::Confirm(false),
    ]);
    add::run(layout, &mut prompt).await?;

    let manifest = Manifest::from_toml_str(&std::fs::read_to_string(layout.manifest_path())?)?;
    let stack = manifest.stacks.get("vault").expect("vault stack");
    assert!(stack.secrets.is_empty());
    let identity = hl_cli::identity::load_identity(layout)?;
    let vault = hl_secrets::load_vault(layout, &identity)?;
    assert!(
        vault
            .stack_values("vault")
            .is_none_or(|values| values.is_empty())
    );
    Ok(())
}
