use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{CoreError, CoreResult};

/// POSIX mode enforced on the secrets directory.
pub const SECRETS_DIR_MODE: u32 = 0o700;
/// POSIX mode enforced on the runtime `.env` directory.
pub const RUNTIME_ENV_DIR_MODE: u32 = 0o700;
/// Default RAM-backed directory for materialized runtime `.env` files.
pub const DEFAULT_RUNTIME_ENV_DIR: &str = "/run/homelab-d/env";

/// Standardized directory layout for the homelab control plane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathLayout {
    root: PathBuf,
    runtime_env_root: Option<PathBuf>,
}

impl PathLayout {
    /// Creates a layout rooted at the given directory.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            runtime_env_root: None,
        }
    }

    /// Overrides the RAM-backed runtime `.env` directory, primarily for tests.
    #[must_use]
    pub fn with_runtime_env_root(mut self, path: impl Into<PathBuf>) -> Self {
        self.runtime_env_root = Some(path.into());
        self
    }

    /// Returns the RAM-backed directory for materialized runtime `.env` files.
    #[must_use]
    pub fn runtime_env_dir(&self) -> PathBuf {
        self.runtime_env_root
            .clone()
            .unwrap_or_else(|| PathBuf::from(DEFAULT_RUNTIME_ENV_DIR))
    }

    /// Creates the default production layout at `/srv/homelab`.
    #[must_use]
    pub fn system_default() -> Self {
        Self::new("/srv/homelab")
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn config_dir(&self) -> PathBuf {
        self.root.join("config")
    }

    #[must_use]
    pub fn manifest_path(&self) -> PathBuf {
        self.config_dir().join("homelab.toml")
    }

    #[must_use]
    pub fn presets_dir(&self) -> PathBuf {
        self.config_dir().join("presets")
    }

    #[must_use]
    pub fn sources_dir(&self) -> PathBuf {
        self.root.join("sources")
    }

    #[must_use]
    pub fn stack_source_dir(&self, stack: &str) -> PathBuf {
        self.sources_dir().join(stack)
    }

    #[must_use]
    pub fn secrets_dir(&self) -> PathBuf {
        self.root.join("secrets")
    }

    #[must_use]
    pub fn vault_path(&self) -> PathBuf {
        self.secrets_dir().join("vault.age")
    }

    #[must_use]
    pub fn totp_path(&self) -> PathBuf {
        self.secrets_dir().join("totp.age")
    }

    #[must_use]
    pub fn runtime_dir(&self) -> PathBuf {
        self.root.join("runtime")
    }

    #[must_use]
    pub fn transactions_dir(&self) -> PathBuf {
        self.runtime_dir().join("transactions")
    }

    #[must_use]
    pub fn traefik_dir(&self) -> PathBuf {
        self.runtime_dir().join("traefik")
    }

    #[must_use]
    pub fn traefik_dynamic_path(&self) -> PathBuf {
        self.traefik_dir().join("dynamic.yml")
    }

    #[must_use]
    pub fn traefik_static_path(&self) -> PathBuf {
        self.traefik_dir().join("traefik.yml")
    }

    #[must_use]
    pub fn cloudflared_dir(&self) -> PathBuf {
        self.runtime_dir().join("cloudflared")
    }

    #[must_use]
    pub fn cloudflared_config_path(&self) -> PathBuf {
        self.cloudflared_dir().join("config.yml")
    }

    #[must_use]
    pub fn cloudflared_secrets_dir(&self) -> PathBuf {
        self.secrets_dir().join("cloudflared")
    }

    #[must_use]
    pub fn cf_dns_token_path(&self) -> PathBuf {
        self.secrets_dir().join("cf_dns_api_token")
    }

    #[must_use]
    pub fn cloudflared_credentials_path(&self) -> PathBuf {
        self.cloudflared_secrets_dir().join("credentials.json")
    }

    #[must_use]
    pub fn acme_dir(&self) -> PathBuf {
        self.stack_data_dir("core-ingress").join("letsencrypt")
    }

    #[must_use]
    pub fn runtime_stacks_dir(&self) -> PathBuf {
        self.runtime_dir().join("stacks")
    }

    #[must_use]
    pub fn runtime_stack_dir(&self, stack: &str) -> PathBuf {
        self.runtime_stacks_dir().join(stack)
    }

    #[must_use]
    pub fn state_path(&self) -> PathBuf {
        self.runtime_dir().join("state.json")
    }

    #[must_use]
    pub fn logs_dir(&self) -> PathBuf {
        self.root.join("logs")
    }

    #[must_use]
    pub fn journal_path(&self) -> PathBuf {
        self.logs_dir().join(crate::JOURNAL_FILE_NAME)
    }

    #[must_use]
    pub fn data_dir(&self) -> PathBuf {
        self.root.join("data")
    }

    #[must_use]
    pub fn stack_data_dir(&self, stack: &str) -> PathBuf {
        self.data_dir().join(stack)
    }

    #[must_use]
    pub fn staging_dir(&self) -> PathBuf {
        self.root.join("staging")
    }

    #[must_use]
    pub fn stack_staging_dir(&self, stack: &str) -> PathBuf {
        self.staging_dir().join(stack)
    }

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

    /// Creates host volume directories for a stack and applies Unix ownership when configured.
    pub fn ensure_stack_volume_dirs(
        &self,
        stack_name: &str,
        volumes: &[crate::VolumeMapping],
    ) -> CoreResult<()> {
        for volume in volumes {
            let dir = self
                .stack_data_dir(stack_name)
                .join(volume.host_subpath.trim());
            fs::create_dir_all(&dir).map_err(|source| CoreError::Io {
                path: dir.clone(),
                source,
            })?;
            #[cfg(unix)]
            if volume.uid.is_some() || volume.gid.is_some() {
                std::os::unix::fs::chown(&dir, volume.uid, volume.gid).map_err(|source| {
                    CoreError::Io { path: dir, source }
                })?;
            }
        }
        Ok(())
    }
}
