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
