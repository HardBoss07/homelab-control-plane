mod archive;
mod collect;
mod staging;

use std::fs;
use std::path::Path;

use hl_core::{PathLayout, atomic_write_secret_unmanaged};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::error::{SecretsError, SecretsResult};
use crate::totp::{TOTP_ACCOUNT, TOTP_ISSUER, TotpSeed, load_totp};
use crate::vault::{
    VaultIdentity, decrypt_with_identity, decrypt_with_passphrase, encrypt_with_passphrase,
    secrets_io,
};
use archive::Archive;
use collect::collect_entries;

const TOTP_ENTRY_PATH: &str = "secrets/totp.age";

/// Exports `config/` and `secrets/` into a passphrase-encrypted `.age` recovery bundle.
///
/// The operation requires a valid TOTP code before any file is collected.
pub fn export_recovery_bundle(
    layout: &PathLayout,
    identity: &VaultIdentity,
    passphrase: &Zeroizing<String>,
    code: &str,
    unix_time: u64,
    output: &Path,
) -> SecretsResult<()> {
    let seed = load_totp(layout, identity)?;
    seed.verify_code(TOTP_ISSUER, TOTP_ACCOUNT, code, unix_time)?;

    let entries = collect_entries(layout)?;
    let archive = Archive::new(entries).to_bytes(&bundle_key(passphrase))?;
    let ciphertext = encrypt_with_passphrase(passphrase, &archive)?;
    // The operator chooses the destination, so the bundle keeps the creating
    // user's ownership instead of the in-root service handoff.
    atomic_write_secret_unmanaged(output, &ciphertext).map_err(secrets_io)
}

/// Imports a passphrase-encrypted recovery bundle after verifying a TOTP code.
///
/// The archive is authenticated, staged under `runtime/`, and promoted only after
/// every entry is written and validated.
pub fn import_recovery_bundle(
    layout: &PathLayout,
    identity: &VaultIdentity,
    bundle_path: &Path,
    passphrase: &Zeroizing<String>,
    code: &str,
    unix_time: u64,
) -> SecretsResult<()> {
    let ciphertext = fs::read(bundle_path).map_err(|source| SecretsError::Io {
        path: bundle_path.to_path_buf(),
        source,
    })?;
    let plaintext = decrypt_with_passphrase(passphrase, &ciphertext)?;
    let archive = Archive::from_bytes(&plaintext, &bundle_key(passphrase))?;

    let seed = extract_totp_seed(identity, &archive)?;
    seed.verify_code(TOTP_ISSUER, TOTP_ACCOUNT, code, unix_time)?;

    staging::stage_and_promote(layout, &archive.entries)
}

fn bundle_key(passphrase: &str) -> [u8; 32] {
    let digest = Sha256::digest(passphrase.as_bytes());
    let mut key = [0_u8; 32];
    key.copy_from_slice(&digest);
    key
}

fn extract_totp_seed(identity: &VaultIdentity, archive: &Archive) -> SecretsResult<TotpSeed> {
    let entry = archive
        .entries
        .iter()
        .find(|candidate| candidate.path == TOTP_ENTRY_PATH)
        .ok_or_else(|| {
            SecretsError::InvalidBundle("bundle does not contain secrets/totp.age".to_owned())
        })?;
    let plaintext = decrypt_with_identity(identity, &entry.contents)?;
    TotpSeed::from_slice(&plaintext)
}
