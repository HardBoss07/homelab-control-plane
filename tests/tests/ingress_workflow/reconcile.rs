use std::sync::Mutex;

use anyhow::Result;
use hl_ingress::{DnsChange, DnsRecord, check_tunnel_drift, plan_ingress, reconcile};

use super::common::{MockProvider, make_manifest};

#[tokio::test]
async fn reconciles_tunnel_dns_orphans_and_access_policies() -> Result<()> {
    let manifest = make_manifest();
    let desired = plan_ingress(&manifest, "tunnel-123");
    assert_eq!(desired.tunnel.config.ingress.len(), 4);
    assert_eq!(
        desired
            .tunnel
            .config
            .ingress
            .last()
            .map(|rule| rule.service.as_str()),
        Some("http_status:404")
    );
    assert_eq!(desired.dns.len(), 3);
    assert_eq!(desired.access.len(), 3);
    assert_eq!(desired.access[0].domain, "admin.example.com");
    assert_eq!(desired.access[0].allowed_domain, "example.com");
    assert!(desired.access[0].allowed_emails.is_empty());

    let provider = MockProvider {
        live: None,
        existing: vec![
            DnsRecord {
                id: Some("dns-app".into()),
                name: "app.example.com".into(),
                content: "stale.cfargotunnel.com".into(),
                record_type: "CNAME".into(),
                proxied: true,
            },
            DnsRecord {
                id: Some("dns-old".into()),
                name: "old.example.com".into(),
                content: "tunnel-123.cfargotunnel.com".into(),
                record_type: "CNAME".into(),
                proxied: true,
            },
            DnsRecord {
                id: Some("dns-mail".into()),
                name: "mail.example.com".into(),
                content: "mail.provider.net".into(),
                record_type: "CNAME".into(),
                proxied: false,
            },
        ],
        apps: Vec::new(),
        policies: Mutex::new(Vec::new()),
        calls: Mutex::new(Vec::new()),
    };

    let report = reconcile(&provider, &manifest, "tunnel-123").await?;
    assert_eq!(report.tunnel_rules, 4);
    assert_eq!(report.dns_changes.len(), 4);
    assert_eq!(report.access_policies, 3);

    assert!(report.dns_changes.iter().any(|change| matches!(
        change,
        DnsChange::Update { id, record }
            if id == "dns-app" && record.content == "tunnel-123.cfargotunnel.com"
    )));
    assert!(report.dns_changes.iter().any(|change| matches!(
        change,
        DnsChange::Create(record) if record.name == "admin.example.com"
    )));
    assert!(report.dns_changes.iter().any(|change| matches!(
        change,
        DnsChange::Delete { id, name } if id == "dns-old" && name == "old.example.com"
    )));

    let calls = provider.calls();
    assert!(calls.iter().any(|call| call == "tunnel:tunnel-123:4"));
    assert!(calls.iter().any(|call| call == "create:admin.example.com"));
    assert!(
        calls
            .iter()
            .any(|call| call == "create:control.example.com")
    );
    assert!(calls.iter().any(|call| call == "delete:dns-old"));
    assert!(!calls.iter().any(|call| call == "delete:dns-mail"));
    assert!(calls.iter().any(|call| call == "access:admin.example.com"));
    assert!(
        calls
            .iter()
            .any(|call| call == "access:control.example.com/webhooks")
    );
    Ok(())
}

#[tokio::test]
async fn skips_tunnel_put_when_live_config_matches() -> Result<()> {
    let manifest = make_manifest();
    let desired = plan_ingress(&manifest, "tunnel-123");
    let provider = MockProvider {
        existing: desired.dns.clone(),
        live: Some(desired.tunnel.clone()),
        apps: Vec::new(),
        policies: Mutex::new(Vec::new()),
        calls: Mutex::new(Vec::new()),
    };

    reconcile(&provider, &manifest, "tunnel-123").await?;
    let calls = provider.calls();
    assert!(
        !calls.iter().any(|call| call.starts_with("tunnel:")),
        "matching live tunnel config must not be rewritten: {calls:?}"
    );
    Ok(())
}

#[test]
fn detects_remote_tunnel_drift() -> Result<()> {
    let manifest = make_manifest();
    let desired = plan_ingress(&manifest, "tunnel-123").tunnel;
    assert!(matches!(
        check_tunnel_drift(&desired, &desired)?,
        hl_ingress::DriftStatus::InSync { .. }
    ));

    let mut changed = desired.clone();
    changed.config.ingress.pop();
    assert!(matches!(
        check_tunnel_drift(&desired, &changed)?,
        hl_ingress::DriftStatus::Drifted { .. }
    ));
    Ok(())
}
