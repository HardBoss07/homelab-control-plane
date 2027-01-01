//! F-02 regression coverage: database pre-hooks keep scoped `.env` files
//! alive across `docker compose exec` and clean them up on every exit path.

use std::collections::BTreeMap;
use std::sync::Mutex;

use anyhow::Result;
use hl_backup::{
    BackupCredentials, BackupResult, CommandOutput, CommandRunner, CommandSpec, run_backup,
};
use hl_core::{
    BuildMode, IngressConfig, Manifest, NodeConfig, PathLayout, SourceType, StackBackupConfig,
    StackConfig,
};
use homelab_tests::TestEnv;

struct ProbeRunner {
    layout: PathLayout,
    env_dir_present: Mutex<Option<bool>>,
    fail_compose_exec: bool,
}

impl ProbeRunner {
    fn new(layout: PathLayout, fail_compose_exec: bool) -> Self {
        Self {
            layout,
            env_dir_present: Mutex::new(None),
            fail_compose_exec,
        }
    }

    fn observed(&self) -> Option<bool> {
        self.env_dir_present.lock().ok().and_then(|slot| *slot)
    }
}

impl CommandRunner for ProbeRunner {
    fn run(&self, command: &CommandSpec) -> BackupResult<CommandOutput> {
        if command.program == "docker" || command.program == "sh" {
            let present = self.layout.stack_env_dir("db").exists();
            if let Ok(mut slot) = self.env_dir_present.lock() {
                *slot = Some(present);
            }
        }
        if command.program == "restic"
            && command.args.first().map(String::as_str) == Some("snapshots")
        {
            return Ok(CommandOutput::success(
                br#"[{"id":"latest-snapshot"}]"#.to_vec(),
            ));
        }
        if command.program == "docker" && self.fail_compose_exec {
            return Ok(CommandOutput {
                status: 1,
                stdout: Vec::new(),
                stderr: b"compose exec failed".to_vec(),
            });
        }
        Ok(CommandOutput::success(Vec::new()))
    }
}

fn manifest(hook: &str) -> Manifest {
    let mut stacks = BTreeMap::new();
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
            backup: Some(StackBackupConfig {
                pre_hook: Some(hook.to_owned()),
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

fn write_stack_env(layout: &PathLayout) -> Result<()> {
    let dir = layout.stack_env_dir("db");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        layout.service_env_file("db", "db"),
        "POSTGRES_PASSWORD=secret\n",
    )?;
    Ok(())
}

#[test]
fn database_pre_hook_keeps_env_during_exec_and_cleans_up_on_success() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    write_stack_env(layout)?;

    let runner = ProbeRunner::new(layout.clone(), false);
    let credentials = BackupCredentials::new("file:///tmp/repo", "password")?;
    run_backup(
        layout,
        &manifest("pg_dump -U app app"),
        &credentials,
        &runner,
    )?;

    assert_eq!(
        runner.observed(),
        Some(true),
        "env files must exist while docker compose exec runs"
    );
    assert!(
        !layout.stack_env_dir("db").exists(),
        "the guard must remove env files after a successful pre-hook"
    );
    Ok(())
}

#[test]
fn database_pre_hook_cleans_up_env_after_exec_failure() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    write_stack_env(layout)?;

    let runner = ProbeRunner::new(layout.clone(), true);
    let credentials = BackupCredentials::new("file:///tmp/repo", "password")?;
    let outcome = run_backup(
        layout,
        &manifest("pg_dump -U app app"),
        &credentials,
        &runner,
    );
    assert!(outcome.is_err(), "a failed compose exec must fail the hook");
    assert_eq!(
        runner.observed(),
        Some(true),
        "env files must exist while docker compose exec runs"
    );
    assert!(
        !layout.stack_env_dir("db").exists(),
        "the guard must remove env files after a failed pre-hook"
    );
    Ok(())
}

#[test]
fn shell_pre_hook_still_consumes_env_before_running() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    write_stack_env(layout)?;

    let runner = ProbeRunner::new(layout.clone(), false);
    let credentials = BackupCredentials::new("file:///tmp/repo", "password")?;
    run_backup(layout, &manifest("echo dump"), &credentials, &runner)?;

    assert_eq!(
        runner.observed(),
        Some(false),
        "the shell pre-hook branch must unlink env files after reading them"
    );
    assert!(
        !layout.stack_env_dir("db").exists(),
        "no env files may remain at rest after the shell hook"
    );
    Ok(())
}
