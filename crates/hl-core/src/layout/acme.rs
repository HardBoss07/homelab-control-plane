//! Pre-creation and ownership repair for the Traefik ACME challenge file.
//!
//! Traefik stores Let's Encrypt challenge state in `acme.json` and refuses
//! to start when the file is world-readable. A file first created by a root
//! Traefik container cannot later be re-permissioned by the unprivileged
//! `homelab` user, so the control plane pre-creates the file and repairs
//! legacy root-owned copies before the proxy starts.

use std::fs;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::constants::HOMELAB_USER;
use crate::error::{CoreError, CoreResult};
use crate::host::{process_is_root, user_uid_gid};

use super::PathLayout;

/// POSIX mode required on the ACME challenge file.
pub const ACME_FILE_MODE: u32 = 0o600;

impl PathLayout {
    /// Returns the path of the ACME challenge file consumed by Traefik.
    #[must_use]
    pub fn acme_file_path(&self) -> PathBuf {
        self.acme_dir().join("acme.json")
    }

    /// Pre-creates `acme.json` with mode `0600` before Traefik starts.
    ///
    /// A root-owned legacy file is repaired when the process runs as root.
    /// Otherwise the error names the exact command that hands the file back
    /// to the `homelab` user.
    pub fn ensure_acme_file(&self) -> CoreResult<()> {
        let dir = self.acme_dir();
        fs::create_dir_all(&dir).map_err(|source| CoreError::Io {
            path: dir.clone(),
            source,
        })?;
        let path = self.acme_file_path();

        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(CoreError::Validation(format!(
                        "ACME storage {} is a symlink; refusing to follow it",
                        path.display()
                    )));
                }
                self.repair_acme_file(&path, &meta)
            }
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                self.create_acme_file(&path)
            }
            Err(source) => Err(CoreError::Io {
                path: path.clone(),
                source,
            }),
        }
    }

    fn create_acme_file(&self, path: &Path) -> CoreResult<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true).mode(ACME_FILE_MODE);
        let file = options.open(path).map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        file.sync_all().map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        fs::set_permissions(path, fs::Permissions::from_mode(ACME_FILE_MODE)).map_err(
            |source| CoreError::Io {
                path: path.to_path_buf(),
                source,
            },
        )?;
        // A root process hands the fresh file to the homelab user so a later
        // unprivileged run can still repair it.
        if process_is_root()
            && let Some((uid, gid)) = user_uid_gid(HOMELAB_USER)
        {
            std::os::unix::fs::chown(path, Some(uid), Some(gid)).map_err(|source| {
                CoreError::Io {
                    path: path.to_path_buf(),
                    source,
                }
            })?;
        }
        Ok(())
    }

    fn repair_acme_file(&self, path: &Path, meta: &fs::Metadata) -> CoreResult<()> {
        if meta.uid() == 0 {
            if !process_is_root() {
                return Err(CoreError::AcmeOwnership {
                    path: path.to_path_buf(),
                    fix: format!(
                        "sudo chown {HOMELAB_USER}:{HOMELAB_USER} {}",
                        path.display()
                    ),
                });
            }
            let Some((uid, gid)) = user_uid_gid(HOMELAB_USER) else {
                return Err(CoreError::Validation(format!(
                    "ACME storage {} is owned by root, but user `{HOMELAB_USER}` could not be resolved",
                    path.display()
                )));
            };
            std::os::unix::fs::chown(path, Some(uid), Some(gid)).map_err(|source| {
                CoreError::Io {
                    path: path.to_path_buf(),
                    source,
                }
            })?;
        }
        let current = meta.mode() & 0o777;
        if current != ACME_FILE_MODE {
            fs::set_permissions(path, fs::Permissions::from_mode(ACME_FILE_MODE)).map_err(
                |source| match source.kind() {
                    std::io::ErrorKind::PermissionDenied if meta.uid() == 0 => {
                        CoreError::AcmeOwnership {
                            path: path.to_path_buf(),
                            fix: format!(
                                "sudo chown {HOMELAB_USER}:{HOMELAB_USER} {}",
                                path.display()
                            ),
                        }
                    }
                    std::io::ErrorKind::PermissionDenied => CoreError::Validation(format!(
                        "ACME storage {} is owned by UID {} and cannot be repaired; run `sudo chown {HOMELAB_USER}:{HOMELAB_USER} {}`",
                        path.display(),
                        meta.uid(),
                        path.display()
                    )),
                    _ => CoreError::Io {
                        path: path.to_path_buf(),
                        source,
                    },
                },
            )?;
        }
        Ok(())
    }
}
