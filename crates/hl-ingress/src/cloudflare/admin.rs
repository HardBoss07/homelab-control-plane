//! Admin ingress rules for webhooks and the web console.

use std::collections::BTreeSet;

use hl_core::Manifest;

use super::{AccessPolicy, DnsRecord, MANAGED_ACCESS_APP_PREFIX, TunnelRule};
use crate::traefik::ADMIN_WEBHOOK_PATH;

/// Appends the admin tunnel rule, DNS record, and Access policies.
///
/// The admin hostname is deduplicated against stack routes: when a stack
/// already claimed it, the tunnel rule and DNS record are skipped but the
/// webhook bypass policy is still added. The console policy is skipped when
/// a Zero Trust stack already owns an Access application for the hostname.
pub(super) fn push_admin_ingress(
    manifest: &Manifest,
    tunnel_id: &str,
    rules: &mut Vec<TunnelRule>,
    dns: &mut Vec<DnsRecord>,
    access: &mut Vec<AccessPolicy>,
    seen_hosts: &mut BTreeSet<String>,
    seen_domains: &mut BTreeSet<String>,
) {
    let admin_host = manifest.ingress.admin_hostname(&manifest.node.domain);
    if seen_hosts.insert(admin_host.clone()) {
        rules.push(TunnelRule::traefik_https(admin_host.clone()));
        dns.push(DnsRecord::tunnel_cname(admin_host.clone(), tunnel_id));
    }
    access.push(AccessPolicy {
        name: format!("{MANAGED_ACCESS_APP_PREFIX}admin-webhooks"),
        domain: format!("{admin_host}{ADMIN_WEBHOOK_PATH}/*"),
        decision: "bypass".into(),
        allowed_emails: Vec::new(),
    });
    if seen_domains.insert(admin_host.clone()) {
        access.push(AccessPolicy {
            name: format!("{MANAGED_ACCESS_APP_PREFIX}admin-console"),
            domain: admin_host,
            decision: "allow".into(),
            allowed_emails: manifest.ingress.access_emails.clone(),
        });
    }
}
