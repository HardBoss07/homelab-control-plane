//! `<all>` backups include only current manifest stacks plus platform data.

use std::collections::BTreeMap;
use std::sync::Mutex;

use anyhow::{Context, Result};
use hl_backup::{
    BackupCredentials, BackupResult, CommandOutput, CommandRunner, CommandSpec, run_backup,
};
use hl_core::{BuildMode, IngressConfig, Manifest, NodeConfig, SourceType, StackConfig};
use homelab_tests::TestEnv;

struct RecordingRunner {
    commands: Mutex<Vec<CommandSpec>>,
}

impl RecordingRunner {
    fn new() -> Self {
        Self {
            commands: Mutex::new(Vec::new()),
        }
    }

    fn backup_command(&self) -> Result<CommandSpec> {
        let commands = self
            .commands
            .lock()
            .map_err(|_| anyhow::anyhow!("command log lock poisoned"))?;
        commands
            .iter()
            .find(|command| {
                command.program == "restic"
                    && command.args.first().map(String::as_str) == Some("backup")
            })
            .cloned()
            .context("restic backup was not invoked")
    }
}

impl CommandRunner for RecordingRunner {
    fn run(&self, command: &CommandSpec) -> BackupResult<CommandOutput> {
        if let Ok(mut commands) = self.commands.lock() {
            commands.push(command.clone());
        }
        if command.program == "restic"
            && command.args.first().map(String::as_str) == Some("snapshots")
        {
            return Ok(CommandOutput::success(
                br#"[{"id":"latest-snapshot"}]"#.to_vec(),
            ));
        }
        Ok(CommandOutput::success(Vec::new()))
    }
}

fn manifest() -> Manifest {
    let mut stacks = BTreeMap::new();
    stacks.insert(
        "web_app".to_owned(),
        StackConfig {
            source_type: SourceType::Image,
            repo: None,
            branch: None,
            preset: None,
            image: Some("ghcr.io/example/web:1".to_owned()),
            build_mode: BuildMode::Image,
            auto_deploy: false,
            bypass_under_attack: false,
            secrets: Vec::new(),
            volumes: Vec::new(),
            routes: Vec::new(),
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
            reconcile_interval_secs: 60,
            access_emails: Vec::new(),
        },
        backup: None,
        stacks,
    }
}

#[test]
fn all_backup_skips_leftover_directories_not_in_manifest() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    std::fs::create_dir_all(layout.stack_data_dir("web_app"))?;
    std::fs::create_dir_all(layout.stack_data_dir("nextcloud"))?;
    std::fs::write(
        layout.stack_data_dir("nextcloud").join("leftover.txt"),
        b"stale",
    )?;

    let runner = RecordingRunner::new();
    let credentials = BackupCredentials::new("file:///tmp/repo", "password")?;
    run_backup(layout, &manifest(), &credentials, &runner)?;

    let backup = runner.backup_command()?;
    let sources: Vec<&str> = backup.args.iter().skip(1).map(String::as_str).collect();
    let web_app = layout
        .stack_data_dir("web_app")
        .to_string_lossy()
        .into_owned();
    let nextcloud = layout
        .stack_data_dir("nextcloud")
        .to_string_lossy()
        .into_owned();
    let staging = layout.staging_dir().to_string_lossy().into_owned();

    assert!(sources.contains(&web_app.as_str()), "{sources:?}");
    assert!(sources.contains(&staging.as_str()), "{sources:?}");
    assert!(!sources.contains(&nextcloud.as_str()), "{sources:?}");
    assert!(
        !sources.contains(&layout.data_dir().to_string_lossy().into_owned().as_str()),
        "backup must not sweep the whole data root: {sources:?}"
    );
    Ok(())
}
