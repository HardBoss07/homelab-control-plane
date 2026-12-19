use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Result;
use async_trait::async_trait;
use hl_core::{
    BuildMode, Exposure, IngressConfig, Manifest, NodeConfig, PathLayout, RouteConfig, SourceType,
    StackConfig,
};
use hmac::{Hmac, Mac};
use homelab_d::{DaemonResult, DeployOutcome, StackDeployer};
use sha2::Sha256;

#[derive(Debug, Default)]
pub struct RecordingDeployer {
    pub calls: AtomicUsize,
}

#[async_trait]
impl StackDeployer for RecordingDeployer {
    async fn deploy(
        &self,
        _layout: &PathLayout,
        stack_name: &str,
        stack: &StackConfig,
    ) -> DaemonResult<DeployOutcome> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let image = stack
            .image
            .clone()
            .unwrap_or_else(|| format!("local/{stack_name}"));
        Ok(DeployOutcome {
            image,
            digest: format!("digest-{stack_name}"),
        })
    }
}

#[derive(Debug, Default)]
pub struct EnvProbeDeployer {
    pub observed: Mutex<Option<String>>,
    #[cfg(unix)]
    pub observed_mode: Mutex<Option<u32>>,
}

#[async_trait]
impl StackDeployer for EnvProbeDeployer {
    async fn deploy(
        &self,
        layout: &PathLayout,
        stack_name: &str,
        stack: &StackConfig,
    ) -> DaemonResult<DeployOutcome> {
        let env_path = layout.runtime_env_dir().join(format!("{stack_name}.env"));
        if let Ok(mut observed) = self.observed.lock() {
            *observed = std::fs::read_to_string(env_path).ok();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(metadata) = std::fs::metadata(&env_path) {
                if let Ok(mut mode) = self.observed_mode.lock() {
                    *mode = Some(metadata.permissions().mode() & 0o777);
                }
            }
        }
        let image = stack
            .image
            .clone()
            .unwrap_or_else(|| format!("local/{stack_name}"));
        Ok(DeployOutcome {
            image,
            digest: format!("digest-{stack_name}"),
        })
    }
}

pub fn test_manifest(auto_deploy: bool) -> Manifest {
    let mut stacks = BTreeMap::new();
    stacks.insert(
        "web_app".to_owned(),
        StackConfig {
            source_type: SourceType::Git,
            repo: Some("https://github.com/owner/web-app.git".to_owned()),
            branch: Some("main".to_owned()),
            preset: None,
            image: Some("ghcr.io/owner/web-app:latest".to_owned()),
            build_mode: BuildMode::Ghcr,
            auto_deploy,
            secrets: Vec::new(),
            volumes: Vec::new(),
            routes: vec![RouteConfig {
                subdomain: "app".to_owned(),
                path_prefix: None,
                priority: None,
                exposure: Exposure::Public,
                service: "web".to_owned(),
                port: 8080,
            }],
            backup: None,
            update: Default::default(),
        },
    );

    Manifest {
        node: NodeConfig {
            name: "node".to_owned(),
            domain: "example.com".to_owned(),
            tailscale_ip: "100.64.0.1".to_owned(),
            proxy_network: "proxy-net".to_owned(),
            proxy_cidr: None,
        },
        ingress: IngressConfig {
            provider: "cloudflare".to_owned(),
            cf_api_token_key: "CF_API_TOKEN".to_owned(),
            cf_account_id_key: "CF_ACCOUNT_ID".to_owned(),
            cf_zone_id_key: "CF_ZONE_ID".to_owned(),
            cf_tunnel_id_key: "CF_TUNNEL_ID".to_owned(),
            admin_subdomain: "control".into(),
            reconcile_interval_secs: 3_600,
            access_emails: Vec::new(),
        },
        backup: None,
        stacks,
    }
}

pub fn signature(secret: &str, body: &[u8]) -> Result<String> {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())?;
    mac.update(body);
    Ok(format!(
        "sha256={}",
        hex::encode(mac.finalize().into_bytes())
    ))
}
