//! Guided CLI workflows driven by scripted terminal prompts.

use std::collections::VecDeque;
use std::path::PathBuf;

use anyhow::{Result, bail};
use hl_cli::cli::SecretCommand;
use hl_cli::commands::{add, apply, init, secret, session};
use hl_cli::identity::identity_path;
use hl_cli::prompts::Prompt;
use hl_core::{Exposure, Manifest};
use hl_secrets::VaultIdentity;
use homelab_tests::TestEnv;
use zeroize::Zeroizing;

enum Reply {
    Text(String),
    Password(String),
    Select(usize),
    Multi(Vec<usize>),
    Confirm(bool),
}

#[derive(Default)]
struct ScriptedPrompt {
    responses: VecDeque<Reply>,
    messages: Vec<String>,
}

impl ScriptedPrompt {
    fn new(responses: Vec<Reply>) -> Self {
        Self {
            responses: responses.into(),
            messages: Vec::new(),
        }
    }

    fn next(&mut self) -> Result<Reply> {
        self.responses
            .pop_front()
            .ok_or_else(|| anyhow::anyhow!("scripted prompt ran out of responses"))
    }

    fn messages(&self) -> String {
        self.messages.join("\n")
    }
}

impl Prompt for ScriptedPrompt {
    fn text(&mut self, label: &str, _default: Option<&str>) -> Result<String> {
        match self.next()? {
            Reply::Text(value) => Ok(value),
            _ => bail!("expected text for {label}"),
        }
    }

    fn password(&mut self, label: &str) -> Result<Zeroizing<String>> {
        match self.next()? {
            Reply::Password(value) => Ok(Zeroizing::new(value)),
            _ => bail!("expected password for {label}"),
        }
    }

    fn select(&mut self, label: &str, options: &[String]) -> Result<usize> {
        let index = match self.next()? {
            Reply::Select(index) => index,
            _ => bail!("expected select for {label}"),
        };
        if index >= options.len() {
            bail!("scripted index {index} is outside {label}");
        }
        Ok(index)
    }

    fn multi_select(&mut self, label: &str, options: &[String]) -> Result<Vec<usize>> {
        let indexes = match self.next()? {
            Reply::Multi(indexes) => indexes,
            _ => bail!("expected multi-select for {label}"),
        };
        if indexes.iter().any(|index| *index >= options.len()) {
            bail!("scripted multi-select is outside {label}");
        }
        Ok(indexes)
    }

    fn confirm(&mut self, label: &str) -> Result<bool> {
        match self.next()? {
            Reply::Confirm(value) => Ok(value),
            _ => bail!("expected confirm for {label}"),
        }
    }

    fn message(&mut self, text: &str) -> Result<()> {
        self.messages.push(text.to_owned());
        Ok(())
    }
}

fn init_script() -> ScriptedPrompt {
    ScriptedPrompt::new(vec![
        Reply::Text("node-01".into()),
        Reply::Text("example.com".into()),
        Reply::Text("100.64.0.10".into()),
        Reply::Confirm(true),
        Reply::Text("local:/repo".into()),
        Reply::Password("restic-pass".into()),
    ])
}

fn add_script() -> ScriptedPrompt {
    ScriptedPrompt::new(vec![
        Reply::Select(1),
        Reply::Text("media".into()),
        Reply::Text("jellyfin".into()),
        Reply::Multi(vec![0]),
        Reply::Select(0),
        Reply::Select(2),
        Reply::Text("media".into()),
        Reply::Confirm(false),
        Reply::Multi(vec![0]),
        Reply::Text(String::new()),
    ])
}

fn initialized() -> Result<(TestEnv, VaultIdentity)> {
    let env = TestEnv::new()?;
    let mut prompt = init_script();
    init::run(env.layout(), &mut prompt)?;
    let identity = hl_cli::identity::load_identity(env.layout())?;
    Ok((env, identity))
}

#[test]
fn init_creates_identity_vault_and_manifest() -> Result<()> {
    let (env, identity) = initialized()?;
    let layout = env.layout();

    assert!(identity_path(layout).is_file());
    assert!(layout.vault_path().is_file());
    assert!(layout.totp_path().is_file());
    assert!(!layout.transactions_dir().join("init.wizard.tmp").exists());

    let manifest = Manifest::from_toml_str(&std::fs::read_to_string(layout.manifest_path())?)?;
    assert_eq!(manifest.node.name, "node-01");
    assert_eq!(manifest.node.domain, "example.com");
    assert_eq!(manifest.node.tailscale_ip, "100.64.0.10");
    assert!(manifest.backup.is_some());

    let vault = hl_secrets::load_vault(layout, &identity)?;
    assert_eq!(
        vault.admin_value("RESTIC_REPOSITORY").as_deref(),
        Some("local:/repo")
    );
    Ok(())
}

#[test]
fn add_preset_stack_writes_route_volume_and_compose() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = add_script();
    add::run(layout, &mut prompt)?;

    let manifest = Manifest::from_toml_str(&std::fs::read_to_string(layout.manifest_path())?)?;
    let stack = manifest.stacks.get("media").expect("media stack");
    assert_eq!(stack.routes[0].exposure, Exposure::Tailscale);
    assert_eq!(stack.routes[0].subdomain, "media");
    assert_eq!(stack.volumes.len(), 1);
    assert_eq!(stack.volumes[0].container_path, "/cache");
    assert_eq!(stack.source_type, hl_core::SourceType::Preset);

    let identity = hl_cli::identity::load_identity(layout)?;
    let vault = hl_secrets::load_vault(layout, &identity)?;
    let report = apply::render_runtime(layout, &manifest, &vault)?;
    assert_eq!(report.stacks, vec!["media".to_owned()]);
    assert_eq!(report.env_files, 1);
    assert!(hl_docker::standalone_file_path(layout, "media").is_file());
    let env_file = layout.runtime_stack_dir("media").join(".env");
    assert!(
        env_file.is_file(),
        "zero-secret stack must still get a .env file"
    );
    assert!(layout.traefik_dynamic_path().is_file());
    Ok(())
}

#[test]
fn apply_snapshots_previous_and_rollback_restores_it() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = add_script();
    add::run(layout, &mut prompt)?;
    let manifest = Manifest::from_toml_str(&std::fs::read_to_string(layout.manifest_path())?)?;
    let identity = hl_cli::identity::load_identity(layout)?;
    let vault = hl_secrets::load_vault(layout, &identity)?;

    apply::render_runtime(layout, &manifest, &vault)?;
    let compose = hl_docker::standalone_file_path(layout, "media");
    std::fs::write(&compose, b"sentinel: true\n")?;

    apply::render_runtime(layout, &manifest, &vault)?;
    assert_ne!(std::fs::read(&compose)?, b"sentinel: true\n");

    let restored: PathBuf = apply::restore_previous(layout, "media")?;
    assert_eq!(restored, compose);
    assert_eq!(std::fs::read(&compose)?, b"sentinel: true\n");
    Ok(())
}

#[test]
fn secret_set_rotate_and_list_never_print_values() -> Result<()> {
    let (env, identity) = initialized()?;
    let layout = env.layout();

    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(0),
        Reply::Text("API_TOKEN".into()),
        Reply::Password("first-value".into()),
    ]);
    secret::run(layout, &mut prompt, &SecretCommand::Set)?;
    let before = hl_secrets::load_vault(layout, &identity)?
        .admin_value("API_TOKEN")
        .expect("api token");
    assert_eq!(before, "first-value");

    let mut prompt = ScriptedPrompt::new(vec![Reply::Select(0), Reply::Select(0)]);
    secret::run(layout, &mut prompt, &SecretCommand::Rotate)?;
    let after = hl_secrets::load_vault(layout, &identity)?
        .admin_value("API_TOKEN")
        .expect("api token");
    assert_ne!(after, before);

    let mut prompt = ScriptedPrompt::new(vec![]);
    secret::run(layout, &mut prompt, &SecretCommand::List)?;
    let output = prompt.messages();
    assert!(output.contains("API_TOKEN"));
    assert!(!output.contains(&after));
    assert!(!output.contains(&before));
    Ok(())
}

#[test]
fn discard_removes_pending_wizard_session() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let engine = hl_wizard::WizardEngine::start_add_stack(
        layout.clone(),
        "discard-test".to_owned(),
        1_700_000_000,
    )?;
    let _ = engine.session();
    assert_eq!(session::add_stack_sessions(layout)?.len(), 1);

    let mut prompt = ScriptedPrompt::new(vec![Reply::Select(0)]);
    session::discard(layout, &mut prompt)?;
    assert!(session::add_stack_sessions(layout)?.is_empty());
    Ok(())
}
