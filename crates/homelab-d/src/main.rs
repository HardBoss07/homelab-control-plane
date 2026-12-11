//! `homelab-d` entrypoint: webhook server, local IPC, and background scheduler.

use std::sync::Arc;

use anyhow::{Context, Result};
use hl_backup::BackupCredentials;
use hl_core::{Manifest, PathLayout};
use hl_ingress::CloudflareClient;
use hl_secrets::{VaultData, load_vault};
use homelab_d::{
    CloudflareRuntime, DaemonContext, DockerDeployer, WebState, identity, ipc, scheduler,
};
use tracing_subscriber::EnvFilter;

const DEFAULT_WEBHOOK_ADDR: &str = "127.0.0.1:8787";
const DEFAULT_WEB_ADDR: &str = "127.0.0.1:8443";
const WEB_CONSOLE_PORT: u16 = 8443;

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing();

    let layout = layout_from_env();
    layout
        .ensure_base_dirs()
        .context("failed to initialize the control plane directory tree")?;
    let manifest_text = std::fs::read_to_string(layout.manifest_path()).with_context(|| {
        format!(
            "failed to read manifest at {}",
            layout.manifest_path().display()
        )
    })?;
    let manifest =
        Manifest::from_toml_str(&manifest_text).context("failed to parse homelab.toml")?;

    let context = Arc::new(build_context(layout, manifest)?);
    let scheduler_task = scheduler::spawn(Arc::clone(&context));
    let ipc_task = tokio::spawn(serve_ipc(Arc::clone(&context)));
    let webhook_task = tokio::spawn(serve_webhook(Arc::clone(&context)));
    let web_task = tokio::spawn(serve_web(Arc::clone(&context)));

    tokio::select! {
        result = scheduler_task => result.context("background scheduler stopped")?,
        result = ipc_task => result.context("IPC server stopped")??,
        result = webhook_task => result.context("webhook server stopped")??,
        result = web_task => result.context("web console stopped")??,
        _ = tokio::signal::ctrl_c() => {}
    }

    Ok(())
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

fn layout_from_env() -> PathLayout {
    std::env::var_os("HOMELAB_ROOT").map_or_else(PathLayout::system_default, PathLayout::new)
}

fn build_context(layout: PathLayout, manifest: Manifest) -> Result<DaemonContext> {
    let identity = identity::load_identity(&layout);
    let vault = match &identity {
        Ok(identity) if layout.vault_path().is_file() => {
            Some(load_vault(&layout, identity).context("failed to decrypt vault.age")?)
        }
        Ok(_) => None,
        Err(error) => {
            tracing::warn!(%error, "age identity unavailable; admin credentials are disabled");
            None
        }
    };

    let mut context = DaemonContext::new(layout, manifest.clone(), Arc::new(DockerDeployer))?
        .with_webhook_secret(webhook_secret(vault.as_ref()));

    if let Some(vault) = &vault {
        if let Some(runtime) = cloudflare_runtime(&manifest, vault) {
            context = context.with_cloudflare(runtime);
        }
        if let Some((repository, password)) = backup_credentials(&manifest, vault) {
            let credentials = BackupCredentials::new(repository, password)
                .context("invalid Restic credentials in the vault")?;
            let schedule = manifest
                .backup
                .as_ref()
                .map_or("0 */6 * * *", |policy| policy.schedule.as_str());
            context = context.with_backup(credentials, scheduler::backup_interval(schedule));
        }
    }

    if let Some(vault) = vault {
        context = context.with_vault(vault);
    }

    Ok(context)
}

fn webhook_secret(vault: Option<&VaultData>) -> String {
    vault
        .and_then(|vault| {
            vault
                .admin_value("github_webhook_secret")
                .or_else(|| vault.admin_value("GITHUB_WEBHOOK_SECRET"))
                .map(ToOwned::to_owned)
        })
        .or_else(|| std::env::var("GITHUB_WEBHOOK_SECRET").ok())
        .unwrap_or_default()
}

fn cloudflare_runtime(manifest: &Manifest, vault: &VaultData) -> Option<CloudflareRuntime> {
    let ingress = &manifest.ingress;
    let token = vault.admin_value(&ingress.cf_api_token_key)?;
    let account = vault.admin_value(&ingress.cf_account_id_key)?;
    let zone = vault.admin_value(&ingress.cf_zone_id_key)?;
    let tunnel = vault.admin_value(&ingress.cf_tunnel_id_key)?;
    Some(CloudflareRuntime {
        client: CloudflareClient::new(token, account, zone),
        tunnel_id: tunnel.to_owned(),
    })
}

fn backup_credentials(manifest: &Manifest, vault: &VaultData) -> Option<(String, String)> {
    let policy = manifest.backup.as_ref()?;
    if !policy.enabled {
        return None;
    }
    let repository = vault.admin_value(&policy.repository_key)?;
    let password = vault.admin_value(&policy.password_key)?;
    Some((repository.to_owned(), password.to_owned()))
}

async fn serve_webhook(context: Arc<DaemonContext>) -> Result<()> {
    let address =
        std::env::var("HOMELAB_D_WEBHOOK_ADDR").unwrap_or_else(|_| DEFAULT_WEBHOOK_ADDR.to_owned());
    let allow_public = std::env::var("HOMELAB_ALLOW_PUBLIC_WEBHOOK")
        .is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
    let bind_address = homelab_d::net::parse_guarded_bind(&address, allow_public)
        .map_err(|error| anyhow::anyhow!(
            "HOMELAB_D_WEBHOOK_ADDR {error}; set HOMELAB_ALLOW_PUBLIC_WEBHOOK=1 to override"
        ))?;
    let listener = tokio::net::TcpListener::bind(bind_address)
        .await
        .with_context(|| format!("failed to bind webhook listener on {address}"))?;
    tracing::info!(%address, "GitHub webhook endpoint listening");
    axum::serve(listener, homelab_d::webhook::router(context))
        .await
        .context("webhook server failed")
}

async fn serve_web(context: Arc<DaemonContext>) -> Result<()> {
    let manifest = context.manifest_snapshot().await;
    let tailscale = manifest.node.tailscale_ip.trim();
    let default = if tailscale.is_empty() {
        DEFAULT_WEB_ADDR.to_owned()
    } else {
        format!("{tailscale}:{WEB_CONSOLE_PORT}")
    };
    let address = std::env::var("HOMELAB_WEB_ADDR").unwrap_or(default);
    let bind_address = homelab_d::net::parse_guarded_bind(&address, false).map_err(|error| {
        anyhow::anyhow!(
            "HOMELAB_WEB_ADDR {error}; bind a Tailscale or loopback address"
        )
    })?;
    let listener = tokio::net::TcpListener::bind(bind_address)
        .await
        .with_context(|| format!("failed to bind web console on {address}"))?;
    tracing::info!(%address, "operator web console listening");
    let state = Arc::new(WebState::new(context));
    if !state.token_configured() {
        tracing::warn!(
            "HOMELAB_WEB_TOKEN and vault key WEB_API_TOKEN are unset; every web request will be rejected"
        );
    }
    axum::serve(listener, homelab_d::web_router(state))
        .await
        .context("web console server failed")
}

async fn serve_ipc(context: Arc<DaemonContext>) -> Result<()> {
    #[cfg(unix)]
    {
        let path = std::env::var("HOMELAB_D_SOCKET")
            .unwrap_or_else(|_| ipc::DEFAULT_SOCKET_PATH.to_owned());
        ipc::serve_unix(context, path)
            .await
            .context("failed to serve the local IPC socket")
    }

    #[cfg(not(unix))]
    {
        let raw =
            std::env::var("HOMELAB_D_IPC_ADDR").unwrap_or_else(|_| ipc::DEFAULT_IPC_ADDR.to_owned());
        let address = homelab_d::net::parse_loopback_bind(&raw).map_err(|error| {
            anyhow::anyhow!("HOMELAB_D_IPC_ADDR {error}; IPC must bind loopback")
        })?;
        ipc::serve_tcp(context, address)
            .await
            .context("failed to serve the local IPC listener")
    }
}
