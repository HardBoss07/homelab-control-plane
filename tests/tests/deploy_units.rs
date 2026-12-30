//! Systemd unit hardening and daemon runtime path alignment.

use anyhow::{Context, Result};

fn systemd_unit() -> Result<String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../deploy/homelab-d.service");
    std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))
}

#[test]
fn daemon_runs_unprivileged_with_scoped_runtime_directory() -> Result<()> {
    let unit = systemd_unit()?;

    assert!(unit.contains("User=homelab"));
    assert!(unit.contains("Group=homelab"));
    assert!(unit.contains("SupplementaryGroups=docker"));
    assert!(!unit.contains("User=root"));

    assert!(unit.contains("RuntimeDirectory=homelab-d"));
    assert!(unit.contains("RuntimeDirectoryMode=0700"));
    assert!(unit.contains("ReadWritePaths=/srv/homelab"));
    assert!(
        hl_core::DEFAULT_RUNTIME_ENV_DIR.starts_with("/run/homelab-d/"),
        "runtime .env files must live on tmpfs outside /srv/homelab"
    );
    assert!(
        !unit.contains("ReadWritePaths=/srv/homelab /run"),
        "unit must not grant broad /run write access:\n{unit}"
    );

    let socket = format!(
        "Environment=HOMELAB_D_SOCKET={}",
        homelab_d::ipc::DEFAULT_SOCKET_PATH
    );
    assert!(
        unit.contains(&socket),
        "unit socket path must match the daemon default {socket}:\n{unit}"
    );
    assert!(homelab_d::ipc::DEFAULT_SOCKET_PATH.starts_with("/run/homelab-d/"));
    Ok(())
}

#[test]
fn daemon_notifies_systemd_and_probes_readiness() -> Result<()> {
    let unit = systemd_unit()?;

    assert!(
        unit.contains("Type=notify"),
        "unit must use sd_notify readiness"
    );
    assert!(unit.contains("NotifyAccess=main"));
    assert!(
        unit.contains("WatchdogSec=30"),
        "unit must enable the watchdog"
    );
    assert!(
        unit.contains(
            "ExecStartPost=/usr/bin/curl -fsS --max-time 5 http://127.0.0.1:8443/healthz"
        ),
        "unit must probe the loopback readiness endpoint:\n{unit}"
    );
    Ok(())
}

#[test]
fn daemon_binds_traefik_proxy_listeners_on_docker_bridge() -> Result<()> {
    let unit = systemd_unit()?;

    // Traefik reaches the webhook and console through the docker0 gateway.
    assert!(
        unit.contains("Environment=HOMELAB_D_WEBHOOK_ADDR=172.17.0.1:8787"),
        "webhook listener must bind the docker0 gateway:\n{unit}"
    );
    assert!(
        unit.contains("Environment=HOMELAB_WEB_INTERNAL_ADDR=172.17.0.1:8443"),
        "internal console listener must bind the docker0 gateway:\n{unit}"
    );
    Ok(())
}

#[test]
fn installer_is_valid_and_targets_expected_paths() -> Result<()> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/install.sh");
    let script =
        std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;

    assert!(
        script.contains("set -euo pipefail"),
        "installer must fail fast:\n{script}"
    );
    for needle in [
        "/usr/local/bin",
        "/etc/systemd/system",
        "homelab-d.service",
        "hl-cli init runs systemd-creds",
        "encrypt into the encrypted credential store",
        "sudo hl-cli init",
        "systemctl enable --now homelab-d",
        "secrets",
        "0700",
        "hl-tui",
        "hl-log",
        "hl-mcp",
        "cp -R \"$SOURCE_DIR/deploy/.\" \"$ROOT/deploy/\"",
    ] {
        assert!(
            script.contains(needle),
            "installer must mention {needle}:\n{script}"
        );
    }

    for needle in [
        "for candidate in $(seq 950 989); do",
        "getent passwd \"$candidate\"",
        "getent group \"$candidate\"",
        "no free UID/GID in 950..989",
        "HOMELAB_ID=\"$(allocate_id)\"",
        "groupadd --system --gid \"$HOMELAB_GID\" homelab",
        "useradd --system --uid \"$HOMELAB_UID\" --gid homelab",
    ] {
        assert!(
            script.contains(needle),
            "installer must allocate fresh homelab UID/GID safely ({needle}):\n{script}"
        );
    }
    assert!(
        !script.contains("33 | 999 | 1000 | 1001"),
        "unreachable container-ID case guard in the 950..989 allocator must be removed"
    );
    assert!(
        !script.contains("usermod -u"),
        "installer must never mutate an existing homelab UID:\n{script}"
    );
    assert!(
        !script.contains("userns-remap"),
        "installer must not enable Docker userns-remap:\n{script}"
    );

    assert!(
        script.contains("[ ! -e \"$ACME_FILE\" ] && [ ! -L \"$ACME_FILE\" ]"),
        "installer must not overwrite a dangling ACME symlink:\n{script}"
    );
    for needle in [
        "DATA_DIR=\"${ROOT%/}/data\"",
        "-path \"$ACME_FILE\" -prune -o",
        "-path \"$DATA_DIR/*\"",
        "! -path \"$DATA_DIR/core-ingress\"",
        "! -path \"$DATA_DIR/core-ingress/letsencrypt\"",
        "! -path \"$DATA_DIR/core-ingress/letsencrypt/*\"",
        "-exec chown -h homelab:homelab {} +",
    ] {
        assert!(
            script.contains(needle),
            "installer ownership repair must skip app data and the existing ACME file ({needle}):\n{script}"
        );
    }
    assert!(
        !script.contains("chown -R homelab:homelab \"$ROOT\""),
        "installer must not recursively chown over live ACME state:\n{script}"
    );

    assert!(
        script.contains("while [ \"$ROOT\" != \"/\" ] && [ \"${ROOT%/}\" != \"$ROOT\" ]; do"),
        "installer must strip every trailing slash, not just one:\n{script}"
    );
    assert!(
        script.contains("[ -n \"$ROOT\" ] || ROOT=\"/\""),
        "installer must fall back to the filesystem root for empty input:\n{script}"
    );
    assert!(
        script.contains("ACME_FILE=\"${ROOT%/}/data/core-ingress/letsencrypt/acme.json\""),
        "installer ACME path must never contain a double slash:\n{script}"
    );

    assert_bash_syntax(&path, &script)?;
    Ok(())
}

/// Runs `bash -n` with LF input, normalizing any CRLF bytes before the check.
fn assert_bash_syntax(path: &std::path::Path, script: &str) -> Result<()> {
    let normalized = script.replace("\r\n", "\n");
    if let Ok(mut child) = std::process::Command::new("bash")
        .arg("-n")
        .stdin(std::process::Stdio::piped())
        .spawn()
    {
        use std::io::Write;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(normalized.as_bytes())?;
        }
        assert!(
            child.wait()?.success(),
            "bash -n rejected {}",
            path.display()
        );
    }
    Ok(())
}

#[test]
fn restore_drill_script_is_valid() -> Result<()> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/restore-drill.sh");
    let script =
        std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;

    assert!(script.contains("set -euo pipefail"));
    for needle in [
        "restore-bundle",
        "--target",
        "--webhook-test",
        "check_mode",
        "secrets/identity.key",
        "INTERNAL_ADDR=\"${HOMELAB_WEB_INTERNAL_ADDR:-172.17.0.1:8443}\"",
        "ready=0",
        "[ \"$ready\" -eq 1 ] || die",
    ] {
        assert!(
            script.contains(needle),
            "restore drill must mention {needle}:\n{script}"
        );
    }

    assert_bash_syntax(&path, &script)
}

#[test]
fn watchdog_period_is_half_the_configured_interval() {
    assert_eq!(
        homelab_d::notify::watchdog_period_usec(Some("30000000")),
        Some(std::time::Duration::from_secs(15))
    );
    assert_eq!(homelab_d::notify::watchdog_period_usec(Some("0")), None);
    assert_eq!(homelab_d::notify::watchdog_period_usec(Some("nope")), None);
    assert_eq!(homelab_d::notify::watchdog_period_usec(None), None);
}
