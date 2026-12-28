use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

use crate::error::{CoreError, CoreResult};
use crate::ownership::handoff_owner;

use super::PathLayout;
use super::{LOGS_DIR_MODE, SECRETS_DIR_MODE, TRANSACTIONS_DIR_MODE};

impl PathLayout {
    /// Creates all top-level control plane directories and enforces `0700` on `secrets/`.
    ///
    /// Root-invoked runs hand every directory, including the root itself and
    /// any intermediate directories inside the root, to the `homelab` service
    /// account so the daemon keeps write access to its own tree.
    pub fn ensure_base_dirs(&self) -> CoreResult<()> {
        let dirs = [
            self.config_dir(),
            self.presets_dir(),
            self.sources_dir(),
            self.secrets_dir(),
            self.logs_dir(),
            self.runtime_dir(),
            self.traefik_dir(),
            self.traefik_dir().join("letsencrypt"),
            self.cloudflared_dir(),
            self.cloudflared_secrets_dir(),
            self.acme_dir(),
            self.runtime_stacks_dir(),
            self.data_dir(),
            self.staging_dir(),
        ];

        let logs = self.logs_dir();
        for dir in &dirs {
            if dir == &logs {
                continue;
            }
            fs::create_dir_all(dir).map_err(|source| CoreError::Io {
                path: dir.clone(),
                source,
            })?;
        }
        if let Some(parent) = logs.parent() {
            fs::create_dir_all(parent).map_err(|source| CoreError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        create_dir_mode(&logs, LOGS_DIR_MODE)?;
        let transactions = self.transactions_dir();
        if let Some(parent) = transactions.parent() {
            fs::create_dir_all(parent).map_err(|source| CoreError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        create_dir_mode(&transactions, TRANSACTIONS_DIR_MODE)?;

        use std::os::unix::fs::PermissionsExt;
        let acme_dir = self.acme_dir();
        fs::set_permissions(&acme_dir, fs::Permissions::from_mode(0o755)).map_err(|source| {
            CoreError::Io {
                path: acme_dir,
                source,
            }
        })?;
        let traefik_letsencrypt = self.traefik_dir().join("letsencrypt");
        fs::set_permissions(&traefik_letsencrypt, fs::Permissions::from_mode(0o755)).map_err(
            |source| CoreError::Io {
                path: traefik_letsencrypt,
                source,
            },
        )?;
        fs::set_permissions(
            &transactions,
            fs::Permissions::from_mode(TRANSACTIONS_DIR_MODE),
        )
        .map_err(|source| CoreError::Io {
            path: transactions.clone(),
            source,
        })?;
        fs::set_permissions(&logs, fs::Permissions::from_mode(LOGS_DIR_MODE))
            .map_err(|source| CoreError::Io { path: logs, source })?;
        let secrets = self.secrets_dir();
        let perms = fs::Permissions::from_mode(SECRETS_DIR_MODE);
        fs::set_permissions(&secrets, perms).map_err(|source| CoreError::Io {
            path: secrets,
            source,
        })?;
        let cloudflared = self.cloudflared_secrets_dir();
        let perms = fs::Permissions::from_mode(SECRETS_DIR_MODE);
        fs::set_permissions(&cloudflared, perms).map_err(|source| CoreError::Io {
            path: cloudflared,
            source,
        })?;

        if let Some((uid, gid)) = handoff_owner()? {
            for dir in dirs
                .into_iter()
                .chain(std::iter::once(transactions.clone()))
            {
                chown_inside(&dir, self.root(), uid, gid)?;
            }
            std::os::unix::fs::chown(self.root(), Some(uid), Some(gid)).map_err(|source| {
                CoreError::Io {
                    path: self.root().to_path_buf(),
                    source,
                }
            })?;
        }

        Ok(())
    }
}

fn create_dir_mode(path: &Path, mode: u32) -> CoreResult<()> {
    match fs::DirBuilder::new().mode(mode).create(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(source) => Err(CoreError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Re-owns `path` and every ancestor up to and including `stop`.
fn chown_inside(path: &Path, stop: &Path, uid: u32, gid: u32) -> CoreResult<()> {
    let mut current = path.to_path_buf();
    loop {
        std::os::unix::fs::chown(&current, Some(uid), Some(gid)).map_err(|source| {
            CoreError::Io {
                path: current.clone(),
                source,
            }
        })?;
        if current == stop {
            break;
        }
        match current.parent() {
            Some(parent) => current = parent.to_path_buf(),
            None => break,
        }
    }
    Ok(())
}
