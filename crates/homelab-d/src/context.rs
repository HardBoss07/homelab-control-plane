//! Shared daemon context: manifest, state, audit, deployer, and credentials.

mod env;
mod refresh;

use std::sync::Arc;
use std::time::Duration;

use hl_backup::BackupCredentials;
use hl_core::{Manifest, PathLayout, StackConfig};
use hl_ingress::CloudflareClient;
use hl_secrets::VaultData;
use tokio::sync::{Mutex, RwLock};
use zeroize::Zeroizing;

use crate::audit::{AuditEvent, AuditKind, AuditLogger};
use crate::clock::now_unix;
use crate::deploy::{DeployOutcome, StackDeployer};
use crate::error::{DaemonError, DaemonResult};
use crate::state::{DaemonState, DeploymentRecord, TriggerSource};
use crate::webhook::payload::{self, GitHubPayload, WebhookEvent};

/// Cloudflare credentials required for remote drift reconciliation.
#[derive(Debug)]
pub struct CloudflareRuntime {
    pub client: CloudflareClient,
    pub tunnel_id: String,
}

/// Long-lived dependencies shared by the webhook router, IPC server, and scheduler.
pub struct DaemonContext {
    layout: PathLayout,
    manifest: RwLock<Manifest>,
    state: Mutex<DaemonState>,
    deploy_lock: Mutex<()>,
    audit: AuditLogger,
    deployer: Arc<dyn StackDeployer>,
    webhook_secret: Zeroizing<String>,
    vault: Option<VaultData>,
    cloudflare: Option<CloudflareRuntime>,
    backup_credentials: Option<BackupCredentials>,
    backup_interval: Duration,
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
            manifest: RwLock::new(manifest),
            state: Mutex::new(state),
            deploy_lock: Mutex::new(()),
            audit,
            deployer,
            webhook_secret: Zeroizing::new(String::new()),
            vault: None,
            cloudflare: None,
            backup_credentials: None,
            backup_interval: Duration::from_secs(6 * 60 * 60),
        })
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
        self.vault = Some(vault);
        self
    }

    /// Enables remote Cloudflare drift reconciliation.
    #[must_use]
    pub fn with_cloudflare(mut self, runtime: CloudflareRuntime) -> Self {
        self.cloudflare = Some(runtime);
        self
    }

    /// Enables scheduled Restic backups with the given interval.
    #[must_use]
    pub fn with_backup(mut self, credentials: BackupCredentials, interval: Duration) -> Self {
        self.backup_credentials = Some(credentials);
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

    /// Returns the audit logger.
    #[must_use]
    pub fn audit(&self) -> &AuditLogger {
        &self.audit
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
    pub async fn manifest_snapshot(&self) -> Manifest {
        self.manifest.read().await.clone()
    }

    /// Clones the current daemon state snapshot.
    pub async fn state_snapshot(&self) -> DaemonState {
        self.state.lock().await.clone()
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

    /// Deploys one stack, persists the record, and appends an audit event.
    pub async fn deploy_stack(
        &self,
        stack_name: &str,
        trigger: TriggerSource,
    ) -> DaemonResult<DeploymentRecord> {
        let _guard = self.deploy_lock.lock().await;
        self.refresh_manifest().await;
        let stack: StackConfig = {
            let manifest = self.manifest.read().await;
            manifest
                .stacks
                .get(stack_name)
                .cloned()
                .ok_or_else(|| DaemonError::UnknownStack(stack_name.to_owned()))?
        };

        env::materialize(&self.layout, stack_name, &stack, self.vault.as_ref())?;

        let outcome: DeployOutcome = self
            .deployer
            .deploy(&self.layout, stack_name, &stack)
            .await?;
        let record = DeploymentRecord {
            image: outcome.image,
            digest: outcome.digest,
            timestamp: now_unix(),
            trigger,
        };

        {
            let mut state = self.state.lock().await;
            state.record_deployment(stack_name, record.clone());
            state.save(&self.layout)?;
        }

        self.audit.append(&AuditEvent::new(
            audit_kind(trigger),
            Some(stack_name.to_owned()),
            format!("deployed {} digest {}", record.image, record.digest),
        ))?;
        Ok(record)
    }

    /// Persists the latest successful reconciliation timestamp.
    pub async fn mark_reconcile(&self, timestamp: u64) -> DaemonResult<()> {
        let mut state = self.state.lock().await;
        state.mark_reconcile(timestamp);
        state.save(&self.layout)
    }

    /// Persists the latest successful backup timestamp.
    pub async fn mark_backup(&self, timestamp: u64) -> DaemonResult<()> {
        let mut state = self.state.lock().await;
        state.mark_backup(timestamp);
        state.save(&self.layout)
    }
}

const fn audit_kind(trigger: TriggerSource) -> AuditKind {
    match trigger {
        TriggerSource::Webhook => AuditKind::WebhookDeploy,
        TriggerSource::Rollback => AuditKind::Rollback,
        TriggerSource::Manual | TriggerSource::Scheduler => AuditKind::Reconcile,
    }
}
