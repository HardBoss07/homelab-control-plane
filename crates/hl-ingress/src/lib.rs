//! Traefik file-provider compilation and Cloudflare Tunnel/DNS reconciliation.

pub mod cloudflare;
pub mod error;
pub mod finalize;
pub mod plan;
pub mod reconciler;
pub mod static_config;
pub mod sync;
pub mod traefik;

pub use cloudflare::{
    AccessApplication, AccessPolicy, CloudflareClient, CloudflareHttpClient, ConfigurationRule,
    CreatedTunnel, DnsChange, DnsRecord, IngressProvider, MANAGED_ACCESS_APP_PREFIX, RuleOutcome,
    SecurityLevelParameters, TunnelConfiguration, TunnelRule, TunnelSummary, UAM_BYPASS_RULE_REF,
    credentials_from_connector_token, plan_dns_changes, plan_ingress, reconcile,
    under_attack_host_expression,
};
pub use error::{IngressError, IngressResult, SyncStage};
pub use finalize::{finalize_core_ingress, tunnel_id};
pub use plan::{
    DnsChangePlan, DnsPlan, DnsPlanSource, IngressPlan, plan_dns, plan_dns_with_source,
    plan_ingress_diff, prepare_dns_plan,
};
pub use reconciler::{
    DriftStatus, check_local_drift, check_tunnel_drift, desired_digest, reconcile_local,
};
pub use static_config::{
    render_cloudflared_yaml, render_static_yaml, write_cloudflared_config, write_core_ingress,
    write_static_config,
};
pub use sync::{DnsOutcome, HostnameSyncStatus, IngressSyncSummary, sync_ingress};
pub use traefik::{
    ADMIN_CONSOLE_BACKEND, ADMIN_CONSOLE_ROUTER, ADMIN_CONSOLE_ROUTER_PRIORITY,
    ADMIN_CONSOLE_SERVICE, ADMIN_WEBHOOK_BACKEND, ADMIN_WEBHOOK_PATH, ADMIN_WEBHOOK_ROUTER,
    ADMIN_WEBHOOK_ROUTER_PRIORITY, ADMIN_WEBHOOK_SERVICE, DynamicConfig, HttpConfig,
    TAILSCALE_ENTRYPOINT, TAILSCALE_INTERNAL_PORT, WEBSECURE_ENTRYPOINT, compile_dynamic,
    entrypoint_for, render_dynamic_yaml, tailscale_entrypoint_address, write_dynamic,
};
