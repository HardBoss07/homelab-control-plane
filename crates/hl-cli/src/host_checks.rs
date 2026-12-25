use std::net::Ipv4Addr;
use std::process::Command;

use crate::firewall::MANAGED_ROOT;
use crate::prompts::Prompt;
use anyhow::{Context, Result, bail};
use hl_core::{
    PROXY_NETWORK, TAILSCALE_FIRST_OCTET, TAILSCALE_SECOND_OCTET_MAX, TAILSCALE_SECOND_OCTET_MIN,
};

/// Snapshot of the host prerequisites required by the control plane.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostStatus {
    pub docker_version: Option<String>,
    pub compose_version: Option<String>,
    pub homelab_user_exists: bool,
    pub homelab_in_docker_group: bool,
    pub root_owned_by_homelab: bool,
    pub proxy_net_exists: bool,
    pub tailscale_detected_ip: Option<String>,
}

impl HostStatus {
    /// Probes Docker, the homelab user, the data root, proxy-net, and Tailscale.
    #[must_use]
    pub fn probe() -> Self {
        let docker_version = output("docker", &["--version"]);
        let compose_version = output("docker", &["compose", "version"]);
        let homelab_user_exists = output("id", &["-u", "homelab"]).is_some();
        let homelab_in_docker_group = output("id", &["-nG", "homelab"])
            .is_some_and(|groups| groups.split_whitespace().any(|group| group == "docker"));
        let root_owned_by_homelab =
            output("stat", &["-c", "%U", MANAGED_ROOT]).is_some_and(|owner| owner == "homelab");
        let proxy_net_exists = Command::new("docker")
            .args(["network", "inspect", PROXY_NETWORK])
            .output()
            .is_ok_and(|result| result.status.success());
        let tailscale_detected_ip = output("tailscale", &["ip", "-4"]).and_then(|ip| {
            let address = ip.lines().next()?.trim().parse::<Ipv4Addr>().ok()?;
            let octets = address.octets();
            (octets[0] == TAILSCALE_FIRST_OCTET
                && (TAILSCALE_SECOND_OCTET_MIN..=TAILSCALE_SECOND_OCTET_MAX).contains(&octets[1]))
            .then(|| address.to_string())
        });
        Self {
            docker_version,
            compose_version,
            homelab_user_exists,
            homelab_in_docker_group,
            root_owned_by_homelab,
            proxy_net_exists,
            tailscale_detected_ip,
        }
    }

    /// Returns true when Docker Engine 24 or newer is installed.
    #[must_use]
    pub fn docker_ready(&self) -> bool {
        self.docker_version
            .as_deref()
            .and_then(version_major)
            .is_some_and(|major| major >= 24)
    }

    /// Returns true when the Docker Compose v2 plugin is installed.
    #[must_use]
    pub fn compose_ready(&self) -> bool {
        self.compose_version.is_some()
    }

    /// Returns true when every blocking prerequisite is present.
    #[must_use]
    pub fn all_ready(&self) -> bool {
        self.docker_ready()
            && self.compose_ready()
            && self.homelab_user_exists
            && self.homelab_in_docker_group
            && self.root_owned_by_homelab
            && self.proxy_net_exists
    }

    /// Lists missing prerequisites with the exact command that fixes each one.
    #[must_use]
    pub fn missing(&self) -> Vec<(String, String)> {
        let mut missing = Vec::new();
        if !self.docker_ready() {
            missing.push((
                "Docker Engine >= 24".to_owned(),
                "curl -fsSL https://get.docker.com | sh".to_owned(),
            ));
        }
        if !self.compose_ready() {
            missing.push((
                "Docker Compose v2".to_owned(),
                "apt-get install -y docker-compose-plugin".to_owned(),
            ));
        }
        if !self.homelab_user_exists {
            missing.push((
                "homelab user".to_owned(),
                format!(
                    "useradd --system --home-dir {MANAGED_ROOT} --shell /usr/sbin/nologin homelab"
                ),
            ));
        }
        if !self.homelab_in_docker_group {
            missing.push((
                "docker group membership".to_owned(),
                "usermod -aG docker homelab".to_owned(),
            ));
        }
        if !self.root_owned_by_homelab {
            missing.push((
                format!("{MANAGED_ROOT} ownership"),
                root_ownership_command(),
            ));
        }
        if !self.proxy_net_exists {
            missing.push((
                format!("{PROXY_NETWORK} network"),
                format!("docker network create {PROXY_NETWORK}"),
            ));
        }
        missing
    }
}

/// Returns true when the current process runs as root.
#[must_use]
pub fn is_root() -> bool {
    output("id", &["-u"]).is_some_and(|uid| uid == "0")
}

/// Installs or repairs the missing prerequisites automatically.
pub fn auto_install(status: &HostStatus, prompt: &mut dyn Prompt) -> Result<()> {
    if !status.docker_ready() {
        run("sh", &["-c", "curl -fsSL https://get.docker.com | sh"])?;
    }
    if !status.compose_ready() {
        run("apt-get", &["install", "-y", "docker-compose-plugin"])?;
    }
    if !status.homelab_user_exists {
        run(
            "useradd",
            &[
                "--system",
                "--home-dir",
                MANAGED_ROOT,
                "--shell",
                "/usr/sbin/nologin",
                "homelab",
            ],
        )?;
    }
    if !status.homelab_in_docker_group {
        run("usermod", &["-aG", "docker", "homelab"])?;
    }
    if !status.root_owned_by_homelab {
        let command = root_ownership_command();
        run("sh", &["-c", &command])?;
    }
    if !status.proxy_net_exists {
        create_proxy_network(prompt)?;
    }
    Ok(())
}

fn create_proxy_network(prompt: &mut dyn Prompt) -> Result<()> {
    let output = Command::new("docker")
        .args(["network", "create", PROXY_NETWORK])
        .output()
        .context("failed to run docker network create")?;
    if !output.status.success() {
        bail!(
            "command 'docker network create {PROXY_NETWORK}' failed with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let id = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if id.is_empty() {
        prompt.message(&format!("Created Docker network '{PROXY_NETWORK}'."))?;
    } else {
        prompt.message(&format!(
            "Created Docker network '{PROXY_NETWORK}' (id {id})."
        ))?;
    }
    Ok(())
}

/// Gives the homelab user ownership of the control plane root.
pub fn chown_homelab_root() -> Result<()> {
    run("chown", &["-R", "homelab:homelab", MANAGED_ROOT])
}

/// Returns the shell command that creates the control plane root and gives
/// the homelab user ownership of it.
fn root_ownership_command() -> String {
    format!("mkdir -p {MANAGED_ROOT} && chown -R homelab:homelab {MANAGED_ROOT}")
}

/// Returns the sudo command that fixes one missing prerequisite.
#[must_use]
pub fn sudo_command(command: &str) -> String {
    format!("sudo {command}")
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let result = Command::new(program).args(args).output().ok()?;
    if !result.status.success() {
        return None;
    }
    let text = String::from_utf8(result.stdout).ok()?;
    Some(text.trim().to_owned())
}

fn run(program: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(program)
        .args(args)
        .status()
        .with_context(|| format!("failed to run {program}"))?;
    if !status.success() {
        bail!("command '{program}' failed with {status}");
    }
    Ok(())
}

fn version_major(text: &str) -> Option<u32> {
    text.split_whitespace()
        .find(|token| token.starts_with(|character: char| character.is_ascii_digit()))
        .or_else(|| text.split_whitespace().find(|token| token.starts_with('v')))?
        .trim_start_matches('v')
        .split('.')
        .next()?
        .parse()
        .ok()
}
