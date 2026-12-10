mod archive;

use std::fs;
use std::path::{Path, PathBuf};

use hl_core::{PathLayout, atomic_write, atomic_write_secret};
use zeroize::Zeroizing;

use crate::error::{SecretsError, SecretsResult};
use crate::totp::{TotpSeed, load_totp};
use crate::vault::{
    VaultIdentity, decrypt_with_identity, decrypt_with_passphrase, encrypt_with_passphrase,
    secrets_io,
};
use archive::{Archive, ArchiveEntry};

const TOTP_ISSUER: &str = "Homelab Control Plane";
const TOTP_ACCOUNT: &str = "admin";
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
    let archive = Archive::new(entries).to_bytes()?;
    let ciphertext = encrypt_with_passphrase(passphrase, &archive)?;
    atomic_write_secret(output, &ciphertext).map_err(secrets_io)
}

/// Imports a passphrase-encrypted recovery bundle after verifying a TOTP code.
///
/// All archive paths are validated before any file is written. Files are restored atomically.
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
    let archive = Archive::from_bytes(&plaintext)?;

    let seed = extract_totp_seed(identity, &archive)?;
    seed.verify_code(TOTP_ISSUER, TOTP_ACCOUNT, code, unix_time)?;

    let mut planned = Vec::with_capacity(archive.entries.len());
    for entry in &archive.entries {
        planned.push((target_for(layout, &entry.path)?, entry));
    }

    for (target, entry) in planned {
        let is_secret = entry.path.starts_with("secrets/");
        let result = if is_secret {
            atomic_write_secret(&target, &entry.contents)
        } else {
            atomic_write(&target, &entry.contents)
        };
        result.map_err(secrets_io)?;
    }
    Ok(())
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
    TotpSeed::from_bytes(plaintext.to_vec())
}

fn collect_entries(layout: &PathLayout) -> SecretsResult<Vec<ArchiveEntry>> {
    let mut entries = Vec::new();
    for base in ["config", "secrets"] {
        let dir = layout.root().join(base);
        if dir.is_dir() {
            collect_dir(layout.root(), &dir, &mut entries)?;
        }
    }
    entries.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(entries)
}

fn collect_dir(root: &Path, dir: &Path, entries: &mut Vec<ArchiveEntry>) -> SecretsResult<()> {
    let mut children = fs::read_dir(dir)
        .map_err(|source| SecretsError::Io {
            path: dir.to_path_buf(),
            source,
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|source| SecretsError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
    children.sort_by_key(std::fs::DirEntry::file_name);

    for child in children {
        let file_type = child.file_type().map_err(|source| SecretsError::Io {
            path: child.path(),
            source,
        })?;
        let path = child.path();
        if file_type.is_dir() {
            collect_dir(root, &path, entries)?;
        } else if file_type.is_file() {
            if child.file_name().to_string_lossy().ends_with(".tmp") {
                continue;
            }
            let relative = path.strip_prefix(root).map_err(|_| {
                SecretsError::InvalidBundle(format!(
                    "{} is outside the control plane root",
                    path.display()
                ))
            })?;
            let normalized = relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let contents = fs::read(&path).map_err(|source| SecretsError::Io {
                path: path.clone(),
                source,
            })?;
            entries.push(ArchiveEntry {
                path: normalized,
                contents,
            });
        }
    }
    Ok(())
}

fn target_for(layout: &PathLayout, entry_path: &str) -> SecretsResult<PathBuf> {
    let invalid = || SecretsError::InvalidBundle(format!("unsafe archive path: {entry_path}"));
    if entry_path.is_empty()
        || entry_path.starts_with('/')
        || entry_path.contains('\\')
        || entry_path.contains('\0')
    {
        return Err(invalid());
    }

    let components: Vec<&str> = entry_path.split('/').collect();
    if components.len() < 2 || !matches!(components[0], "config" | "secrets") {
        return Err(invalid());
    }
    if components
        .iter()
        .any(|component| component.is_empty() || matches!(*component, "." | ".."))
    {
        return Err(invalid());
    }

    let mut target = layout.root().to_path_buf();
    for component in components {
        target.push(component);
    }
    Ok(target)
}
