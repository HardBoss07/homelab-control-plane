//! `homelab-d` entrypoint: webhook server, local IPC, and background scheduler.

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context, Result};
use hl_core::{Manifest, PathLayout, WEB_API_TOKEN_KEY, WEB_CONSOLE_PORT};
use homelab_d::{DaemonContext, DockerDeployer, WebState, ipc, scheduler};
use tracing_subscriber::EnvFilter;

const DEFAULT_WEBHOOK_ADDR: &str = "127.0.0.1:8787";
/// Internal Docker-bridge console listener Traefik proxies to for
/// `control.<domain>`. `deploy/core-ingress/compose.yml` pins
/// `host.docker.internal` to this docker0 gateway address.
const DEFAULT_WEB_INTERNAL_ADDR: &str = "172.17.0.1:8443";

// Two worker threads handle the handful of concurrent webhook, IPC, and web
// requests without reserving one runtime worker per host CPU on an idle box.
#[tokio::main(worker_threads = 2)]
async fn main() -> Result<()> {
    init_tracing();

    let layout = layout_from_env();
    layout
        .ensure_base_dirs()
        .context("failed to initialize the control plane directory tree")?;
    let manifest = hl_core::load_manifest(&layout).with_context(|| {
        format!(
            "failed to load manifest at {}",
            layout.manifest_path().display()
        )
    })?;

    let context = Arc::new(build_context(layout, manifest)?);
    let scheduler_task = scheduler::spawn(Arc::clone(&context));
    let ipc_task = tokio::spawn(serve_ipc(Arc::clone(&context)));
    let webhook_task = tokio::spawn(serve_webhook(Arc::clone(&context)));

    // One WebState backs every console listener so TOTP replay state, bearer
    // lockout, and wizard sessions stay consistent across the Tailscale,
    // loopback, and Docker-bridge binds.
    let web_state = Arc::new(WebState::new(Arc::clone(&context)));
    if !web_state.token_configured() {
        tracing::warn!(
            "HOMELAB_WEB_TOKEN and vault key {WEB_API_TOKEN_KEY} are unset; every web request will be rejected"
        );
    }
    let web_task = tokio::spawn(serve_web(Arc::clone(&web_state)));
    let web_internal_task = tokio::spawn(serve_web_internal(Arc::clone(&web_state)));

    // Notify systemd once the listener tasks are spawned and start heartbeats.
    // A bind failure still exits the select below and triggers Restart=on-failure.
    let _ = homelab_d::notify::ready();
    tokio::spawn(homelab_d::notify::watchdog());

    tokio::select! {
        result = scheduler_task => result.context("background scheduler stopped")?,
        result = ipc_task => result.context("IPC server stopped")??,
        result = webhook_task => result.context("webhook server stopped")??,
        result = web_task => result.context("web console stopped")??,
        result = web_internal_task => result.context("internal web console stopped")??,
        _ = tokio::signal::ctrl_c() => {
            homelab_d::mark_shutting_down();
        }
    }
    homelab_d::mark_shutting_down();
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
    let schedule = manifest
        .backup
        .as_ref()
        .map_or("0 */6 * * *", |policy| policy.schedule.as_str());
    let interval = scheduler::backup_interval(schedule);
    Ok(
        DaemonContext::new(layout, manifest, Arc::new(DockerDeployer))?
            .with_backup_interval(interval)
            .use_ephemeral_secrets(),
    )
}

fn allow_non_private_bind() -> bool {
    std::env::var("HOMELAB_ALLOW_NON_PRIVATE_BIND")
        .is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

async fn serve_webhook(context: Arc<DaemonContext>) -> Result<()> {
    let address =
        std::env::var("HOMELAB_D_WEBHOOK_ADDR").unwrap_or_else(|_| DEFAULT_WEBHOOK_ADDR.to_owned());
    let bind_address = homelab_d::net::parse_guarded_bind(&address, allow_non_private_bind())
        .map_err(|error| {
            anyhow::anyhow!(
                "HOMELAB_D_WEBHOOK_ADDR {error}; set HOMELAB_ALLOW_NON_PRIVATE_BIND=1 to override"
            )
        })?;
    let listener = tokio::net::TcpListener::bind(bind_address)
        .await
        .with_context(|| format!("failed to bind webhook listener on {address}"))?;
    tracing::info!(%address, "GitHub webhook endpoint listening");
    axum::serve(listener, homelab_d::webhook::router(context))
        .await
        .context("webhook server failed")
}

async fn serve_web(state: Arc<WebState>) -> Result<()> {
    let manifest = state.context().manifest_snapshot().await;
    let tailscale = manifest.node.tailscale_ip.trim();
    let default = if tailscale.is_empty() {
        format!("127.0.0.1:{WEB_CONSOLE_PORT}")
    } else {
        format!("{tailscale}:{WEB_CONSOLE_PORT}")
    };
    let address = std::env::var("HOMELAB_WEB_ADDR").unwrap_or(default);
    let bind_address = homelab_d::net::parse_guarded_bind(&address, allow_non_private_bind())
        .map_err(|error| {
            anyhow::anyhow!(
                "HOMELAB_WEB_ADDR {error}; bind a Tailscale or loopback address or set HOMELAB_ALLOW_NON_PRIVATE_BIND=1"
            )
        })?;
    let listener = tokio::net::TcpListener::bind(bind_address)
        .await
        .with_context(|| format!("failed to bind web console on {address}"))?;
    tracing::info!(%address, "operator web console listening");

    let console = axum::serve(
        listener,
        homelab_d::web_router(Arc::clone(&state))
            .into_make_service_with_connect_info::<SocketAddr>(),
    );
    if bind_address.ip().is_loopback() || bind_address.ip().is_unspecified() {
        return console.await.context("web console server failed");
    }

    // Keep an unauthenticated readiness probe on loopback even when the console
    // binds the Tailscale address, so activation and systemd can probe locally.
    let health_address = SocketAddr::from(([127, 0, 0, 1], WEB_CONSOLE_PORT));
    let health_listener = tokio::net::TcpListener::bind(health_address)
        .await
        .with_context(|| format!("failed to bind health listener on {health_address}"))?;
    tracing::info!(%health_address, "loopback readiness probe listening");
    let health = axum::serve(
        health_listener,
        homelab_d::health_router(Arc::clone(&state))
            .into_make_service_with_connect_info::<SocketAddr>(),
    );
    tokio::select! {
        result = console => result.context("web console server failed"),
        result = health => result.context("health server failed"),
    }
}

/// Serves the operator console on the internal Docker-bridge address so the
/// Traefik container can proxy `control.<domain>` to it.
///
/// The full console router is served; `/healthz` stays loopback-only because
/// the handler rejects non-loopback peers, and every API route still requires
/// the bearer `WEB_API_TOKEN`. Unverified `Cf-Access-*` headers are never
/// trusted, so Cloudflare Access alone cannot unlock a mutating endpoint.
async fn serve_web_internal(state: Arc<WebState>) -> Result<()> {
    let address = std::env::var("HOMELAB_WEB_INTERNAL_ADDR")
        .unwrap_or_else(|_| DEFAULT_WEB_INTERNAL_ADDR.to_owned());
    let bind_address = homelab_d::net::parse_guarded_bind(&address, allow_non_private_bind())
        .map_err(|error| {
            anyhow::anyhow!(
                "HOMELAB_WEB_INTERNAL_ADDR {error}; bind a Docker bridge or loopback address or set HOMELAB_ALLOW_NON_PRIVATE_BIND=1"
            )
        })?;
    let listener = tokio::net::TcpListener::bind(bind_address)
        .await
        .with_context(|| format!("failed to bind internal console listener on {address}"))?;
    tracing::info!(%address, "internal web console listener for the Traefik proxy listening");

    axum::serve(
        listener,
        homelab_d::web_router(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .context("internal web console server failed")
}

async fn serve_ipc(context: Arc<DaemonContext>) -> Result<()> {
    let path =
        std::env::var("HOMELAB_D_SOCKET").unwrap_or_else(|_| ipc::DEFAULT_SOCKET_PATH.to_owned());
    ipc::serve_unix(context, path)
        .await
        .context("failed to serve the local IPC socket")
}
