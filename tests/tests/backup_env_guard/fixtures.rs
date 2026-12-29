//! Shared fixtures for the backup env guard regression tests.

use std::collections::BTreeMap;

use hl_backup::{
    BackupError, BackupResult, CommandOutput, CommandRunner, CommandSpec, StackBootstrapper,
};
use hl_core::{BuildMode, IngressConfig, Manifest, NodeConfig, SourceType, StackConfig};

/// A runner that succeeds for every command bootstrap_restore issues.
pub struct AlwaysSuccessRunner;

impl CommandRunner for AlwaysSuccessRunner {
    fn run(&self, _command: &CommandSpec) -> BackupResult<CommandOutput> {
        Ok(CommandOutput::success(Vec::new()))
    }
}

/// A bootstrapper that fails for the database stack and succeeds for others.
pub struct FailOnDbBootstrapper;

impl StackBootstrapper for FailOnDbBootstrapper {
    fn boot(&self, stack: &str) -> BackupResult<()> {
        if stack == "db" {
            Err(BackupError::CommandFailed {
                stack: "db".to_owned(),
                program: "docker".into(),
                detail: "compose up failed".into(),
            })
        } else {
            Ok(())
        }
    }
}

/// An image stack with a single declared secret.
fn image_stack(image: &str, secret: &str) -> StackConfig {
    StackConfig {
        source_type: SourceType::Image,
        repo: None,
        branch: None,
        preset: None,
        image: Some(image.to_owned()),
        build_mode: BuildMode::Image,
        auto_deploy: false,
        bypass_under_attack: false,
        secrets: vec![secret.to_owned()],
        volumes: Vec::new(),
        routes: Vec::new(),
        backup: None,
        update: Default::default(),
    }
}

pub fn manifest() -> Manifest {
    let mut stacks = BTreeMap::new();
    stacks.insert(
        "db".to_owned(),
        image_stack("postgres:16", "POSTGRES_PASSWORD"),
    );
    stacks.insert(
        "app".to_owned(),
        image_stack("ghcr.io/example/app:1", "DATABASE_URL"),
    );
    Manifest {
        node: NodeConfig {
            name: "node-01".to_owned(),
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
            reconcile_interval_secs: 60,
            access_emails: Vec::new(),
        },
        backup: None,
        stacks,
    }
}
