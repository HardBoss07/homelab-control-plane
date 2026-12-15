//! Admin ingress rules for webhooks and the web console.

use hl_core::Manifest;

use super::{
    AccessPolicy, DnsRecord, HTTPS_PORT, MANAGED_ACCESS_APP_PREFIX, OriginRequestConfig,
    TRAEFIK_TUNNEL_HOST, TunnelRule,
};

/// Appends the admin tunnel rule, DNS record, and Access policies.
pub(super) fn push_admin_ingress(
    manifest: &Manifest,
    tunnel_id: &str,
    rules: &mut Vec<TunnelRule>,
    dns: &mut Vec<DnsRecord>,
    access: &mut Vec<AccessPolicy>,
) {
    let admin_host = manifest.ingress.admin_hostname(&manifest.node.domain);
    rules.push(TunnelRule {
        hostname: Some(admin_host.clone()),
        service: format!("https://{TRAEFIK_TUNNEL_HOST}:{HTTPS_PORT}"),
        origin_request: Some(OriginRequestConfig {
            no_tls_verify: Some(true),
        }),
    });
    dns.push(DnsRecord::tunnel_cname(admin_host.clone(), tunnel_id));
    access.push(AccessPolicy {
        name: format!("{MANAGED_ACCESS_APP_PREFIX}admin-webhooks"),
        domain: format!("{admin_host}/webhooks"),
        decision: "bypass".into(),
        allowed_emails: Vec::new(),
        allowed_domain: manifest.node.domain.clone(),
    });
    access.push(AccessPolicy {
        name: format!("{MANAGED_ACCESS_APP_PREFIX}admin-console"),
        domain: admin_host,
        decision: "allow".into(),
        allowed_emails: manifest.ingress.access_emails.clone(),
        allowed_domain: manifest.node.domain.clone(),
    });
}
