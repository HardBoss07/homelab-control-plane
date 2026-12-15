use anyhow::Result;
use hl_cli::cli::CliCommand;
use hl_cli::service_activation::{
    activation_commands, containers_running, daemon_installed, healthz_ok, locate_deploy,
    systemd_active,
};
use std::path::Path;

fn deploy_tree(base: &Path) -> Result<()> {
    let deploy = base.join("deploy");
    std::fs::create_dir_all(deploy.join("core-ingress"))?;
    std::fs::write(deploy.join("homelab-d.service"), "[Unit]\n")?;
    std::fs::write(deploy.join("core-ingress/compose.yml"), "services: {}\n")?;
    Ok(())
}

#[test]
fn locate_deploy_prefers_root_then_working_directory() -> Result<()> {
    let root = tempfile::TempDir::new()?;
    let cwd = tempfile::TempDir::new()?;
    deploy_tree(root.path())?;
    deploy_tree(cwd.path())?;

    let found = locate_deploy(root.path(), cwd.path()).expect("root deploy dir wins");
    assert!(found.unit.starts_with(root.path()));
    assert!(found.compose.starts_with(root.path()));

    std::fs::remove_dir_all(root.path().join("deploy"))?;
    let found = locate_deploy(root.path(), cwd.path()).expect("working directory fallback");
    assert!(found.unit.starts_with(cwd.path()));
    Ok(())
}

#[test]
fn activation_commands_seal_identity_and_start_core_ingress() -> Result<()> {
    let deploy = tempfile::TempDir::new()?;
    deploy_tree(deploy.path())?;
    let paths = locate_deploy(deploy.path(), Path::new(".")).expect("deploy files exist");

    let commands = activation_commands(
        Path::new("/srv/homelab/secrets/identity.key"),
        &paths,
        "100.64.0.10",
    );
    let script = commands.join("\n");
    assert!(script.contains("sudo systemd-creds encrypt --name=age-identity"));
    assert!(script.contains("/etc/credstore.encrypted/homelab-age.cred"));
    assert!(script.contains("sudo install -m 0644"));
    assert!(script.contains("sudo systemctl enable --now homelab-d"));
    assert!(script.contains("TAILSCALE_IP=100.64.0.10"));
    assert!(script.contains("HOMELAB_UID="));
    assert!(script.contains("HOMELAB_GID="));
    assert!(script.contains("docker compose"));
    assert!(script.contains("pull"));
    assert!(script.contains("up -d"));
    Ok(())
}

#[test]
fn service_status_helpers_parse_systemctl_and_docker_output() {
    assert!(systemd_active("active\n"));
    assert!(!systemd_active("inactive\n"));
    assert!(!systemd_active("failed\n"));

    let ps = "core-ingress-traefik-1\ncore-ingress-cloudflared-1\n";
    assert!(containers_running(ps, &["traefik", "cloudflared"]));
    assert!(!containers_running(ps, &["traefik", "postgres"]));
}

#[test]
fn daemon_installed_checks_the_activation_binary_path() -> Result<()> {
    let dir = tempfile::TempDir::new()?;
    let binary = dir.path().join("homelab-d");
    assert!(!daemon_installed(&binary));
    std::fs::write(&binary, b"#!/bin/sh\n")?;
    assert!(daemon_installed(&binary));
    Ok(())
}

#[test]
fn root_override_is_rejected_for_activating_commands() {
    assert!(CliCommand::Init.requires_system_root());
    assert!(
        CliCommand::Bootstrap {
            bundle: std::path::PathBuf::from("bundle.age"),
            snapshot: None,
        }
        .requires_system_root()
    );
    assert!(!CliCommand::Status.requires_system_root());
    assert!(
        !CliCommand::Secret {
            command: hl_cli::cli::SecretCommand::List
        }
        .requires_system_root()
    );
}

#[test]
fn healthz_probe_accepts_only_success_responses() {
    assert!(healthz_ok(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\r\n{\"status\":\"ok\"}"
    ));
    assert!(healthz_ok("HTTP/1.0 200 OK\r\n\r\n"));
    assert!(!healthz_ok("HTTP/1.1 503 Service Unavailable\r\n\r\n"));
    assert!(!healthz_ok("HTTP/1.1 401 Unauthorized\r\n\r\n"));
    assert!(!healthz_ok(""));
}
