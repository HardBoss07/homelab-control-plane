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
fn watchdog_period_is_half_the_configured_interval() {
    assert_eq!(
        homelab_d::notify::watchdog_period_usec(Some("30000000")),
        Some(std::time::Duration::from_secs(15))
    );
    assert_eq!(homelab_d::notify::watchdog_period_usec(Some("0")), None);
    assert_eq!(homelab_d::notify::watchdog_period_usec(Some("nope")), None);
    assert_eq!(homelab_d::notify::watchdog_period_usec(None), None);
}
