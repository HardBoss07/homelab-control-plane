//! Shared fixtures for the wipe planner, guard, and executor tests.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::Path;

use anyhow::Result;
use hl_cli::prompts::Prompt;
use hl_cli::wipe::{DockerStack, ManagedProject, OpOutcome, OpResult, WipeHost};
use zeroize::Zeroizing;

/// Manifest with one tracked stack and a Restic backup repository key.
pub const MANIFEST: &str = r#"
[node]
name = "node-a"
domain = "example.com"
tailscale_ip = "100.64.0.1"
proxy_network = "proxy-net"

[ingress]
provider = "cloudflare"
cf_api_token_key = "CF_API_TOKEN"
cf_account_id_key = "CF_ACCOUNT_ID"
cf_zone_id_key = "CF_ZONE_ID"
cf_tunnel_id_key = "CF_TUNNEL_ID"

[backup]
enabled = true
repository_key = "RESTIC_REPOSITORY"
password_key = "RESTIC_PASSWORD"
schedule = "0 3 * * *"
keep_daily = 7
keep_weekly = 4
keep_monthly = 6

[stacks.nextcloud]
source_type = "image"
image = "nextcloud:latest"
build_mode = "image"
"#;

/// Recording host. Mutations touch the real temporary tree so idempotency is
/// exercised end to end.
#[derive(Debug, Default)]
pub struct MockHost {
    pub managed: Vec<ManagedProject>,
    pub attachments: Vec<String>,
    pub volumes: Vec<String>,
    pub containers: BTreeMap<String, Vec<String>>,
    pub mutations: Vec<String>,
    pub volume_flags: Vec<bool>,
}

impl MockHost {
    fn record(&mut self, label: String) {
        self.mutations.push(label);
    }
}

impl WipeHost for MockHost {
    fn managed_projects(&self) -> Vec<ManagedProject> {
        self.managed.clone()
    }

    fn network_attachments(&self, _network: &str) -> Vec<String> {
        self.attachments.clone()
    }

    fn project_volumes(&self, _project: &str) -> Vec<String> {
        self.volumes.clone()
    }

    fn project_containers(&self, project: &str) -> Vec<String> {
        self.containers.get(project).cloned().unwrap_or_default()
    }

    fn stop_unit(&mut self, unit: &str) -> OpResult {
        self.record(format!("stop {unit}"));
        Ok(OpOutcome::Done)
    }

    fn disable_unit(&mut self, unit: &str) -> OpResult {
        self.record(format!("disable {unit}"));
        Ok(OpOutcome::Done)
    }

    fn daemon_reload(&mut self) -> OpResult {
        self.record("daemon-reload".to_owned());
        Ok(OpOutcome::Done)
    }

    fn remove_path(&mut self, path: &Path) -> OpResult {
        self.record(format!("remove {}", path.display()));
        let Ok(metadata) = path.symlink_metadata() else {
            return Ok(OpOutcome::AlreadyAbsent);
        };
        let result = if metadata.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        };
        result
            .map(|()| OpOutcome::Done)
            .map_err(|error| error.to_string())
    }

    fn compose_down(&mut self, stack: &DockerStack, remove_volumes: bool) -> OpResult {
        self.record(format!("down {}", stack.project));
        self.volume_flags.push(remove_volumes);
        Ok(OpOutcome::Done)
    }

    fn remove_network(&mut self, network: &str) -> OpResult {
        self.record(format!("network rm {network}"));
        Ok(OpOutcome::Done)
    }
}

/// Prompt with scripted text and confirmation answers.
#[derive(Debug, Default)]
pub struct TestPrompt {
    pub messages: Vec<String>,
    pub texts: VecDeque<String>,
    pub confirms: VecDeque<bool>,
    pub confirm_defaults: Vec<(String, bool)>,
    pub interactive: bool,
}

impl TestPrompt {
    /// Creates an interactive prompt with no scripted answers.
    #[must_use]
    pub fn interactive() -> Self {
        Self {
            interactive: true,
            ..Self::default()
        }
    }
}

impl Prompt for TestPrompt {
    fn is_interactive(&self) -> bool {
        self.interactive
    }

    fn text(&mut self, _label: &str, _default: Option<&str>) -> Result<String> {
        Ok(self.texts.pop_front().unwrap_or_default())
    }

    fn prefilled_text(&mut self, _label: &str, _initial: &str) -> Result<String> {
        Ok(self.texts.pop_front().unwrap_or_default())
    }

    fn password(&mut self, _label: &str) -> Result<Zeroizing<String>> {
        Ok(Zeroizing::new(String::new()))
    }

    fn select(&mut self, _label: &str, _options: &[String]) -> Result<usize> {
        Ok(0)
    }

    fn multi_select(&mut self, _label: &str, _options: &[String]) -> Result<Vec<usize>> {
        Ok(Vec::new())
    }

    fn confirm(&mut self, label: &str) -> Result<bool> {
        self.confirm_defaults.push((label.to_owned(), false));
        Ok(self.confirms.pop_front().unwrap_or(false))
    }

    fn confirm_default(&mut self, label: &str, default: bool) -> Result<bool> {
        self.confirm_defaults.push((label.to_owned(), default));
        Ok(self.confirms.pop_front().unwrap_or(default))
    }

    fn message(&mut self, text: &str) -> Result<()> {
        self.messages.push(text.to_owned());
        Ok(())
    }
}

/// Builds a realistic post-install tree under `root`.
pub fn populated_tree(root: &Path) -> Result<()> {
    for dir in [
        "config",
        "secrets",
        "runtime/transactions",
        "runtime/stacks/nextcloud",
        "sources",
        "data/core-ingress/letsencrypt",
        "logs",
        "staging",
        "backups",
        "deploy/core-ingress",
    ] {
        fs::create_dir_all(root.join(dir))?;
    }
    fs::write(root.join("config/homelab.toml"), MANIFEST)?;
    fs::write(
        root.join("runtime/stacks/nextcloud/compose.yml"),
        "services: {}\n",
    )?;
    fs::write(
        root.join("deploy/core-ingress/compose.yml"),
        "services: {}\n",
    )?;
    fs::write(root.join("secrets/vault.age"), "sealed")?;
    Ok(())
}
