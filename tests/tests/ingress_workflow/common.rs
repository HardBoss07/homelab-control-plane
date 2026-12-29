use std::collections::BTreeMap;
use std::sync::Mutex;

use async_trait::async_trait;
use hl_core::{
    BuildMode, Exposure, IngressConfig, Manifest, NodeConfig, RouteConfig, SourceType, StackConfig,
};
use hl_ingress::{
    AccessApplication, AccessPolicy, DnsRecord, IngressProvider, TunnelConfiguration,
};

pub fn make_manifest() -> Manifest {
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
                bypass_under_attack: false,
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
                update: Default::default(),
            },
        );
    }

    Manifest {
        node: NodeConfig {
            name: "node-01".into(),
            domain: "example.com".into(),
            tailscale_ip: "100.64.0.1".into(),
            proxy_network: "proxy-net".into(),
            proxy_cidr: None,
        },
        ingress: IngressConfig {
            provider: "cloudflare".into(),
            cf_api_token_key: "CF_API_TOKEN".into(),
            cf_account_id_key: "CF_ACCOUNT_ID".into(),
            cf_zone_id_key: "CF_ZONE_ID".into(),
            cf_tunnel_id_key: "CF_TUNNEL_ID".into(),
            admin_subdomain: "control".into(),
            reconcile_interval_secs: 60,
            access_emails: Vec::new(),
        },
        backup: None,
        stacks,
    }
}

#[derive(Default)]
pub struct MockProvider {
    pub existing: Vec<DnsRecord>,
    pub live: Option<TunnelConfiguration>,
    pub apps: Vec<AccessApplication>,
    pub policies: Mutex<Vec<AccessPolicy>>,
    pub calls: Mutex<Vec<String>>,
}

impl MockProvider {
    fn record(&self, call: String) {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(call);
        }
    }

    pub fn calls(&self) -> Vec<String> {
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

    async fn get_tunnel_config(
        &self,
        _tunnel_id: &str,
    ) -> hl_ingress::IngressResult<Option<TunnelConfiguration>> {
        Ok(self.live.clone())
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
        if let Ok(mut policies) = self.policies.lock() {
            policies.push(policy.clone());
        }
        Ok(())
    }

    async fn list_access_applications(&self) -> hl_ingress::IngressResult<Vec<AccessApplication>> {
        Ok(self.apps.clone())
    }

    async fn delete_access_application(&self, id: &str) -> hl_ingress::IngressResult<()> {
        self.record(format!("delete-access:{id}"));
        Ok(())
    }
}
