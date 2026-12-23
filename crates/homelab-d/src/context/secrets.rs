//! Scoped, per-operation secret access for the daemon context.

use hl_backup::BackupCredentials;
use hl_core::{GITHUB_WEBHOOK_SECRET_KEY, Manifest};
use hl_ingress::{CloudflareClient, CloudflareHttpClient};
use hl_secrets::VaultData;
use zeroize::Zeroizing;

use super::{CloudflareRuntime, DaemonContext};
use crate::error::DaemonResult;

/// Builds a Cloudflare runtime from the manifest's key names and the vault.
fn cloudflare_runtime(
    manifest: &Manifest,
    vault: &VaultData,
    http: &CloudflareHttpClient,
) -> Option<CloudflareRuntime> {
    let ingress = &manifest.ingress;
    let token = lookup_admin(vault, &ingress.cf_api_token_key)?;
    let account = lookup_admin(vault, &ingress.cf_account_id_key)?;
    let zone = lookup_admin(vault, &ingress.cf_zone_id_key)?;
    let tunnel = hl_ingress::tunnel_id(manifest, vault)?;
    Some(CloudflareRuntime {
        client: CloudflareClient::with_http_client(http.clone(), token, account, zone),
        tunnel_id: tunnel,
    })
}

/// Case-tolerant admin key lookup: tries the declared spelling, then
/// uppercase, then lowercase. Every admin credential path uses this helper,
/// including the backup credential reads in `backup_credentials_now`.
fn lookup_admin<'a>(vault: &'a VaultData, key: &str) -> Option<&'a str> {
    vault.admin_value_case_tolerant(key)
}

impl DaemonContext {
    /// Builds a Cloudflare client that reuses the daemon's pooled HTTP transport.
    #[must_use]
    pub fn cloudflare_client(
        &self,
        api_token: impl Into<String>,
        account_id: impl Into<String>,
        zone_id: impl Into<String>,
    ) -> CloudflareClient {
        CloudflareClient::with_http_client(
            self.cloudflare_http.clone(),
            api_token,
            account_id,
            zone_id,
        )
    }

    /// Enables remote Cloudflare drift reconciliation.
    #[must_use]
    pub fn with_cloudflare(mut self, runtime: CloudflareRuntime) -> Self {
        self.cloudflare = Some(runtime);
        self
    }

    /// Enables per-operation vault decryption and drops any injected plaintext.
    ///
    /// Production always uses this so the daemon never caches decrypted secrets.
    #[must_use]
    pub fn use_ephemeral_secrets(mut self) -> Self {
        self.ephemeral = true;
        self.vault = None;
        self.webhook_secret = Zeroizing::new(String::new());
        self.cloudflare = None;
        self.backup_credentials = None;
        self
    }

    /// Runs a closure against the vault, decrypting it per operation when ephemeral.
    pub fn with_vault_value<R>(&self, access: impl FnOnce(&VaultData) -> R) -> DaemonResult<R> {
        if let Some(vault) = self.vault.as_deref() {
            return Ok(access(vault));
        }
        if !self.ephemeral {
            return Ok(access(&VaultData::new()));
        }
        hl_secrets::with_vault(&self.layout, |vault| Ok(access(vault)))
            .map_err(crate::error::DaemonError::from)
    }

    /// Runs a closure with the webhook secret bytes, loading them for one operation.
    pub fn with_webhook_secret_bytes<R>(&self, access: impl FnOnce(&[u8]) -> R) -> DaemonResult<R> {
        self.with_secret_bytes(&[GITHUB_WEBHOOK_SECRET_KEY], access)
    }

    /// Runs a closure with the secret bytes for one provider, trying keys in order.
    pub fn with_secret_bytes<R>(
        &self,
        key_names: &[&str],
        access: impl FnOnce(&[u8]) -> R,
    ) -> DaemonResult<R> {
        if !self.webhook_secret.is_empty() {
            return Ok(access(self.webhook_secret.as_bytes()));
        }
        if let Some(env) = key_names.iter().find_map(|key| std::env::var(key).ok()) {
            return Ok(access(env.as_bytes()));
        }
        if !self.ephemeral {
            return Ok(access(&[]));
        }
        self.with_vault_value(|vault| {
            let value = key_names.iter().find_map(|key| lookup_admin(vault, key));
            access(value.map_or(&[][..], str::as_bytes))
        })
    }

    /// Reads one admin credential for the duration of one operation.
    pub fn admin_secret(&self, key: &str) -> DaemonResult<Option<Zeroizing<String>>> {
        self.with_vault_value(|vault| {
            lookup_admin(vault, key).map(|v| Zeroizing::new(v.to_owned()))
        })
    }

    /// Builds Cloudflare credentials per operation and runs a closure with them.
    pub fn with_cloudflare_runtime<R>(
        &self,
        manifest: &Manifest,
        access: impl FnOnce(&CloudflareRuntime) -> R,
    ) -> DaemonResult<Option<R>> {
        if let Some(runtime) = &self.cloudflare {
            return Ok(Some(access(runtime)));
        }
        if !self.ephemeral {
            return Ok(None);
        }
        let runtime = self
            .with_vault_value(|vault| cloudflare_runtime(manifest, vault, &self.cloudflare_http))?;
        Ok(runtime.as_ref().map(access))
    }

    /// Returns Cloudflare credentials for one reconciliation pass.
    pub fn cloudflare_snapshot(
        &self,
        manifest: &Manifest,
    ) -> DaemonResult<Option<CloudflareRuntime>> {
        if let Some(runtime) = &self.cloudflare {
            return Ok(Some(runtime.clone()));
        }
        if !self.ephemeral {
            return Ok(None);
        }
        self.with_vault_value(|vault| cloudflare_runtime(manifest, vault, &self.cloudflare_http))
    }

    /// Loads Restic credentials for the duration of one backup operation.
    ///
    /// Returns `None` only when backups are disabled. An enabled policy with a
    /// missing or blank vault key returns a typed backup error instead of
    /// silently reporting that backups are unconfigured.
    pub async fn backup_credentials_now(&self) -> DaemonResult<Option<BackupCredentials>> {
        if let Some(credentials) = &self.backup_credentials {
            return Ok(Some(credentials.clone()));
        }
        let manifest = self.manifest_snapshot().await;
        let Some(policy) = manifest.backup.as_ref().filter(|policy| policy.enabled) else {
            return Ok(None);
        };
        self.with_vault_value(|vault| {
            let repository = lookup_admin(vault, &policy.repository_key).ok_or_else(|| {
                hl_backup::BackupError::MissingCredential(format!(
                    "admin vault key '{}' is missing",
                    policy.repository_key
                ))
            })?;
            let password = lookup_admin(vault, &policy.password_key).ok_or_else(|| {
                hl_backup::BackupError::MissingCredential(format!(
                    "admin vault key '{}' is missing",
                    policy.password_key
                ))
            })?;
            BackupCredentials::new(repository, password).map(Some)
        })
        .and_then(|result| result.map_err(crate::error::DaemonError::from))
    }

    /// Loads Restic credentials or fails when backups are not configured.
    pub async fn require_backup_credentials(&self) -> DaemonResult<BackupCredentials> {
        self.backup_credentials_now().await?.ok_or_else(|| {
            crate::error::DaemonError::Ipc(
                "Restic backup credentials are not configured".to_owned(),
            )
        })
    }
}
