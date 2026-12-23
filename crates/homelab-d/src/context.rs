//! Shared daemon context: manifest, state, audit, deployer, and credentials.

mod access_emails;
mod backup;
mod deploy;
mod env;
mod ingress;
mod marks;
mod persist;
mod refresh;
mod restore;
mod secrets;
mod update;

pub use restore::RestoreOutcome;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use hl_backup::{BackupCredentials, CommandRunner, SystemRunner};
use hl_core::{Manifest, PathLayout};
use hl_ingress::{CloudflareClient, CloudflareHttpClient};
pub use hl_ipc::UpdateOutcome;
use hl_secrets::VaultData;
use tokio::sync::{Mutex, RwLock};
use zeroize::Zeroizing;

use self::refresh::ManifestStamp;
use crate::audit::AuditLogger;
use crate::clock::{Clock, SystemClock};
use crate::deploy::StackDeployer;
use crate::error::DaemonResult;
use crate::state::DaemonState;
use crate::webhook::{
    DeliveryCache,
    payload::{self, GitHubPayload, WebhookEvent},
};

/// Cloudflare credentials required for remote drift reconciliation.
#[derive(Debug, Clone)]
pub struct CloudflareRuntime {
    pub client: CloudflareClient,
    pub tunnel_id: String,
}

/// Long-lived dependencies shared by the webhook router, IPC server, and scheduler.
pub struct DaemonContext {
    layout: PathLayout,
    manifest: RwLock<Arc<Manifest>>,
    manifest_stamp: Mutex<Option<ManifestStamp>>,
    state: Mutex<DaemonState>,
    persistence: persist::Persistence,
    deploy_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    deliveries: Mutex<DeliveryCache>,
    audit: AuditLogger,
    deployer: Arc<dyn StackDeployer>,
    clock: Arc<dyn Clock>,
    webhook_secret: Zeroizing<String>,
    vault: Option<Arc<VaultData>>,
    cloudflare_http: CloudflareHttpClient,
    cloudflare: Option<CloudflareRuntime>,
    backup_credentials: Option<BackupCredentials>,
    backup_runner: Arc<dyn CommandRunner>,
    backup_lock: Mutex<()>,
    ingress_lock: Mutex<()>,
    backup_interval: Duration,
    ephemeral: bool,
    access_emails_warned: access_emails::AccessEmailsWarned,
}

impl std::fmt::Debug for DaemonContext {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DaemonContext")
            .field("layout", &self.layout)
            .field("deployer", &self.deployer)
            .field("cloudflare", &self.cloudflare.is_some())
            .field("backup_enabled", &self.backup_credentials.is_some())
            .field("backup_interval", &self.backup_interval)
            .finish_non_exhaustive()
    }
}

impl DaemonContext {
    /// Loads persisted state and builds a context with an empty webhook secret.
    pub fn new(
        layout: PathLayout,
        manifest: Manifest,
        deployer: Arc<dyn StackDeployer>,
    ) -> DaemonResult<Self> {
        let state = DaemonState::load(&layout)?;
        let audit = AuditLogger::for_layout(&layout);
        Ok(Self {
            layout,
            manifest: RwLock::new(Arc::new(manifest)),
            manifest_stamp: Mutex::new(None),
            state: Mutex::new(state),
            persistence: persist::Persistence::default(),
            deploy_locks: Mutex::new(HashMap::new()),
            deliveries: Mutex::new(DeliveryCache::default()),
            audit,
            deployer,
            clock: Arc::new(SystemClock),
            webhook_secret: Zeroizing::new(String::new()),
            vault: None,
            cloudflare_http: CloudflareHttpClient::new()?,
            cloudflare: None,
            backup_credentials: None,
            backup_runner: Arc::new(SystemRunner),
            backup_lock: Mutex::new(()),
            ingress_lock: Mutex::new(()),
            backup_interval: Duration::from_secs(crate::scheduler::FALLBACK_BACKUP_INTERVAL_SECS),
            ephemeral: false,
            access_emails_warned: access_emails::AccessEmailsWarned::default(),
        })
    }

    /// Replaces the wall clock used by the post-deploy health gate.
    #[must_use]
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// Returns the injected clock.
    #[must_use]
    pub fn clock(&self) -> &dyn Clock {
        self.clock.as_ref()
    }

    /// Sets the GitHub webhook HMAC secret.
    #[must_use]
    pub fn with_webhook_secret(mut self, secret: impl Into<String>) -> Self {
        self.webhook_secret = Zeroizing::new(secret.into());
        self
    }

    /// Provides decrypted secrets for scoped `.env` materialization.
    #[must_use]
    pub fn with_vault(mut self, vault: VaultData) -> Self {
        self.vault = Some(Arc::new(vault));
        self
    }

    /// Enables scheduled Restic backups with the given interval.
    #[must_use]
    pub fn with_backup(mut self, credentials: BackupCredentials, interval: Duration) -> Self {
        self.backup_credentials = Some(credentials);
        self.backup_interval = interval;
        self
    }

    /// Replaces the Restic command runner. Intended for tests.
    #[must_use]
    pub fn with_backup_runner(mut self, runner: Arc<dyn CommandRunner>) -> Self {
        self.backup_runner = runner;
        self
    }

    /// Sets the backup cadence without injecting credentials.
    #[must_use]
    pub fn with_backup_interval(mut self, interval: Duration) -> Self {
        self.backup_interval = interval;
        self
    }

    /// Returns the control plane layout.
    #[must_use]
    pub fn layout(&self) -> &PathLayout {
        &self.layout
    }

    /// Returns the configured webhook secret bytes.
    #[must_use]
    pub fn webhook_secret(&self) -> &[u8] {
        self.webhook_secret.as_bytes()
    }

    /// Records a GitHub delivery id, returning false for a replay.
    pub(crate) async fn record_delivery(&self, id: &str) -> bool {
        self.deliveries
            .lock()
            .await
            .check_and_record(id, crate::clock::now_unix())
    }

    /// Returns the audit logger.
    #[must_use]
    pub fn audit(&self) -> &AuditLogger {
        &self.audit
    }

    /// Returns the decrypted vault when one was provided at startup.
    #[must_use]
    pub fn vault(&self) -> Option<&VaultData> {
        self.vault.as_deref()
    }

    /// Returns remote Cloudflare configuration when the vault provided it.
    #[must_use]
    pub fn cloudflare(&self) -> Option<&CloudflareRuntime> {
        self.cloudflare.as_ref()
    }

    /// Returns backup credentials when configured.
    #[must_use]
    pub fn backup_credentials(&self) -> Option<&BackupCredentials> {
        self.backup_credentials.as_ref()
    }

    /// Returns the configured backup interval.
    #[must_use]
    pub fn backup_interval(&self) -> Duration {
        self.backup_interval
    }

    /// Clones the current manifest snapshot.
    ///
    /// The manifest is treated as immutable once parsed, so snapshots share one
    /// allocation instead of deep-cloning every stack and route string.
    pub async fn manifest_snapshot(&self) -> Arc<Manifest> {
        let manifest = self.manifest.read().await;
        Arc::clone(&manifest)
    }

    /// Returns the deploy lock for one stack so unrelated stacks deploy concurrently.
    pub(crate) async fn stack_lock(&self, stack: &str) -> Arc<Mutex<()>> {
        let mut locks = self.deploy_locks.lock().await;
        Arc::clone(
            locks
                .entry(stack.to_owned())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }

    /// Returns auto-deploy stacks whose repository matches the webhook payload.
    pub async fn matching_auto_deploy_stacks(
        &self,
        payload: &GitHubPayload,
        event: WebhookEvent,
    ) -> Vec<String> {
        self.refresh_manifest().await;
        let manifest = self.manifest.read().await;
        payload::matching_stacks(&manifest, payload, event)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }
}
