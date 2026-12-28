mod acme;
mod base_dirs;
mod volume_dirs;

pub use acme::ACME_FILE_MODE;

use std::path::{Path, PathBuf};

/// POSIX mode enforced on the secrets directory.
pub const SECRETS_DIR_MODE: u32 = 0o700;
/// POSIX mode enforced on the runtime `.env` directory.
pub const RUNTIME_ENV_DIR_MODE: u32 = 0o700;
/// POSIX mode enforced on the wizard transaction directory.
pub const TRANSACTIONS_DIR_MODE: u32 = 0o700;
/// POSIX mode enforced on the event journal log directory.
pub const LOGS_DIR_MODE: u32 = 0o700;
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

    /// Returns the legacy shared runtime `.env` file for one stack.
    #[must_use]
    pub fn stack_env_file(&self, stack: &str) -> PathBuf {
        self.runtime_env_dir().join(format!("{stack}.env"))
    }

    /// Returns the per-stack directory holding materialized service `.env` files.
    #[must_use]
    pub fn stack_env_dir(&self, stack: &str) -> PathBuf {
        self.runtime_env_dir().join(stack)
    }

    /// Returns the materialized runtime `.env` file for one stack service.
    #[must_use]
    pub fn service_env_file(&self, stack: &str, service: &str) -> PathBuf {
        self.stack_env_dir(stack).join(format!("{service}.env"))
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
        self.stack_data_dir(crate::CORE_INGRESS_PROJECT)
            .join("letsencrypt")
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
}
