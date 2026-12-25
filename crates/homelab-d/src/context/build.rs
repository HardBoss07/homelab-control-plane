//! DaemonContext construction: initial assembly and builder setters.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use hl_backup::{BackupCredentials, CommandRunner, SystemRunner};
use hl_core::{Manifest, PathLayout};
use hl_ingress::CloudflareHttpClient;
use hl_secrets::VaultData;
use tokio::sync::{Mutex, RwLock};
use zeroize::Zeroizing;

use super::{DaemonContext, access_emails, persist};
use crate::audit::AuditLogger;
use crate::clock::{Clock, SystemClock};
use crate::deploy::StackDeployer;
use crate::error::DaemonResult;
use crate::state::DaemonState;
use crate::webhook::DeliveryCache;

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
}
