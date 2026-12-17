//! Traefik file-provider compilation and Cloudflare Tunnel/DNS reconciliation.

pub mod cloudflare;
pub mod error;
pub mod finalize;
pub mod reconciler;
pub mod static_config;
pub mod traefik;

pub use cloudflare::{
    AccessApplication, AccessPolicy, CLOUDFLARE_API_BASE, CloudflareClient, CreatedTunnel,
    DesiredIngress, DnsChange, DnsRecord, IngressProvider, MANAGED_ACCESS_APP_PREFIX,
    ReconcileReport, TRAEFIK_TUNNEL_HOST, TunnelConfig, TunnelConfiguration, TunnelRule,
    TunnelSummary, plan_dns_changes, plan_ingress, reconcile,
};
pub use error::{IngressError, IngressResult};
pub use finalize::{finalize_core_ingress, tunnel_id};
pub use reconciler::{
    DriftStatus, check_local_drift, check_tunnel_drift, desired_digest, local_digest,
    reconcile_local, tunnel_digest,
};
pub use static_config::{render_cloudflared_yaml, render_static_yaml, write_core_ingress};
pub use traefik::{
    ADMIN_WEBHOOK_BACKEND, ADMIN_WEBHOOK_PATH, ADMIN_WEBHOOK_ROUTER, ADMIN_WEBHOOK_SERVICE,
    CERT_RESOLVER, DynamicConfig, HttpConfig, SECURITY_MIDDLEWARE, TAILSCALE_ENTRYPOINT,
    TAILSCALE_INTERNAL_PORT, WEBSECURE_ENTRYPOINT, compile_dynamic, entrypoint_for,
    render_dynamic_yaml, tailscale_entrypoint_address, write_dynamic,
};
