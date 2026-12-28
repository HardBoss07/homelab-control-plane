//! Preset secret and setting metadata alignment for the built-in catalog.
//!
//! Covers Prompt 22 findings F-15a and F-21c: Forgejo security secrets must be
//! declared as required with generator metadata, `NEXTCLOUD_ADMIN_USER` must be
//! classified as a visible non-secret setting, and the `required` flag must be
//! consistent across every preset that has a single source of truth.

use anyhow::Result;
use hl_inspect::{PresetSecretSpec, builtin_preset_catalog, builtin_presets};

fn entry(name: &str) -> Result<hl_inspect::PresetCatalogEntry> {
    builtin_preset_catalog()
        .into_iter()
        .find(|candidate| candidate.name == name)
        .ok_or_else(|| anyhow::anyhow!("builtin catalog is missing preset '{name}'"))
}

fn secret<'a>(
    entry: &'a hl_inspect::PresetCatalogEntry,
    env_key: &str,
) -> Result<&'a PresetSecretSpec> {
    entry
        .secrets
        .iter()
        .find(|candidate| candidate.env_key == env_key)
        .ok_or_else(|| anyhow::anyhow!("preset {} is missing secret '{env_key}'", entry.name))
}

#[test]
fn forgejo_declares_required_security_secrets() -> Result<()> {
    let forgejo = entry("forgejo")?;
    let keys = secret(&forgejo, "FORGEJO__security__SECRET_KEY")?;
    let token = secret(&forgejo, "FORGEJO__security__INTERNAL_TOKEN")?;

    for spec in [keys, token] {
        assert!(spec.required, "{} must be required", spec.env_key);
        assert!(spec.generatable, "{} must be generatable", spec.env_key);
        assert!(spec.masked, "{} must stay masked", spec.env_key);
        assert!(
            !spec.label.trim().is_empty(),
            "{} needs a label",
            spec.env_key
        );
        assert!(
            !spec.description.trim().is_empty(),
            "{} needs a description",
            spec.env_key
        );
        let lowered = spec.description.to_ascii_lowercase();
        assert!(
            !lowered.contains("optional") && !lowered.contains("omitted"),
            "{} description must not imply the value is optional",
            spec.env_key
        );
    }

    // The preset metadata must validate structurally rather than fail silently.
    let preset = builtin_presets()
        .into_iter()
        .find(|candidate| candidate.name == "forgejo")
        .ok_or_else(|| anyhow::anyhow!("forgejo preset missing"))?;
    preset.validate()?;
    assert_eq!(
        forgejo
            .secrets
            .iter()
            .map(|spec| spec.env_key.as_str())
            .collect::<Vec<_>>(),
        vec![
            "FORGEJO__security__SECRET_KEY",
            "FORGEJO__security__INTERNAL_TOKEN"
        ]
    );
    Ok(())
}

#[test]
fn nextcloud_admin_user_is_a_visible_setting() -> Result<()> {
    let nextcloud = entry("nextcloud")?;
    let admin_user = secret(&nextcloud, "NEXTCLOUD_ADMIN_USER")?;

    assert!(admin_user.required, "the admin user name is required");
    assert!(
        !admin_user.masked,
        "NEXTCLOUD_ADMIN_USER must be a visible setting, not a masked secret"
    );
    assert!(
        !admin_user.generatable,
        "a username must not be randomly generated"
    );
    assert_eq!(admin_user.default_value.as_deref(), Some("admin"));
    assert!(admin_user.alias_env_keys.is_empty());

    // The three real Nextcloud secrets stay required and masked.
    for key in [
        "MYSQL_ROOT_PASSWORD",
        "MYSQL_PASSWORD",
        "NEXTCLOUD_ADMIN_PASSWORD",
    ] {
        let spec = secret(&nextcloud, key)?;
        assert!(spec.required, "{key} must be required");
        assert!(spec.masked, "{key} must stay masked");
    }
    Ok(())
}

#[test]
fn required_flags_are_consistent_across_presets() -> Result<()> {
    // Presets whose every declared secret is required for a working deployment.
    for name in ["nextcloud", "immich", "forgejo"] {
        let catalog = entry(name)?;
        assert!(
            !catalog.secrets.is_empty(),
            "{name} must declare at least one secret"
        );
        for spec in &catalog.secrets {
            assert!(
                spec.required,
                "{}.{env_key} must be required",
                name,
                env_key = spec.env_key
            );
        }
    }

    // Vaultwarden admin token and SMTP password are intentionally optional.
    let vaultwarden = entry("vaultwarden")?;
    for key in ["ADMIN_TOKEN", "SMTP_PASSWORD"] {
        let spec = secret(&vaultwarden, key)?;
        assert!(!spec.required, "vaultwarden {key} is optional by design");
    }

    // Jellyfin and Portainer declare no secrets at all.
    for name in ["jellyfin", "portainer"] {
        assert!(entry(name)?.secrets.is_empty(), "{name} has no secrets");
    }

    // Immich database password fans out to its alias and stays required.
    let immich = entry("immich")?;
    let db_password = secret(&immich, "DB_PASSWORD")?;
    assert!(db_password.required);
    assert_eq!(
        db_password.alias_env_keys,
        vec!["POSTGRES_PASSWORD".to_owned()]
    );
    Ok(())
}
