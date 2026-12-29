//! Shared vendored preset catalog metadata, formatting, and password safety.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use hl_core::Exposure;
use hl_inspect::{
    GENERATED_PASSWORD_LENGTH, MIN_RECOMMENDED_SECRET_LENGTH, SAFE_PASSWORD_ALPHABET,
    builtin_preset_catalog, builtin_presets, find_preset, find_preset_entry, format_preset_list,
    generate_preset_password, generate_safe_password, preset_catalog, secret_strength_warning,
};
use homelab_tests::TestEnv;

#[test]
fn every_builtin_preset_has_a_valid_catalog_entry() -> Result<()> {
    let presets = builtin_presets();
    let catalog = builtin_preset_catalog();
    assert_eq!(presets.len(), catalog.len());
    for preset in &presets {
        preset.validate()?;
        if preset.name == "portainer" {
            assert!(
                preset.healthcheck(preset.service_name()).is_none(),
                "shell-less portainer image must not define a shell healthcheck"
            );
        } else {
            assert!(
                preset.healthcheck(preset.service_name()).is_some(),
                "preset {} needs a healthcheck",
                preset.name
            );
        }
    }
    for (preset, entry) in presets.iter().zip(&catalog) {
        assert_eq!(entry.name, preset.name);
        assert!(!entry.description.trim().is_empty());
        assert_eq!(entry.image, preset.image);
        assert_eq!(
            entry.services.first().map(String::as_str),
            Some(preset.service_name())
        );
        assert_eq!(entry.default_port, preset.ports.first().copied());
        assert_eq!(entry.recommended_exposure, preset.recommended_exposure);
        assert_eq!(entry.persistent_paths.len(), preset.volumes.len());
        let inspected = preset.to_inspected_source();
        assert_eq!(
            entry.services,
            inspected
                .services
                .iter()
                .map(|service| service.name.clone())
                .collect::<Vec<_>>()
        );

        let mut keys = BTreeSet::new();
        for template in &preset.env_templates {
            assert!(
                hl_core::validation::is_valid_env_key(&template.key),
                "invalid env template key {}",
                template.key
            );
            assert!(keys.insert(template.key.as_str()));
        }
        for secret in &preset.secrets {
            assert!(
                entry.secrets.iter().any(|spec| spec == secret),
                "catalog must include every preset secret"
            );
            assert!(!secret.label.trim().is_empty());
            assert!(!secret.description.trim().is_empty());
            for key in secret.all_env_keys() {
                assert!(hl_core::validation::is_valid_env_key(key));
                assert!(
                    keys.insert(key),
                    "secret key {key} collides with another key in {}",
                    preset.name
                );
            }
        }
    }

    let nextcloud = catalog
        .iter()
        .find(|entry| entry.name == "nextcloud")
        .expect("nextcloud catalog entry");
    assert_eq!(nextcloud.recommended_exposure, Some(Exposure::Public));
    assert_eq!(
        nextcloud
            .secrets
            .iter()
            .map(|secret| secret.env_key.as_str())
            .collect::<Vec<_>>(),
        vec![
            "MYSQL_ROOT_PASSWORD",
            "MYSQL_PASSWORD",
            "NEXTCLOUD_ADMIN_PASSWORD",
            "NEXTCLOUD_ADMIN_USER"
        ]
    );
    assert!(nextcloud.secrets.iter().all(|secret| secret.required));
    let admin_user = nextcloud
        .secrets
        .iter()
        .find(|secret| secret.env_key == "NEXTCLOUD_ADMIN_USER")
        .expect("nextcloud admin user setting");
    assert_eq!(admin_user.default_value.as_deref(), Some("admin"));
    assert!(!admin_user.masked);
    assert!(!admin_user.generatable);
    let hook = nextcloud.backup_hook.as_deref().expect("nextcloud hook");
    assert!(hook.contains("MYSQL_PWD=\"$MYSQL_PASSWORD\" mariadb-dump"));
    assert!(!hook.contains("-p\"$MYSQL_PASSWORD\""));
    let preset = builtin_presets()
        .into_iter()
        .find(|preset| preset.name == "nextcloud")
        .expect("nextcloud preset");
    assert!(
        preset
            .static_env("nextcloud")
            .iter()
            .any(|(key, value)| *key == "MYSQL_HOST" && *value == "nextcloud_db")
    );
    assert!(
        preset
            .healthcheck("nextcloud")
            .is_some_and(|(command, _)| command.contains("status.php"))
    );
    assert!(preset.healthcheck("nextcloud_db").is_some());

    let immich = catalog
        .iter()
        .find(|entry| entry.name == "immich")
        .expect("immich catalog entry");
    assert!(
        immich
            .secrets
            .iter()
            .any(|secret| secret.env_key == "DB_PASSWORD"
                && secret.alias_env_keys == vec!["POSTGRES_PASSWORD".to_owned()])
    );
    assert_eq!(
        immich.backup_hook.as_deref(),
        Some("PGPASSWORD=\"$POSTGRES_PASSWORD\" pg_dump -U immich immich")
    );

    let vaultwarden = catalog
        .iter()
        .find(|entry| entry.name == "vaultwarden")
        .expect("vaultwarden catalog entry");
    assert!(
        vaultwarden
            .secrets
            .iter()
            .any(|secret| secret.env_key == "ADMIN_TOKEN" && !secret.required)
    );
    for name in ["jellyfin", "portainer"] {
        let entry = catalog
            .iter()
            .find(|entry| entry.name == name)
            .expect("builtin entry");
        assert!(entry.secrets.is_empty());
    }
    Ok(())
}

#[test]
fn custom_preset_metadata_and_secret_specs_load_into_the_catalog() -> Result<()> {
    let env = TestEnv::new()?;
    let dir = env.layout().presets_dir();
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        dir.join("custom_app.toml"),
        r#"
name = "custom_app"
description = "Custom demo service"
image = "example/custom:1"
ports = [9000]
recommended_exposure = "zero-trust"
volumes = [{ host_subpath = "data", container_path = "/data", uid = 1000, gid = 1000 }]
env_templates = [{ key = "PUBLIC_URL", template = "https://{host}" }]
secrets = [
  { env_key = "APP_SECRET", label = "App secret", description = "Signs sessions", required = true, generatable = true, alias_env_keys = ["SESSION_SECRET"] }
]
"#,
    )?;

    let entry = find_preset_entry(&dir, "custom_app")?.expect("custom catalog entry");
    assert_eq!(entry.description, "Custom demo service");
    assert_eq!(entry.default_port, Some(9000));
    assert_eq!(entry.recommended_exposure, Some(Exposure::ZeroTrust));
    assert_eq!(entry.persistent_paths[0].service, "custom_app");
    assert_eq!(entry.secrets.len(), 1);
    assert_eq!(entry.secrets[0].env_key, "APP_SECRET");
    assert_eq!(
        entry.secrets[0].alias_env_keys,
        vec!["SESSION_SECRET".to_owned()]
    );

    let mut values = BTreeMap::new();
    entry.secrets[0].insert_value(&mut values, "sample-value");
    assert_eq!(
        values.get("APP_SECRET").map(String::as_str),
        Some("sample-value")
    );
    assert_eq!(
        values.get("SESSION_SECRET").map(String::as_str),
        Some("sample-value")
    );

    let catalog = preset_catalog(&dir)?;
    assert!(catalog.iter().any(|entry| entry.name == "nextcloud"));
    assert!(catalog.iter().any(|entry| entry.name == "custom_app"));
    let preset = find_preset(&dir, "custom_app")?.expect("custom preset");
    assert_eq!(preset.env_templates.len(), 1);
    assert_eq!(preset.env_templates[0].key, "PUBLIC_URL");
    Ok(())
}

#[test]
fn password_generator_outputs_safe_random_characters() {
    let mut seen = BTreeSet::new();
    for _ in 0..16 {
        let password = generate_preset_password();
        assert_eq!(password.len(), GENERATED_PASSWORD_LENGTH);
        assert!(password.len() >= 24);
        for forbidden in ['$', '\'', '"', '\\', ' ', '\t', '\n', '#', '=', ';', '`'] {
            assert!(!password.contains(forbidden));
        }
        assert!(
            password
                .chars()
                .all(|ch| SAFE_PASSWORD_ALPHABET.contains(ch))
        );
        assert!(
            seen.insert(password.to_string()),
            "consecutive generated passwords must differ"
        );
    }
    let long = generate_safe_password(64);
    assert_eq!(long.len(), 64);
    assert!(long.chars().all(|ch| SAFE_PASSWORD_ALPHABET.contains(ch)));

    assert!(secret_strength_warning("short").is_some());
    assert!(secret_strength_warning("").is_some());
    assert!(secret_strength_warning("aaaaaaaaaaaaaa").is_some());
    assert!(secret_strength_warning("A1-bA1-bA1-bA1-b").is_none());
    assert_eq!(MIN_RECOMMENDED_SECRET_LENGTH, 12);
}

#[test]
fn preset_listing_and_json_metadata_support_the_web_console() -> Result<()> {
    let catalog = builtin_preset_catalog();
    let listing = format_preset_list(&catalog);
    assert!(listing.starts_with("Available vendored presets:"));
    assert!(listing.contains("nextcloud: Self-hosted file sync and collaboration platform"));
    assert!(listing.contains(
        "port 80; services: nextcloud, nextcloud_db; secrets: 4; recommended exposure: public"
    ));
    assert!(listing.contains("immich: Photo and video backup platform"));
    assert!(listing.contains("forgejo: Lightweight self-hosted Git service"));

    let json = serde_json::to_value(&catalog)?;
    let nextcloud = json
        .as_array()
        .and_then(|items| items.iter().find(|item| item["name"] == "nextcloud"))
        .expect("nextcloud json entry");
    assert_eq!(nextcloud["default_port"], 80);
    assert_eq!(nextcloud["recommended_exposure"], "public");
    assert_eq!(nextcloud["services"][0], "nextcloud");
    assert_eq!(nextcloud["secrets"][0]["env_key"], "MYSQL_ROOT_PASSWORD");
    assert_eq!(nextcloud["secrets"][0]["label"], "MariaDB root password");
    assert_eq!(nextcloud["secrets"][0]["required"], true);
    assert_eq!(nextcloud["secrets"][0]["generatable"], true);
    assert_eq!(nextcloud["persistent_paths"][1]["service"], "nextcloud_db");
    assert_eq!(nextcloud["persistent_paths"][1]["uid"], 999);
    Ok(())
}
