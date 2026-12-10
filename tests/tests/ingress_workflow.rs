//! Traefik compilation and Cloudflare reconciliation across exposure tiers.

use std::collections::BTreeMap;
use std::sync::Mutex;

use anyhow::{Context, Result};
use async_trait::async_trait;
use hl_core::{
    BuildMode, Exposure, IngressConfig, Manifest, NodeConfig, RouteConfig, SourceType, StackConfig,
};
use hl_ingress::{
    AccessPolicy, DnsChange, DnsRecord, DriftStatus, IngressProvider, TAILSCALE_ENTRYPOINT,
    TunnelConfiguration, WEBSECURE_ENTRYPOINT, check_local_drift, check_tunnel_drift,
    compile_dynamic, plan_ingress, reconcile, reconcile_local, render_dynamic_yaml, write_dynamic,
};
use homelab_tests::TestEnv;

fn make_manifest() -> Manifest {
    let mut stacks = BTreeMap::new();
    for (name, exposure, subdomain) in [
        ("public_app", Exposure::Public, "app"),
        ("zero_app", Exposure::ZeroTrust, "admin"),
        ("tail_app", Exposure::Tailscale, "private"),
        ("internal_app", Exposure::Internal, ""),
    ] {
        stacks.insert(
            name.to_owned(),
            StackConfig {
                source_type: SourceType::Image,
                repo: None,
                branch: None,
                preset: None,
                image: Some(format!("example/{name}:1")),
                build_mode: BuildMode::Image,
                auto_deploy: false,
                secrets: Vec::new(),
                volumes: Vec::new(),
                routes: vec![RouteConfig {
                    subdomain: subdomain.to_owned(),
                    path_prefix: None,
                    priority: None,
                    exposure,
                    service: name.to_owned(),
                    port: 8080,
                }],
                backup: None,
            },
        );
    }

    Manifest {
        node: NodeConfig {
            name: "node-01".into(),
            domain: "example.com".into(),
            tailscale_ip: "100.64.0.1".into(),
            proxy_network: "proxy-net".into(),
        },
        ingress: IngressConfig {
            provider: "cloudflare".into(),
            cf_api_token_key: "CF_API_TOKEN".into(),
            cf_account_id_key: "CF_ACCOUNT_ID".into(),
            cf_zone_id_key: "CF_ZONE_ID".into(),
            cf_tunnel_id_key: "CF_TUNNEL_ID".into(),
            reconcile_interval_secs: 60,
        },
        backup: None,
        stacks,
    }
}

#[test]
fn compiles_all_exposure_tiers_and_repairs_local_drift() -> Result<()> {
    let manifest = make_manifest();
    let config = compile_dynamic(&manifest)?;
    assert_eq!(config.http.routers.len(), 3);
    assert_eq!(config.http.services.len(), 3);

    let websecure = config
        .http
        .routers
        .values()
        .filter(|router| router.entry_points == vec![WEBSECURE_ENTRYPOINT.to_owned()])
        .count();
    let tailscale = config
        .http
        .routers
        .values()
        .filter(|router| router.entry_points == vec![TAILSCALE_ENTRYPOINT.to_owned()])
        .count();
    assert_eq!(websecure, 2);
    assert_eq!(tailscale, 1);
    assert_eq!(
        hl_ingress::tailscale_entrypoint_address(&manifest),
        "100.64.0.1:443"
    );
    assert!(config.http.routers.values().all(|router| {
        router
            .middlewares
            .iter()
            .any(|middleware| middleware == "security-headers@file")
    }));
    assert!(
        config
            .http
            .routers
            .values()
            .all(|router| router.rule.starts_with("Host(`"))
    );

    let headers = &config
        .http
        .middlewares
        .get("security-headers")
        .context("security headers middleware")?
        .headers;
    assert_eq!(headers.sts_seconds, 31_536_000);
    assert!(headers.content_type_nosniff);
    assert_eq!(headers.custom_frame_options_value, "SAMEORIGIN");

    let yaml = render_dynamic_yaml(&manifest)?;
    assert!(yaml.contains("websecure"));

    let env = TestEnv::new()?;
    let layout = env.layout();
    assert_eq!(
        check_local_drift(layout, &manifest)?,
        DriftStatus::Missing {
            desired: hl_ingress::desired_digest(&manifest)?
        }
    );
    write_dynamic(layout, &manifest)?;
    assert!(matches!(
        check_local_drift(layout, &manifest)?,
        DriftStatus::InSync { .. }
    ));

    std::fs::write(layout.traefik_dynamic_path(), "http: {}\n")?;
    assert!(matches!(
        check_local_drift(layout, &manifest)?,
        DriftStatus::Drifted { .. }
    ));
    assert!(reconcile_local(layout, &manifest)?);
    assert!(!reconcile_local(layout, &manifest)?);
    Ok(())
}

#[derive(Default)]
struct MockProvider {
    existing: Vec<DnsRecord>,
    calls: Mutex<Vec<String>>,
}

impl MockProvider {
    fn record(&self, call: String) {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(call);
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls
            .lock()
            .map(|calls| calls.clone())
            .unwrap_or_default()
    }
}

#[async_trait]
impl IngressProvider for MockProvider {
    async fn put_tunnel_config(
        &self,
        tunnel_id: &str,
        config: &TunnelConfiguration,
    ) -> hl_ingress::IngressResult<()> {
        self.record(format!(
            "tunnel:{tunnel_id}:{}",
            config.config.ingress.len()
        ));
        Ok(())
    }

    async fn list_dns_records(&self) -> hl_ingress::IngressResult<Vec<DnsRecord>> {
        self.record("list".into());
        Ok(self.existing.clone())
    }

    async fn create_dns_record(&self, record: &DnsRecord) -> hl_ingress::IngressResult<()> {
        self.record(format!("create:{}", record.name));
        Ok(())
    }

    async fn update_dns_record(
        &self,
        id: &str,
        record: &DnsRecord,
    ) -> hl_ingress::IngressResult<()> {
        self.record(format!("update:{id}:{}", record.name));
        Ok(())
    }

    async fn delete_dns_record(&self, id: &str) -> hl_ingress::IngressResult<()> {
        self.record(format!("delete:{id}"));
        Ok(())
    }

    async fn put_access_policy(&self, policy: &AccessPolicy) -> hl_ingress::IngressResult<()> {
        self.record(format!("access:{}", policy.domain));
        Ok(())
    }
}

#[tokio::test]
async fn reconciles_tunnel_dns_orphans_and_access_policies() -> Result<()> {
    let manifest = make_manifest();
    let desired = plan_ingress(&manifest, "tunnel-123");
    assert_eq!(desired.tunnel.config.ingress.len(), 3);
    assert_eq!(
        desired
            .tunnel
            .config
            .ingress
            .last()
            .map(|rule| rule.service.as_str()),
        Some("http_status:404")
    );
    assert_eq!(desired.dns.len(), 2);
    assert_eq!(desired.access.len(), 1);
    assert_eq!(desired.access[0].domain, "admin.example.com");

    let provider = MockProvider {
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
                content: "orphan.cfargotunnel.com".into(),
                record_type: "CNAME".into(),
                proxied: true,
            },
        ],
        calls: Mutex::new(Vec::new()),
    };

    let report = reconcile(&provider, &manifest, "tunnel-123").await?;
    assert_eq!(report.tunnel_rules, 3);
    assert_eq!(report.dns_changes.len(), 3);
    assert_eq!(report.access_policies, 1);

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
    assert!(calls.iter().any(|call| call == "tunnel:tunnel-123:3"));
    assert!(calls.iter().any(|call| call == "create:admin.example.com"));
    assert!(calls.iter().any(|call| call == "delete:dns-old"));
    assert!(calls.iter().any(|call| call == "access:admin.example.com"));
    Ok(())
}

#[test]
fn detects_remote_tunnel_drift() -> Result<()> {
    let manifest = make_manifest();
    let desired = plan_ingress(&manifest, "tunnel-123").tunnel;
    assert!(matches!(
        check_tunnel_drift(&desired, &desired)?,
        DriftStatus::InSync { .. }
    ));

    let mut changed = desired.clone();
    changed.config.ingress.pop();
    assert!(matches!(
        check_tunnel_drift(&desired, &changed)?,
        DriftStatus::Drifted { .. }
    ));
    Ok(())
}
