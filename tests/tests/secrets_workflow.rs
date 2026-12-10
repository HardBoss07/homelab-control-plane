use anyhow::{Context, Result, bail};
use hl_core::{PathLayout, atomic_write_secret, atomic_write_str};
use hl_secrets::{
    SecretsError, TotpSeed, VaultData, VaultIdentity, escape_env_value, export_recovery_bundle,
    import_recovery_bundle, load_totp, load_vault, materialize_stack_env, render_env_file,
    save_vault, store_totp,
};
use homelab_tests::TestEnv;
use zeroize::Zeroizing;

const NOW: u64 = 1_700_000_000;

fn mutate_code(code: &str) -> String {
    let mut characters: Vec<char> = code.chars().collect();
    if let Some(first) = characters.first_mut() {
        *first = if *first == '0' { '1' } else { '0' };
    }
    characters.into_iter().collect()
}

fn sample_vault() -> VaultData {
    let mut vault = VaultData::new();
    vault.set_admin("cf_api_token", "admin-token");
    vault.set_stack_secret("web_app", "DATABASE_URL", "postgres://user:pass@db/app");
    vault.set_stack_secret("web_app", "JWT_SECRET", "jwt-value");
    vault.set_stack_secret("other", "OTHER_SECRET", "other-value");
    vault
}

#[test]
fn x25519_vault_round_trip_and_identity_parsing() -> Result<()> {
    let identity = VaultIdentity::generate();
    assert!(identity.recipient_string().starts_with("age1"));

    let secret_key = identity.secret_key();
    assert!(secret_key.starts_with("AGE-SECRET-KEY-1"));
    let restored = VaultIdentity::from_secret_key(&secret_key)?;
    assert_eq!(identity.recipient_string(), restored.recipient_string());

    let ciphertext = hl_secrets::encrypt_with_identity(&identity, b"payload")?;
    let text = String::from_utf8(ciphertext.clone())?;
    assert!(text.contains("-----BEGIN AGE ENCRYPTED FILE-----"));
    let plaintext = hl_secrets::decrypt_with_identity(&restored, &ciphertext)?;
    assert_eq!(&plaintext[..], b"payload");

    let other = VaultIdentity::generate();
    assert!(hl_secrets::decrypt_with_identity(&other, &ciphertext).is_err());
    assert!(VaultIdentity::from_secret_key("not-a-key").is_err());
    Ok(())
}

#[test]
fn vault_file_persists_admin_and_stack_secrets_separately() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    let mut vault = sample_vault();

    save_vault(env.layout(), &identity, &vault)?;
    assert!(env.layout().vault_path().is_file());
    assert!(!env.layout().vault_path().with_extension("age.tmp").exists());

    let loaded = load_vault(env.layout(), &identity)?;
    assert_eq!(
        loaded.admin_value("cf_api_token").as_deref(),
        Some("admin-token")
    );
    assert_eq!(
        loaded.stack_secret("web_app", "DATABASE_URL").as_deref(),
        Some("postgres://user:pass@db/app")
    );
    assert_eq!(loaded.stacks.len(), 2);
    assert!(loaded.stack_values("missing").is_none());

    let raw = std::fs::read_to_string(env.layout().vault_path())?;
    assert!(
        !raw.contains("admin-token"),
        "vault must be encrypted at rest"
    );
    assert!(format!("{vault:?}").contains("cf_api_token"));
    assert!(!format!("{vault:?}").contains("admin-token"));

    vault.remove_admin("cf_api_token");
    assert!(vault.admin_value("cf_api_token").is_none());
    assert!(vault.remove_stack("other").is_some());

    let text = vault.to_toml_string()?;
    assert!(text.contains("[stacks.web_app]"));
    let reparsed = VaultData::from_toml_str(&text)?;
    assert_eq!(
        reparsed.stack_secret("web_app", "JWT_SECRET").as_deref(),
        Some("jwt-value")
    );
    Ok(())
}

#[test]
fn totp_seed_generates_uri_qr_and_verifies_time_window() -> Result<()> {
    let seed = TotpSeed::generate();
    assert_eq!(seed.secret_bytes().len(), 20);

    let uri = seed.uri("Homelab Control Plane", "admin")?;
    assert!(uri.starts_with("otpauth://totp/"), "unexpected uri: {uri}");
    assert!(uri.contains("issuer=Homelab%20Control%20Plane"));

    let qr = seed.qr_ascii("Homelab Control Plane", "admin")?;
    assert!(qr.contains("##"));
    assert!(qr.lines().count() > 20);

    let code = seed.generate_code("Homelab Control Plane", "admin", NOW)?;
    assert_eq!(code.len(), 6);
    assert!(code.chars().all(|character| character.is_ascii_digit()));
    seed.verify_code("Homelab Control Plane", "admin", &code, NOW)?;
    seed.verify_code("Homelab Control Plane", "admin", &code, NOW + 30)?;

    let wrong = mutate_code(&code);
    assert!(matches!(
        seed.verify_code("Homelab Control Plane", "admin", &wrong, NOW),
        Err(SecretsError::InvalidTotpCode(_))
    ));
    assert!(
        seed.verify_code("Homelab Control Plane", "admin", "12ab56", NOW)
            .is_err()
    );
    assert!(
        seed.verify_code("Homelab Control Plane", "admin", &code, NOW + 300)
            .is_err()
    );
    assert!(TotpSeed::from_bytes(vec![0_u8; 8]).is_err());
    Ok(())
}

#[test]
fn totp_seed_is_encrypted_at_rest() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    let seed = TotpSeed::generate();

    store_totp(env.layout(), &identity, &seed)?;
    let raw = std::fs::read(env.layout().totp_path())?;
    assert!(String::from_utf8_lossy(&raw).contains("BEGIN AGE ENCRYPTED FILE"));

    let loaded = load_totp(env.layout(), &identity)?;
    assert_eq!(loaded.secret_bytes(), seed.secret_bytes());

    let other = VaultIdentity::generate();
    assert!(load_totp(env.layout(), &other).is_err());
    Ok(())
}

#[test]
fn scoped_env_contains_only_selected_stack_keys() -> Result<()> {
    let env = TestEnv::new()?;
    let vault = sample_vault();
    let keys = vec!["DATABASE_URL".to_owned(), "JWT_SECRET".to_owned()];

    let path = materialize_stack_env(env.layout(), "web_app", &vault, &keys)?;
    assert_eq!(path, env.layout().runtime_stack_dir("web_app").join(".env"));
    let rendered = std::fs::read_to_string(&path)?;
    assert!(rendered.contains("DATABASE_URL=postgres://user:pass@db/app"));
    assert!(rendered.contains("JWT_SECRET=jwt-value"));
    assert!(!rendered.contains("admin-token"));
    assert!(!rendered.contains("other-value"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path)?.permissions().mode() & 0o777;
        assert_eq!(
            mode, 0o600,
            "scoped .env must be readable only by the owner"
        );
    }

    let missing = vec!["MISSING_KEY".to_owned()];
    assert!(matches!(
        materialize_stack_env(env.layout(), "web_app", &vault, &missing),
        Err(SecretsError::MissingKey(_))
    ));
    assert!(materialize_stack_env(env.layout(), "ghost", &vault, &keys).is_err());
    Ok(())
}

#[test]
fn env_values_are_escaped_for_compose_parsing() -> Result<()> {
    assert_eq!(escape_env_value("plain"), "plain");
    assert_eq!(escape_env_value(""), "\"\"");
    assert_eq!(escape_env_value("hello world"), "'hello world'");
    assert_eq!(escape_env_value("cost is $5"), "'cost is $5'");
    assert_eq!(escape_env_value("line1\nline2"), "'line1\nline2'");
    assert_eq!(escape_env_value("isn't"), "\"isn't\"");
    assert_eq!(escape_env_value("a\\b\"c\n$d"), "'a\\b\"c\n$d'");
    assert_eq!(escape_env_value("a'b\"c\n$d"), "\"a'b\\\"c\\n\\$d\"");

    let entries = vec![
        ("APP_NAME".to_owned(), "my app".to_owned()),
        ("MULTILINE".to_owned(), "one\ntwo".to_owned()),
    ];
    let rendered = render_env_file(&entries)?;
    assert_eq!(rendered, "APP_NAME='my app'\nMULTILINE='one\ntwo'\n");

    assert!(render_env_file(&[("BAD-KEY".to_owned(), "x".to_owned())]).is_err());
    Ok(())
}

#[test]
fn recovery_bundle_export_import_requires_totp_and_passphrase() -> Result<()> {
    let source = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    let seed = TotpSeed::generate();
    let v = sample_vault();

    let manifest = "[node]\nname = \"node-01\"\n";
    atomic_write_str(&source.layout().manifest_path(), manifest)?;
    atomic_write_str(
        &source.layout().presets_dir().join("custom.toml"),
        "preset = \"custom\"\n",
    )?;
    atomic_write_secret(
        &source.layout().root().join("config/draft.tmp"),
        b"ignore me",
    )?;
    save_vault(source.layout(), &identity, &v)?;
    store_totp(source.layout(), &identity, &seed)?;

    let passphrase = Zeroizing::new("correct horse battery staple".to_owned());
    let code = seed.generate_code("Homelab Control Plane", "admin", NOW)?;
    let bundle = source.layout().root().join("recovery.age");

    export_recovery_bundle(source.layout(), &identity, &passphrase, &code, NOW, &bundle)?;
    assert!(bundle.is_file());
    let bundle_bytes = std::fs::read(&bundle)?;
    assert!(String::from_utf8_lossy(&bundle_bytes).contains("BEGIN AGE ENCRYPTED FILE"));

    let target = TestEnv::new()?;
    import_recovery_bundle(target.layout(), &identity, &bundle, &passphrase, &code, NOW)?;

    assert_eq!(
        std::fs::read_to_string(target.layout().manifest_path())?,
        manifest
    );
    assert_eq!(
        std::fs::read_to_string(target.layout().presets_dir().join("custom.toml"))?,
        "preset = \"custom\"\n"
    );
    assert!(!target.layout().root().join("config/draft.tmp").exists());
    let restored = load_vault(target.layout(), &identity)?;
    assert_eq!(
        restored.admin_value("cf_api_token").as_deref(),
        Some("admin-token")
    );
    assert_eq!(
        restored.stack_secret("web_app", "JWT_SECRET").as_deref(),
        Some("jwt-value")
    );
    let restored_seed = load_totp(target.layout(), &identity)?;
    restored_seed.verify_code("Homelab Control Plane", "admin", &code, NOW)?;
    Ok(())
}

#[test]
fn recovery_bundle_rejects_bad_code_and_passphrase() -> Result<()> {
    let source = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    let seed = TotpSeed::generate();
    save_vault(source.layout(), &identity, &sample_vault())?;
    store_totp(source.layout(), &identity, &seed)?;
    atomic_write_str(&source.layout().manifest_path(), "name = \"x\"\n")?;

    let passphrase = Zeroizing::new("bundle-passphrase".to_owned());
    let code = seed.generate_code("Homelab Control Plane", "admin", NOW)?;
    let bundle = source.layout().root().join("recovery.age");

    let wrong_code = mutate_code(&code);
    match export_recovery_bundle(
        source.layout(),
        &identity,
        &passphrase,
        &wrong_code,
        NOW,
        &bundle,
    ) {
        Err(SecretsError::InvalidTotpCode(_)) => {}
        other => bail!("expected invalid TOTP code, got {other:?}"),
    }
    assert!(!bundle.exists());

    export_recovery_bundle(source.layout(), &identity, &passphrase, &code, NOW, &bundle)?;

    let target = TestEnv::new()?;
    let wrong_passphrase = Zeroizing::new("wrong passphrase".to_owned());
    assert!(
        import_recovery_bundle(
            target.layout(),
            &identity,
            &bundle,
            &wrong_passphrase,
            &code,
            NOW,
        )
        .is_err()
    );
    assert!(!target.layout().manifest_path().exists());

    assert!(matches!(
        import_recovery_bundle(
            target.layout(),
            &identity,
            &bundle,
            &passphrase,
            &wrong_code,
            NOW,
        ),
        Err(SecretsError::InvalidTotpCode(_))
    ));
    assert!(!target.layout().manifest_path().exists());

    let other_identity = VaultIdentity::generate();
    assert!(
        import_recovery_bundle(
            target.layout(),
            &other_identity,
            &bundle,
            &passphrase,
            &code,
            NOW,
        )
        .is_err()
    );

    let missing = source.layout().root().join("missing-recovery.age");
    assert!(
        import_recovery_bundle(
            target.layout(),
            &identity,
            &missing,
            &passphrase,
            &code,
            NOW,
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn path_layout_root_is_used_for_all_artifacts() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = PathLayout::new(env.layout().root());
    let identity = VaultIdentity::generate();
    save_vault(&layout, &identity, &sample_vault())?;

    assert!(layout.vault_path().starts_with(env.layout().root()));
    let rendered = load_vault(&layout, &identity)?.to_toml_string()?;
    assert!(rendered.contains("web_app"));
    Ok(())
}

#[test]
fn vault_data_round_trips_through_toml() -> Result<()> {
    let vault = sample_vault();
    let text = vault.to_toml_string()?;
    let parsed = VaultData::from_toml_str(&text).context("vault TOML must parse")?;
    assert_eq!(parsed.admin, vault.admin);
    assert_eq!(parsed.stacks, vault.stacks);
    Ok(())
}
