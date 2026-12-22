use anyhow::{Context, Result};
use hl_secrets::{VaultData, VaultIdentity, load_vault, save_vault};
use homelab_tests::TestEnv;

use super::common::sample_vault;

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
fn master_identity_renders_a_scannable_half_block_qr() -> Result<()> {
    let identity = VaultIdentity::generate();
    let qr = identity.qr_ascii()?;
    assert!(
        qr.chars()
            .any(|character| matches!(character, ' ' | '▀' | '▄'))
    );
    assert!(!qr.contains('#'), "QR must not use legacy hash modules");
    assert!(
        qr.lines()
            .all(|line| line.starts_with("██") && line.ends_with("██")),
        "two-module left and right quiet zones must frame every row"
    );
    assert!(qr.lines().count() > 10, "QR must contain multiple rows");
    assert!(!qr.contains("##"), "QR must not use legacy hash framing");
    assert_eq!(identity.qr_ascii()?, qr);
    assert_ne!(VaultIdentity::generate().qr_ascii()?, qr);
    Ok(())
}

#[test]
fn recipient_renders_a_half_block_qr_distinct_from_the_secret_key() -> Result<()> {
    let identity = VaultIdentity::generate();
    let qr = identity.recipient_qr_ascii()?;
    assert!(
        qr.chars()
            .any(|character| matches!(character, ' ' | '▀' | '▄' | '█')),
        "QR must contain rendered modules"
    );
    assert!(!qr.contains('#'), "QR must not use legacy hash modules");
    assert!(
        qr.lines()
            .all(|line| line.starts_with("██") && line.ends_with("██")),
        "two-module left and right quiet zones must frame every row"
    );
    assert!(qr.lines().count() > 10, "QR must contain multiple rows");
    assert_eq!(identity.recipient_qr_ascii()?, qr);
    assert_ne!(VaultIdentity::generate().recipient_qr_ascii()?, qr);
    assert_ne!(
        qr,
        identity.qr_ascii()?,
        "recipient QR must encode the recipient, not the secret key"
    );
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
    assert_eq!(loaded.admin_value("cf_api_token"), Some("admin-token"));
    assert_eq!(
        loaded.stack_secret("web_app", "DATABASE_URL"),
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
        reparsed.stack_secret("web_app", "JWT_SECRET"),
        Some("jwt-value")
    );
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
