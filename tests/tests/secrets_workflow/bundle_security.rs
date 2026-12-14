//! Authenticated digest and staged recovery bundle import.

use std::path::PathBuf;

use anyhow::{Result, bail};
use hl_core::{PathLayout, atomic_write_secret, atomic_write_str};
use hl_secrets::{
    SecretsError, TotpSeed, VaultIdentity, decrypt_with_passphrase, encrypt_with_passphrase,
    export_recovery_bundle, import_recovery_bundle, save_vault, store_totp,
};
use homelab_tests::TestEnv;
use zeroize::Zeroizing;

use super::common::{NOW, sample_vault};

fn exported_bundle(env: &TestEnv, identity: &VaultIdentity, seed: &TotpSeed) -> Result<PathBuf> {
    let passphrase = Zeroizing::new("bundle-passphrase".to_owned());
    let code = seed.generate_code("Homelab Control Plane", "admin", NOW)?;
    let bundle = env.layout().root().join("recovery.age");
    export_recovery_bundle(env.layout(), identity, &passphrase, &code, NOW, &bundle)?;
    Ok(bundle)
}

fn staging_dirs(layout: &PathLayout) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(layout.runtime_dir())? {
        let entry = entry?;
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with("bundle-import-")
        {
            found.push(entry.path());
        }
    }
    Ok(found)
}

#[test]
fn tampered_manifest_is_rejected_before_any_write() -> Result<()> {
    let source = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    let seed = TotpSeed::generate();
    save_vault(source.layout(), &identity, &sample_vault())?;
    store_totp(source.layout(), &identity, &seed)?;
    atomic_write_str(&source.layout().manifest_path(), "name = \"source\"\n")?;
    let bundle = exported_bundle(&source, &identity, &seed)?;

    let passphrase = Zeroizing::new("bundle-passphrase".to_owned());
    let code = seed.generate_code("Homelab Control Plane", "admin", NOW)?;
    let ciphertext = std::fs::read(&bundle)?;
    let mut plaintext = decrypt_with_passphrase(&passphrase, &ciphertext)?.to_vec();
    let index = plaintext.len() / 2;
    plaintext[index] ^= 0x01;
    let tampered = encrypt_with_passphrase(&passphrase, &plaintext)?;
    std::fs::write(&bundle, tampered)?;

    let target = TestEnv::new()?;
    atomic_write_str(&target.layout().manifest_path(), "name = \"original\"\n")?;
    atomic_write_secret(&target.layout().vault_path(), b"original-vault")?;

    match import_recovery_bundle(target.layout(), &identity, &bundle, &passphrase, &code, NOW) {
        Err(SecretsError::InvalidBundle(_)) => {}
        other => bail!("expected an invalid bundle, got {other:?}"),
    }
    assert_eq!(
        std::fs::read_to_string(target.layout().manifest_path())?,
        "name = \"original\"\n"
    );
    assert_eq!(
        std::fs::read(target.layout().vault_path())?,
        b"original-vault"
    );
    assert!(staging_dirs(target.layout())?.is_empty());
    Ok(())
}

#[test]
fn corrupt_bundle_leaves_the_existing_tree_and_promotion_backups_untouched() -> Result<()> {
    let source = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    let seed = TotpSeed::generate();
    save_vault(source.layout(), &identity, &sample_vault())?;
    store_totp(source.layout(), &identity, &seed)?;
    let bundle = exported_bundle(&source, &identity, &seed)?;

    let mut ciphertext = std::fs::read(&bundle)?;
    let index = ciphertext.len().saturating_sub(8);
    ciphertext[index] ^= 0xff;
    std::fs::write(&bundle, ciphertext)?;

    let target = TestEnv::new()?;
    atomic_write_str(&target.layout().manifest_path(), "name = \"original\"\n")?;
    atomic_write_secret(&target.layout().vault_path(), b"original-vault")?;

    let passphrase = Zeroizing::new("bundle-passphrase".to_owned());
    let code = seed.generate_code("Homelab Control Plane", "admin", NOW)?;
    assert!(
        import_recovery_bundle(target.layout(), &identity, &bundle, &passphrase, &code, NOW)
            .is_err()
    );

    assert_eq!(
        std::fs::read_to_string(target.layout().manifest_path())?,
        "name = \"original\"\n"
    );
    assert_eq!(
        std::fs::read(target.layout().vault_path())?,
        b"original-vault"
    );
    assert!(staging_dirs(target.layout())?.is_empty());
    let backups = std::fs::read_dir(target.layout().root())?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .contains("import-backup")
        })
        .count();
    assert_eq!(
        backups, 0,
        "a failed import must not leave promotion backups"
    );
    Ok(())
}
