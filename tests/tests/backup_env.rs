//! Regression coverage for quote-aware `.env` handling in backup pre-hooks.

use std::collections::BTreeMap;
use std::sync::Mutex;

use anyhow::{Context, Result};
use hl_backup::{
    BackupCredentials, BackupResult, CommandOutput, CommandRunner, CommandSpec, run_backup,
};
use hl_core::{
    BuildMode, IngressConfig, Manifest, NodeConfig, SourceType, StackBackupConfig, StackConfig,
};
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
            secrets: Vec::new(),
            volumes: Vec::new(),
            routes: Vec::new(),
            backup: Some(StackBackupConfig {
                pre_hook: Some("echo dump".to_owned()),
            }),
        },
    );
    Manifest {
        node: NodeConfig {
            name: "node-01".to_owned(),
            domain: "example.com".to_owned(),
            tailscale_ip: "100.64.0.1".to_owned(),
            proxy_network: "proxy-net".to_owned(),
        },
        ingress: IngressConfig {
            provider: "cloudflare".to_owned(),
            cf_api_token_key: "CF_API_TOKEN".to_owned(),
            cf_account_id_key: "CF_ACCOUNT_ID".to_owned(),
            cf_zone_id_key: "CF_ZONE_ID".to_owned(),
            cf_tunnel_id_key: "CF_TUNNEL_ID".to_owned(),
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
    let stack_dir = layout.runtime_stack_dir("db");
    std::fs::create_dir_all(&stack_dir)?;
    std::fs::write(
        stack_dir.join(".env"),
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
    Ok(())
}
