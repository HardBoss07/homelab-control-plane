use std::path::PathBuf;

use clap::{Parser, Subcommand};

/// Guided command line interface for the homelab control plane.
#[derive(Debug, Parser)]
#[command(name = "hl-cli", version, about = "Guided homelab control plane CLI")]
pub struct Cli {
    /// Control plane root directory. Defaults to `/srv/homelab`.
    #[arg(long, global = true)]
    pub root: Option<PathBuf>,

    #[command(subcommand)]
    pub command: CliCommand,
}

/// Top-level CLI commands.
#[derive(Debug, Subcommand)]
pub enum CliCommand {
    /// Initialize a new node, age vault, and TOTP enrollment.
    Init,
    /// Onboard a stack with the guided multiple-choice wizard.
    Add {
        /// Proceed even when the process runs as root (euid 0).
        #[arg(long)]
        allow_root: bool,
    },
    /// Resume an interrupted wizard session.
    Resume {
        /// Allow a Restic repository path outside the managed backup root.
        #[arg(long)]
        allow_external_restic: bool,
    },
    /// Discard a pending `.wizard.tmp` session.
    Discard,
    /// Reconcile compose files, secrets, and ingress, then start stacks.
    Apply {
        /// Render files but do not start containers.
        #[arg(long)]
        no_start: bool,
    },
    /// Show manifest, drift, and container health.
    Status,
    /// Show a read-only execution diff without mutating anything.
    Plan {
        /// Emit machine-readable JSON.
        #[arg(long)]
        json: bool,
        /// Exit with code 2 when the plan is not empty.
        #[arg(long)]
        detailed_exitcode: bool,
    },
    /// Restore the previous generated Compose file for one stack.
    Rollback {
        /// Stack name to roll back.
        stack: String,
        /// Restore the file but do not start containers.
        #[arg(long)]
        no_start: bool,
    },
    /// Check host layout, secrets, and daemon endpoint readiness.
    Doctor {
        /// Send a signed GitHub ping to the webhook endpoint and require a 2xx.
        #[arg(long)]
        webhook_test: bool,
        /// Webhook listener address to reach and test.
        #[arg(long, default_value = "172.17.0.1:8787")]
        webhook_addr: String,
        /// Loopback readiness endpoint served by homelab-d.
        #[arg(long, default_value_t = crate::commands::doctor::checks::default_health_addr())]
        health_addr: String,
        /// Internal console listener Traefik proxies control.<domain> to. Doctor
        /// expects a 403 here, proving the listener is up and /healthz stays
        /// loopback-only.
        #[arg(long, default_value_t = crate::commands::doctor::checks::default_internal_addr())]
        internal_addr: String,
    },
    /// Import a recovery bundle into a target root without starting services.
    RestoreBundle {
        /// Encrypted `HLRECOV2` recovery bundle path.
        #[arg(long)]
        bundle: PathBuf,
        /// File that holds the bundle passphrase. Prompts when omitted.
        #[arg(long)]
        passphrase_file: Option<PathBuf>,
        /// File that holds the current TOTP code. Prompts when omitted.
        #[arg(long)]
        totp_file: Option<PathBuf>,
        /// File that holds the `AGE-SECRET-KEY-1...` identity. Prompts when omitted.
        #[arg(long)]
        identity_file: Option<PathBuf>,
    },
    /// Manage admin and stack secrets.
    Secret {
        #[command(subcommand)]
        command: SecretCommand,
    },
    /// Run pre-hooks, Restic snapshot, staging purge, and retention.
    ///
    /// Manual backups for container-owned data must run through `homelab-d`
    /// (`POST /api/backup` or the web console) because this process does not
    /// inherit the daemon's ambient `CAP_DAC_READ_SEARCH` capability.
    Backup,
    /// Export an encrypted disaster recovery bundle.
    ExportBundle {
        /// Bundle output path.
        #[arg(long, default_value = "homelab-recovery.age")]
        output: PathBuf,
    },
    /// Restore a node from an encrypted recovery bundle.
    Bootstrap {
        /// Encrypted recovery bundle path.
        #[arg(long, default_value = "homelab-recovery.age")]
        bundle: PathBuf,
        /// Snapshot selector passed to restic restore.
        #[arg(long)]
        snapshot: Option<String>,
    },
    /// Remove the control plane and return the host to the post-install state.
    ///
    /// This stops the daemon, removes its unit, sealed credentials, tracked
    /// Compose stacks, and state directories. Installed binaries, the
    /// `homelab` user, and `<root>/deploy/` are preserved. There is no `--yes`
    /// shortcut: an exact phrase and a final acknowledgment are required.
    Wipe {
        /// Print every action without changing the host.
        #[arg(long)]
        dry_run: bool,
        /// Pass `-v` to `docker compose down` for tracked projects.
        #[arg(long)]
        include_volumes: bool,
        /// Delete the Cloudflare Tunnel, DNS CNAMEs pointing to the tunnel, and
        /// `homelab-` Access applications using the vault credentials before
        /// removing local secrets.
        #[arg(long)]
        delete_cloudflare: bool,
        /// Exact confirmation phrase, for scripted runs.
        #[arg(long, value_name = "PHRASE")]
        confirm: Option<String>,
        /// Final acknowledgment that there is no undo, for scripted runs.
        #[arg(long)]
        i_know_there_is_no_undo: bool,
    },
}

impl CliCommand {
    /// Returns true when the command activates system services from the fixed
    /// `/srv/homelab` root, so a `--root` override would produce mixed state.
    #[must_use]
    pub fn requires_system_root(&self) -> bool {
        matches!(self, Self::Init | Self::Bootstrap { .. })
    }
}

/// Secret management subcommands.
#[derive(Debug, Subcommand)]
pub enum SecretCommand {
    /// Set one secret without echoing it to the terminal.
    Set {
        /// Replace an existing secret key instead of rejecting it.
        #[arg(long)]
        overwrite: bool,
    },
    /// Generate a new random value or enter a custom value for an existing secret key.
    Rotate,
    /// List secret keys. Values are never printed.
    List,
}
