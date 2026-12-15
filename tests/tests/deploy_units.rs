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
        "/etc/credstore.encrypted/homelab-age.cred",
        "systemd-creds encrypt --name=age-identity",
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

    assert_bash_syntax(&path, &script)?;
    Ok(())
}

fn find_bash_binary() -> Option<std::path::PathBuf> {
    #[cfg(unix)]
    {
        Some(std::path::PathBuf::from("bash"))
    }
    #[cfg(not(unix))]
    {
        let git_bash = std::path::PathBuf::from(r"C:\Program Files\Git\bin\bash.exe");
        if git_bash.is_file()
            && std::process::Command::new(&git_bash)
                .arg("--version")
                .output()
                .is_ok_and(|out| out.status.success())
        {
            Some(git_bash)
        } else {
            None
        }
    }
}

/// Runs `bash -n` with LF input; a Windows checkout may carry CRLF bytes and
/// Windows `bash` may resolve to an unconfigured WSL stub.
fn assert_bash_syntax(path: &std::path::Path, script: &str) -> Result<()> {
    let Some(bash) = find_bash_binary() else {
        return Ok(());
    };
    let normalized = script.replace("\r\n", "\n");
    if let Ok(mut child) = std::process::Command::new(bash)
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
