use anyhow::{Result, bail};
use hl_core::{atomic_write_secret, atomic_write_str};
use hl_secrets::{
    SecretsError, TotpSeed, VaultIdentity, encrypt_with_passphrase, export_recovery_bundle,
    import_recovery_bundle, load_totp, load_vault, save_vault, store_totp,
};
use hmac::{Hmac, Mac};
use homelab_tests::TestEnv;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::common::{NOW, mutate_code, sample_vault};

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
    assert_eq!(restored.admin_value("cf_api_token"), Some("admin-token"));
    assert_eq!(
        restored.stack_secret("web_app", "JWT_SECRET"),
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
fn recovery_bundle_rejects_archive_above_the_entry_limit() -> Result<()> {
    let target = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    let passphrase = Zeroizing::new("boundary-passphrase".to_owned());

    // The archive MAC key is the SHA-256 digest of the passphrase, so a test
    // can hand-craft an authenticated archive without the crate-private
    // Archive type.
    let key = Sha256::digest(passphrase.as_bytes());

    // A header claiming 4097 entries, one past the MAX_ENTRIES=4096 limit.
    let mut body = Vec::new();
    body.extend_from_slice(b"HLRECOV2");
    body.extend_from_slice(&(4096_u32 + 1).to_be_bytes());
    let mut mac = Hmac::<Sha256>::new_from_slice(&key)?;
    mac.update(&body);
    body.extend_from_slice(&mac.finalize().into_bytes());

    let bundle = target.layout().root().join("oversized-recovery.age");
    atomic_write_secret(&bundle, &encrypt_with_passphrase(&passphrase, &body)?)?;

    let err = import_recovery_bundle(
        target.layout(),
        &identity,
        &bundle,
        &passphrase,
        "000000",
        NOW,
    )
    .expect_err("an archive above the entry limit must be rejected");
    assert!(
        err.to_string().contains("too many entries"),
        "the error must name the entry-count limit: {err}"
    );

    // Exactly at the limit the count gate must pass and parsing must fail
    // later on the missing entry payloads.
    let mut body = Vec::new();
    body.extend_from_slice(b"HLRECOV2");
    body.extend_from_slice(&4096_u32.to_be_bytes());
    let mut mac = Hmac::<Sha256>::new_from_slice(&key)?;
    mac.update(&body);
    body.extend_from_slice(&mac.finalize().into_bytes());
    atomic_write_secret(&bundle, &encrypt_with_passphrase(&passphrase, &body)?)?;

    let err = import_recovery_bundle(
        target.layout(),
        &identity,
        &bundle,
        &passphrase,
        "000000",
        NOW,
    )
    .expect_err("an archive at the limit without entry data must fail parsing");
    assert!(
        !err.to_string().contains("too many entries"),
        "the limit itself must accept 4096 entries: {err}"
    );
    assert!(!target.layout().manifest_path().exists());
    Ok(())
}
