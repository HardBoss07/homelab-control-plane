//! Compose bootstrap command construction for restore and upgrade flows.

use std::sync::Mutex;

use anyhow::{Context, Result};
use hl_backup::{
    BackupResult, CommandOutput, CommandRunner, CommandSpec, ComposeBootstrapper, StackBootstrapper,
};
use hl_core::{BuildMode, IngressConfig, Manifest, NodeConfig, SourceType, StackConfig};
use homelab_tests::TestEnv;

/// A command runner that records every invocation and exits successfully.
struct CapturingRunner {
    commands: Mutex<Vec<CommandSpec>>,
}

impl CommandRunner for CapturingRunner {
    fn run(&self, command: &CommandSpec) -> BackupResult<CommandOutput> {
        if let Ok(mut commands) = self.commands.lock() {
            commands.push(command.clone());
        }
        Ok(CommandOutput::success(Vec::new()))
    }
}

fn manifest() -> Manifest {
    let mut stacks = std::collections::BTreeMap::new();
    stacks.insert(
        "db".to_owned(),
        StackConfig {
            source_type: SourceType::Image,
            repo: None,
            branch: None,
            preset: None,
            image: Some("postgres:16".to_owned()),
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

#[test]
fn compose_boot_pins_standalone_file_and_up_flags() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();

    let runner = CapturingRunner {
        commands: Mutex::new(Vec::new()),
    };
    let manifest = manifest();
    let bootstrapper = ComposeBootstrapper::new(layout, &manifest, &runner);
    bootstrapper.boot("db")?;

    let commands = runner
        .commands
        .lock()
        .map_err(|_| anyhow::anyhow!("command log lock was poisoned"))?;
    let compose = commands
        .iter()
        .find(|command| command.program == "docker")
        .context("compose boot was not invoked")?;

    let expected = layout.runtime_stack_dir("db").join("compose.yml");
    let expected_args: Vec<String> = vec![
        "compose".to_owned(),
        "-f".to_owned(),
        expected.to_string_lossy().into_owned(),
        "up".to_owned(),
        "-d".to_owned(),
        "--remove-orphans".to_owned(),
    ];
    assert_eq!(
        compose.args, expected_args,
        "boot must reuse the shared compose file name and up flags"
    );
    Ok(())
}

#[test]
fn command_spec_debug_masks_env_values() -> Result<()> {
    let spec = CommandSpec::new("restic")
        .args(["backup", "--repo", "/srv/repo"])
        .env("RESTIC_PASSWORD", "dummy-synthetic-secret");
    let rendered = format!("{spec:?}");
    assert!(
        rendered.contains("RESTIC_PASSWORD"),
        "Debug output should expose env key names"
    );
    assert!(
        !rendered.contains("dummy-synthetic-secret"),
        "Debug output must not expose env values"
    );
    assert!(rendered.contains("restic"), "program must appear");
    assert!(rendered.contains("--repo"), "args must appear");
    Ok(())
}
