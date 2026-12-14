use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use hl_core::{Manifest, PathLayout};

use crate::host_checks::is_root;
use crate::prompts::Prompt;

mod health;
pub use health::response_ok as healthz_ok;

const UNIT_NAME: &str = "homelab-d.service";
const INGRESS_COMPOSE: &str = "core-ingress/compose.yml";
const CREDSTORE_DIR: &str = "/etc/credstore.encrypted";
const SEALED_CREDENTIAL: &str = "/etc/credstore.encrypted/homelab-age.cred";
const INSTALLED_UNIT: &str = "/etc/systemd/system/homelab-d.service";

/// Host deployment files required to start the daemon and core ingress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeployPaths {
    pub unit: PathBuf,
    pub compose: PathBuf,
}

/// Finds `deploy/` under the control plane root first, then the working directory.
#[must_use]
pub fn locate_deploy(root: &Path, working_dir: &Path) -> Option<DeployPaths> {
    let root_deploy = root.join("deploy");
    let deploy = if root_deploy.is_dir() {
        root_deploy
    } else {
        working_dir.join("deploy")
    };
    let unit = deploy.join(UNIT_NAME);
    let compose = deploy.join(INGRESS_COMPOSE);
    (unit.is_file() && compose.is_file()).then_some(DeployPaths { unit, compose })
}

/// Returns the exact commands an unprivileged operator must run with `sudo`.
#[must_use]
pub fn activation_commands(
    identity: &Path,
    paths: &DeployPaths,
    tailscale_ip: &str,
) -> Vec<String> {
    vec![
        format!("sudo install -d -m 0700 {CREDSTORE_DIR}"),
        format!(
            "sudo systemd-creds encrypt --name=age-identity {} {SEALED_CREDENTIAL}",
            identity.display()
        ),
        format!(
            "sudo install -m 0644 {} {INSTALLED_UNIT}",
            paths.unit.display()
        ),
        "sudo systemctl daemon-reload".to_owned(),
        "sudo systemctl enable --now homelab-d".to_owned(),
        compose_command(paths, "pull", tailscale_ip),
        compose_command(paths, "up -d", tailscale_ip),
    ]
}

/// Returns true when `systemctl is-active` reports the unit as active.
#[must_use]
pub fn systemd_active(output: &str) -> bool {
    output.trim() == "active"
}

/// Returns true when every named container appears in `docker ps` output.
#[must_use]
pub fn containers_running(output: &str, names: &[&str]) -> bool {
    names.iter().all(|name| {
        output.lines().any(|line| {
            line.split_whitespace()
                .any(|token| token.trim_end_matches(',').contains(name))
        })
    })
}

/// Seals the identity, installs the unit, and starts the daemon and ingress as root.
pub fn activate_root(identity: &Path, paths: &DeployPaths, tailscale_ip: &str) -> Result<()> {
    let credstore = Path::new(CREDSTORE_DIR);
    fs::create_dir_all(credstore)
        .with_context(|| format!("failed to create {}", credstore.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(credstore, fs::Permissions::from_mode(0o700))
            .with_context(|| format!("failed to secure {}", credstore.display()))?;
    }

    run(
        "systemd-creds",
        &[
            OsStr::new("encrypt"),
            OsStr::new("--name=age-identity"),
            identity.as_os_str(),
            OsStr::new(SEALED_CREDENTIAL),
        ],
    )?;
    run(
        "install",
        &[
            OsStr::new("-m"),
            OsStr::new("0644"),
            paths.unit.as_os_str(),
            OsStr::new(INSTALLED_UNIT),
        ],
    )?;
    run("systemctl", &[OsStr::new("daemon-reload")])?;
    run(
        "systemctl",
        &[
            OsStr::new("enable"),
            OsStr::new("--now"),
            OsStr::new("homelab-d"),
        ],
    )?;
    run_compose(paths, "pull", tailscale_ip)?;
    run_compose(paths, "up -d", tailscale_ip)?;
    Ok(())
}

/// Runs the post-commit activation gate and prints the final operator summary.
pub fn activate(
    layout: &PathLayout,
    manifest: &Manifest,
    identity: &Path,
    prompt: &mut dyn Prompt,
) -> Result<()> {
    let working_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let Some(paths) = locate_deploy(layout.root(), &working_dir) else {
        prompt.message(
            "Deploy files were not found under deploy/. Skipping service activation; \
             install deploy/homelab-d.service and deploy/core-ingress/compose.yml first.",
        )?;
        return print_summary(manifest, prompt);
    };

    if is_root() {
        activate_root(identity, &paths, &manifest.node.tailscale_ip)?;
        verify_services(&manifest.node.tailscale_ip)?;
        prompt.message("homelab-d and core ingress services are active.")?;
    } else {
        prompt.message("Run these commands in a second terminal window:")?;
        for command in activation_commands(identity, &paths, &manifest.node.tailscale_ip) {
            prompt.message(&command)?;
        }
        prompt.message(&format!(
            "TAILSCALE_IP={} is applied by the printed compose commands.",
            manifest.node.tailscale_ip
        ))?;
        verify_interactive(prompt, &manifest.node.tailscale_ip)?;
    }
    print_summary(manifest, prompt)
}

fn verify_interactive(prompt: &mut dyn Prompt, tailscale_ip: &str) -> Result<()> {
    let options = vec![
        "Verify services are running now".to_owned(),
        "Finish without starting services".to_owned(),
    ];
    loop {
        if prompt.select("Service activation", &options)? == 1 {
            return Ok(());
        }
        if services_ready(tailscale_ip) {
            prompt.message("homelab-d and core ingress services are active.")?;
            return Ok(());
        }
        prompt.message("Services are not active yet. Finish activation and try again.")?;
    }
}

fn verify_services(tailscale_ip: &str) -> Result<()> {
    for _ in 0..15 {
        if services_ready(tailscale_ip) {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    bail!("homelab-d or core ingress containers did not become active")
}
fn services_ready(tailscale_ip: &str) -> bool {
    let active = Command::new("systemctl")
        .args(["is-active", "homelab-d"])
        .output()
        .ok()
        .is_some_and(|output| systemd_active(&String::from_utf8_lossy(&output.stdout)));
    let running = Command::new("docker")
        .args(["ps", "--format", "{{.Names}}"])
        .output()
        .ok()
        .is_some_and(|output| {
            containers_running(
                &String::from_utf8_lossy(&output.stdout),
                &["traefik", "cloudflared"],
            )
        });
    active && running && health::ready(tailscale_ip)
}

fn print_summary(manifest: &Manifest, prompt: &mut dyn Prompt) -> Result<()> {
    prompt.message(&format!(
        "Tailscale Web Console: http://{}:8443",
        manifest.node.tailscale_ip
    ))?;
    prompt.message(&format!(
        "Admin webhook URL: https://{}.{}/webhooks/github",
        manifest.ingress.admin_subdomain, manifest.node.domain
    ))?;
    prompt.message("Next step: run `hl-cli add` to onboard a stack.")?;
    Ok(())
}

fn compose_command(paths: &DeployPaths, action: &str, tailscale_ip: &str) -> String {
    format!(
        "sudo env TAILSCALE_IP={tailscale_ip} docker compose -f {} {action}",
        paths.compose.display()
    )
}

fn run_compose(paths: &DeployPaths, action: &str, tailscale_ip: &str) -> Result<()> {
    let status = Command::new("docker")
        .arg("compose")
        .arg("-f")
        .arg(&paths.compose)
        .args(action.split_whitespace())
        .env("TAILSCALE_IP", tailscale_ip)
        .status()
        .context("failed to run docker compose")?;
    if !status.success() {
        bail!("docker compose {action} failed with {status}");
    }
    Ok(())
}

fn run(program: &str, args: &[&OsStr]) -> Result<()> {
    let status = Command::new(program)
        .args(args)
        .status()
        .with_context(|| format!("failed to run {program}"))?;
    if !status.success() {
        bail!("command '{program}' failed with {status}");
    }
    Ok(())
}
