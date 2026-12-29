//! Regression coverage for quote-aware `.env` handling in backup pre-hooks.

use std::collections::BTreeMap;
use std::sync::Mutex;

use anyhow::{Context, Result};
use hl_backup::{
    BackupCredentials, BackupResult, CommandOutput, CommandRunner, CommandSpec,
    ComposeBootstrapper, StackBootstrapper, run_backup, run_integrity_check,
};
use hl_core::{
    BuildMode, IngressConfig, Manifest, NodeConfig, SourceType, StackBackupConfig, StackConfig,
};
use hl_secrets::VaultData;
use homelab_tests::TestEnv;

struct RecordingRunner {
    hook: Mutex<Option<CommandSpec>>,
}

impl RecordingRunner {
    fn new() -> Self {
        Self {
            hook: Mutex::new(None),
        }
    }

    fn hook(&self) -> CommandSpec {
        self.hook
            .lock()
            .ok()
            .and_then(|hook| hook.clone())
            .context("pre-hook was not invoked")
            .unwrap_or_else(|_| CommandSpec::new("missing"))
    }
}

impl CommandRunner for RecordingRunner {
    fn run(&self, command: &CommandSpec) -> BackupResult<CommandOutput> {
        if command.program == "sh" {
            if let Ok(mut hook) = self.hook.lock() {
                *hook = Some(command.clone());
            }
            return Ok(CommandOutput::success(b"dump".to_vec()));
        }
        match command.args.first().map(String::as_str) {
            Some("snapshots") => Ok(CommandOutput::success(
                br#"[{"id":"latest-snapshot"}]"#.to_vec(),
            )),
            _ => Ok(CommandOutput::success(Vec::new())),
        }
    }
}

fn manifest() -> Manifest {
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
                pre_hook: Some("echo dump".to_owned()),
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

#[test]
fn pre_hook_env_preserves_quoted_values_and_protected_keys() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let stack_dir = layout.runtime_env_dir();
    std::fs::create_dir_all(&stack_dir)?;
    std::fs::write(
        stack_dir.join("db.env"),
        concat!(
            "# comment outside quotes\n",
            "MULTILINE='line one\nline two'\n",
            "ESCAPED=\"quote \\\" backslash \\\\ newline \\n tab \\t dollar \\$\"\n",
            "STAGING_DIR=/tmp/evil\n",
            "COMPOSE_PROJECT_NAME=evil\n",
        ),
    )?;

    let runner = RecordingRunner::new();
    let credentials = BackupCredentials::new("file:///tmp/repo", "password")?;
    run_backup(layout, &manifest(), &credentials, &runner)?;

    let hook = runner.hook();
    assert_eq!(hook.env_value("MULTILINE"), Some("line one\nline two"));
    assert_eq!(
        hook.env_value("ESCAPED"),
        Some("quote \" backslash \\ newline \n tab \t dollar $")
    );
    assert_eq!(
        hook.env_value("STAGING_DIR"),
        Some(layout.stack_staging_dir("db").to_string_lossy().as_ref())
    );
    assert_eq!(hook.env_value("COMPOSE_PROJECT_NAME"), Some("db"));
    assert!(
        !stack_dir.join("db.env").exists(),
        "the pre-hook must unlink the scoped .env after reading it"
    );
    Ok(())
}

struct FailingHookRunner;

impl CommandRunner for FailingHookRunner {
    fn run(&self, command: &CommandSpec) -> BackupResult<CommandOutput> {
        if command.program == "sh" {
            return Ok(CommandOutput {
                status: 1,
                stdout: Vec::new(),
                stderr: b"hook failed".to_vec(),
            });
        }
        Ok(CommandOutput::success(Vec::new()))
    }
}

#[test]
fn failed_pre_hook_unlinks_scoped_env() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let stack_dir = layout.runtime_env_dir();
    std::fs::create_dir_all(&stack_dir)?;
    std::fs::write(stack_dir.join("db.env"), "DB_PASSWORD=secret\n")?;

    let credentials = BackupCredentials::new("file:///tmp/repo", "password")?;
    let outcome = run_backup(layout, &manifest(), &credentials, &FailingHookRunner);
    assert!(outcome.is_err(), "a failed pre-hook must report an error");
    assert!(
        !stack_dir.join("db.env").exists(),
        "a failed pre-hook must still unlink the scoped .env"
    );
    Ok(())
}

struct VerifyRunner {
    commands: Mutex<Vec<CommandSpec>>,
}

impl CommandRunner for VerifyRunner {
    fn run(&self, command: &CommandSpec) -> BackupResult<CommandOutput> {
        if let Ok(mut commands) = self.commands.lock() {
            commands.push(command.clone());
        }
        match command.args.first().map(String::as_str) {
            Some("snapshots") => Ok(CommandOutput::success(
                br#"[{"id":"one"},{"id":"two"}]"#.to_vec(),
            )),
            _ => Ok(CommandOutput::success(Vec::new())),
        }
    }
}

#[test]
fn integrity_check_uses_five_percent_subset_and_counts_snapshots() -> Result<()> {
    let runner = VerifyRunner {
        commands: Mutex::new(Vec::new()),
    };
    let credentials = BackupCredentials::new("file:///tmp/repo", "password")?;
    let report = run_integrity_check(&credentials, &runner)?;
    assert_eq!(report.snapshots, 2);

    let commands = runner
        .commands
        .lock()
        .map_err(|_| anyhow::anyhow!("command log lock was poisoned"))?;
    let check = commands
        .iter()
        .find(|command| command.args.first().map(String::as_str) == Some("check"))
        .context("restic check was not invoked")?;
    assert!(
        check.args.iter().any(|arg| arg == "--read-data-subset=5%"),
        "weekly check must sample 5% of repository data"
    );
    Ok(())
}

/// A command runner whose compose start always exits non-zero.
struct FailingComposeRunner;

impl CommandRunner for FailingComposeRunner {
    fn run(&self, _command: &CommandSpec) -> BackupResult<CommandOutput> {
        Ok(CommandOutput {
            status: 1,
            stdout: Vec::new(),
            stderr: b"compose up exited non-zero".to_vec(),
        })
    }
}

#[test]
#[allow(deprecated)]
fn failed_compose_boot_unlinks_scoped_env() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let manifest = manifest();

    let vault = VaultData::new();
    let env_path = hl_secrets::materialize_stack_env(layout, "db", &vault, &[])?;
    assert!(env_path.is_file(), "the scoped .env must exist before boot");

    let bootstrapper = ComposeBootstrapper::new(layout, &manifest, &FailingComposeRunner);
    let outcome = bootstrapper.boot("db");
    assert!(
        outcome.is_err(),
        "a failed compose run must report an error"
    );

    assert!(
        !env_path.exists(),
        "a failed compose run must still unlink the scoped .env"
    );
    Ok(())
}
