use std::fs;

use crate::error::{CoreError, CoreResult};

use super::PathLayout;
#[cfg(unix)]
use super::SECRETS_DIR_MODE;

impl PathLayout {
    /// Creates all top-level control plane directories and enforces `0700` on `secrets/`.
    pub fn ensure_base_dirs(&self) -> CoreResult<()> {
        let dirs = [
            self.config_dir(),
            self.presets_dir(),
            self.sources_dir(),
            self.secrets_dir(),
            self.runtime_dir(),
            self.transactions_dir(),
            self.traefik_dir(),
            self.traefik_dir().join("letsencrypt"),
            self.cloudflared_dir(),
            self.cloudflared_secrets_dir(),
            self.acme_dir(),
            self.runtime_stacks_dir(),
            self.data_dir(),
            self.staging_dir(),
        ];

        for dir in dirs {
            fs::create_dir_all(&dir).map_err(|source| CoreError::Io { path: dir, source })?;
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let acme_dir = self.acme_dir();
            fs::set_permissions(&acme_dir, fs::Permissions::from_mode(0o755)).map_err(
                |source| CoreError::Io {
                    path: acme_dir,
                    source,
                },
            )?;
            let traefik_letsencrypt = self.traefik_dir().join("letsencrypt");
            fs::set_permissions(&traefik_letsencrypt, fs::Permissions::from_mode(0o755)).map_err(
                |source| CoreError::Io {
                    path: traefik_letsencrypt,
                    source,
                },
            )?;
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
            let acme_json = self.acme_dir().join("acme.json");
            if acme_json.exists() {
                fs::set_permissions(&acme_json, fs::Permissions::from_mode(0o600)).map_err(
                    |source| CoreError::Io {
                        path: acme_json,
                        source,
                    },
                )?;
            }
        }

        Ok(())
    }
}
