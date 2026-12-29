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
            bypass_under_attack: false,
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

fn run_hook(hook: &str) -> Result<Vec<CommandSpec>> {
    let env = TestEnv::new()?;
    let runner = RecordingRunner::new();
    let credentials = BackupCredentials::new("file:///tmp/repo", "password")?;
    run_backup(
        env.layout(),
        &preset_manifest("nextcloud", hook.to_owned()),
        &credentials,
        &runner,
    )?;
    runner.commands()
}

fn assert_detected_as_command(hook: &str) -> Result<()> {
    let commands = run_hook(hook)?;
    let direct = commands
        .iter()
        .find(|command| command.program == "sh")
        .with_context(|| format!("hook should run directly through sh: {hook}"))?;
    assert_eq!(direct.args, vec!["-c".to_owned(), hook.to_owned()]);
    assert!(
        !commands.iter().any(|command| command.program == "docker"),
        "docker in command position must bypass database hook routing: {hook}"
    );
    Ok(())
}

fn assert_embedded_hook(
    commands: &[CommandSpec],
    stack: &str,
    service_name: &str,
    hook: &str,
) -> Result<()> {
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
    let project_pattern = format!("COMPOSE_PROJECT_NAME={stack}");
    let project = args
        .iter()
        .position(|arg| arg == &project_pattern)
        .with_context(|| format!("{project_pattern} argument missing"))?;
    assert!(project > 0);
    assert_eq!(args[project - 1], "-e");
    let service = args
        .iter()
        .position(|arg| arg == service_name)
        .with_context(|| format!("database service {service_name} missing"))?;
    assert!(service > project);
    assert_eq!(args.get(service + 1).map(String::as_str), Some("sh"));
    assert_eq!(args.get(service + 2).map(String::as_str), Some("-c"));
    assert_eq!(args.get(service + 3).map(String::as_str), Some(hook));
    Ok(())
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
    assert_embedded_hook(&commands, "nextcloud", "nextcloud_db", &hook)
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
    assert_embedded_hook(&commands, "immich", "database", &hook)
}

#[test]
fn docker_path_argument_does_not_mask_database_dump_hook() -> Result<()> {
    let hook = "echo /usr/bin/docker; pg_dump -U app app";
    let commands = run_hook(hook)?;
    assert!(
        commands.iter().any(|command| command.program == "docker"),
        "docker as an argument must not disable database hook routing"
    );
    Ok(())
}

#[test]
fn flag_argument_with_equals_does_not_confuse_command_position() -> Result<()> {
    let hook = "echo --format=x /usr/bin/docker; pg_dump -U app app".to_owned();
    let commands = run_hook(&hook)?;
    let routed = commands
        .iter()
        .find(|command| command.program == "docker")
        .context("database dump hook must still be routed into the db container")?;
    assert!(routed.args.iter().any(|arg| arg == "exec"));
    assert_eq!(routed.args.last().map(String::as_str), Some(hook.as_str()));
    Ok(())
}

#[test]
fn env_assignment_before_docker_is_detected_as_docker() -> Result<()> {
    assert_detected_as_command("FOO=bar docker run alpine; pg_dump -U app app")
}

#[test]
fn command_lookup_flags_are_not_command_position() -> Result<()> {
    for hook in [
        "command -v docker; pg_dump -U app app",
        "command -V docker; pg_dump -U app app",
    ] {
        let commands = run_hook(hook)?;
        assert!(
            commands.iter().any(|command| command.program == "docker"),
            "command lookup must not bypass database hook routing: {hook}"
        );
    }
    Ok(())
}

#[test]
fn command_p_flag_preserves_docker_command_detection() -> Result<()> {
    assert_detected_as_command("command -p docker run alpine; pg_dump -U app app")
}

#[test]
fn wrapper_prefixes_preserve_docker_command_detection() -> Result<()> {
    for hook in [
        "sudo docker run alpine; pg_dump -U app app",
        "sudo -u root docker run alpine; pg_dump -U app app",
        "env FOO=1 docker run alpine; pg_dump -U app app",
        "command docker run alpine; pg_dump -U app app",
        "exec docker run alpine; pg_dump -U app app",
        "nohup docker run alpine; pg_dump -U app app",
    ] {
        assert_detected_as_command(hook)?;
    }
    Ok(())
}
