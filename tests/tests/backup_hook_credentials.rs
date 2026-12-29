//! F-11: database pre-hooks avoid argv passwords and run inside the DB service.

use std::collections::BTreeMap;
use std::sync::Mutex;

use anyhow::{Context, Result};
use hl_backup::{
    BackupCredentials, BackupResult, CommandOutput, CommandRunner, CommandSpec, run_backup,
};
use hl_core::{
    BuildMode, IngressConfig, Manifest, NodeConfig, SourceType, StackBackupConfig, StackConfig,
};
use hl_inspect::{builtin_presets, preset_database_service};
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

    fn commands(&self) -> Result<Vec<CommandSpec>> {
        self.commands
            .lock()
            .map(|commands| commands.clone())
            .map_err(|_| anyhow::anyhow!("command log lock poisoned"))
    }
}

impl CommandRunner for RecordingRunner {
    fn run(&self, command: &CommandSpec) -> BackupResult<CommandOutput> {
        if let Ok(mut commands) = self.commands.lock() {
            commands.push(command.clone());
        }
        if command.program == "restic" && command.args.iter().any(|arg| arg == "snapshots") {
            return Ok(CommandOutput::success(
                br#"[{"id":"latest-snapshot"}]"#.to_vec(),
            ));
        }
        Ok(CommandOutput::success(Vec::new()))
    }
}

fn preset_manifest(name: &str, hook: String) -> Manifest {
    let mut stacks = BTreeMap::new();
    stacks.insert(
        name.to_owned(),
        StackConfig {
            source_type: SourceType::Preset,
            repo: None,
            branch: None,
            preset: Some(name.to_owned()),
            image: None,
            build_mode: BuildMode::Image,
            auto_deploy: false,
            secrets: Vec::new(),
            volumes: Vec::new(),
            routes: Vec::new(),
            backup: Some(StackBackupConfig {
                pre_hook: Some(hook),
            }),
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

fn preset_hook(name: &str) -> Result<String> {
    builtin_presets()
        .into_iter()
        .find(|preset| preset.name == name)
        .and_then(|preset| preset.backup_hook)
        .with_context(|| format!("missing backup hook for {name}"))
}

#[test]
fn nextcloud_hook_uses_mysql_pwd_and_runs_in_db_container() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let hook = preset_hook("nextcloud")?;
    assert!(hook.contains("MYSQL_PWD=\"$MYSQL_PASSWORD\""));
    assert!(hook.contains("mariadb-dump -u nextcloud nextcloud"));
    assert!(!hook.contains("-p\"$MYSQL_PASSWORD\""));

    let nextcloud = builtin_presets()
        .into_iter()
        .find(|preset| preset.name == "nextcloud")
        .context("nextcloud preset")?;
    assert_eq!(
        preset_database_service(&nextcloud).as_deref(),
        Some("nextcloud_db")
    );

    let runner = RecordingRunner::new();
    let credentials = BackupCredentials::new("file:///tmp/repo", "password")?;
    run_backup(
        layout,
        &preset_manifest("nextcloud", hook.clone()),
        &credentials,
        &runner,
    )?;

    let commands = runner.commands()?;
    let hook_command = commands
        .iter()
        .find(|command| command.program == "docker")
        .context("database hook command missing")?;
    let args = &hook_command.args;
    let exec = args
        .iter()
        .position(|arg| arg == "exec")
        .context("missing exec")?;
    assert_eq!(args.get(exec + 1).map(String::as_str), Some("-T"));
    let staging = args
        .iter()
        .position(|arg| arg.starts_with("STAGING_DIR="))
        .context("STAGING_DIR argument missing")?;
    assert!(staging > 0);
    assert_eq!(args[staging - 1], "-e");
    let project = args
        .iter()
        .position(|arg| arg.starts_with("COMPOSE_PROJECT_NAME=nextcloud"))
        .context("COMPOSE_PROJECT_NAME argument missing")?;
    assert!(project > 0);
    assert_eq!(args[project - 1], "-e");
    let service = args
        .iter()
        .position(|arg| arg == "nextcloud_db")
        .context("database service missing")?;
    assert!(service > project);
    assert_eq!(args.get(service + 1).map(String::as_str), Some("sh"));
    assert_eq!(args.get(service + 2).map(String::as_str), Some("-c"));
    assert_eq!(
        args.get(service + 3).map(String::as_str),
        Some(hook.as_str())
    );
    assert!(
        !format!("{hook_command:?}").contains("MYSQL_PASSWORD="),
        "debug formatting must stay redacted"
    );
    Ok(())
}

#[test]
fn immich_hook_uses_pgpassword_and_runs_in_database_container() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let hook = preset_hook("immich")?;
    assert!(hook.contains("PGPASSWORD=\"$POSTGRES_PASSWORD\""));
    assert!(hook.contains("pg_dump -U immich immich"));

    let runner = RecordingRunner::new();
    let credentials = BackupCredentials::new("file:///tmp/repo", "password")?;
    run_backup(
        layout,
        &preset_manifest("immich", hook.clone()),
        &credentials,
        &runner,
    )?;

    let commands = runner.commands()?;
    let hook_command = commands
        .iter()
        .find(|command| command.program == "docker")
        .context("database hook command missing")?;
    let args = &hook_command.args;
    let exec = args
        .iter()
        .position(|arg| arg == "exec")
        .context("missing exec")?;
    let staging = args
        .iter()
        .position(|arg| arg.starts_with("STAGING_DIR="))
        .context("STAGING_DIR argument missing")?;
    assert!(staging > 0);
    assert_eq!(args[staging - 1], "-e");
    let project = args
        .iter()
        .position(|arg| arg.starts_with("COMPOSE_PROJECT_NAME=immich"))
        .context("COMPOSE_PROJECT_NAME argument missing")?;
    assert!(project > 0);
    assert_eq!(args[project - 1], "-e");
    let service = args
        .iter()
        .position(|arg| arg == "database")
        .context("database service missing")?;
    assert!(service > exec);
    assert!(service > project);
    assert_eq!(args.get(service + 1).map(String::as_str), Some("sh"));
    assert_eq!(args.get(service + 2).map(String::as_str), Some("-c"));
    assert_eq!(
        args.get(service + 3).map(String::as_str),
        Some(hook.as_str())
    );
    Ok(())
}

#[test]
fn docker_path_argument_does_not_mask_database_dump_hook() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let hook = "echo /usr/bin/docker; pg_dump -U app app".to_owned();
    let runner = RecordingRunner::new();
    let credentials = BackupCredentials::new("file:///tmp/repo", "password")?;
    run_backup(
        layout,
        &preset_manifest("nextcloud", hook),
        &credentials,
        &runner,
    )?;
    let commands = runner.commands()?;
    assert!(
        commands.iter().any(|command| command.program == "docker"),
        "docker as an argument must not disable database hook routing"
    );
    Ok(())
}
