//! Read-only host checks reported by `hl-cli doctor`.

use std::fs;
use std::path::{Path, PathBuf};

use hl_core::PathLayout;

use super::probe::status_code;
pub(crate) use super::probe::{connect, exchange, first_line};
/// Default loopback readiness probe served by `homelab-d`.
pub fn default_health_addr() -> String {
    format!("127.0.0.1:{}", hl_core::WEB_CONSOLE_PORT)
}
/// Default Docker bridge address the internal console listener binds.
pub const DEFAULT_INTERNAL_ADDR: &str = "172.17.0.1:8443";
/// Default Docker bridge address the webhook listener binds.
pub const DEFAULT_WEBHOOK_ADDR: &str = "172.17.0.1:8787";

/// Returns the internal console address the daemon binds, honoring the
/// `HOMELAB_WEB_INTERNAL_ADDR` environment override the same way the daemon
/// does.
pub fn default_internal_addr() -> String {
    std::env::var("HOMELAB_WEB_INTERNAL_ADDR")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_INTERNAL_ADDR.to_owned())
}
/// Installed daemon binary path checked by activation and doctor.
pub const DAEMON_BINARY: &str = "/usr/local/bin/homelab-d";

/// Outcome of one doctor check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    Pass,
    Fail,
    Skip,
}

impl CheckStatus {
    /// Short uppercase label used in the report.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::Skip => "SKIP",
        }
    }
}

/// One named doctor result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub name: &'static str,
    pub status: CheckStatus,
    pub detail: String,
}

impl Check {
    fn pass(name: &'static str, detail: impl Into<String>) -> Self {
        Self {
            name,
            status: CheckStatus::Pass,
            detail: detail.into(),
        }
    }

    fn fail(name: &'static str, detail: impl Into<String>) -> Self {
        Self {
            name,
            status: CheckStatus::Fail,
            detail: detail.into(),
        }
    }
}

/// Checks that the standard directory tree exists and `secrets/` is mode `0700`.
#[must_use]
pub fn check_root(layout: &PathLayout) -> Check {
    let required = [
        layout.config_dir(),
        layout.secrets_dir(),
        layout.runtime_dir(),
        layout.sources_dir(),
        layout.data_dir(),
        layout.staging_dir(),
    ];
    let missing: Vec<PathBuf> = required.into_iter().filter(|path| !path.is_dir()).collect();
    if !missing.is_empty() {
        let names: Vec<String> = missing
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        return Check::fail(
            "root layout",
            format!("missing directories: {}", names.join(", ")),
        );
    }
    match check_mode(&layout.secrets_dir(), 0o700) {
        Ok(detail) => Check::pass("root layout", detail),
        Err(error) => Check::fail("root layout", error),
    }
}

/// Checks that `identity.key` is readable and carries mode `0600`.
#[must_use]
pub fn check_identity(layout: &PathLayout) -> Check {
    let path = crate::identity::plain_identity_path(layout);
    if fs::File::open(&path).is_err() {
        return Check::fail(
            "identity key",
            format!("{} is missing or unreadable", path.display()),
        );
    }
    match check_mode(&path, 0o600) {
        Ok(detail) => Check::pass("identity key", detail),
        Err(error) => Check::fail("identity key", error),
    }
}

/// Checks that `vault.age` decrypts with the saved identity.
#[must_use]
pub fn check_vault(layout: &PathLayout) -> Check {
    let opened = crate::identity::load_identity(layout)
        .and_then(|identity| hl_secrets::load_vault(layout, &identity).map_err(Into::into));
    match opened {
        Ok(data) => Check::pass(
            "vault decryption",
            format!("decrypted ({} admin keys)", data.admin.len()),
        ),
        Err(error) => Check::fail("vault decryption", error.to_string()),
    }
}

/// Checks that the daemon binary exists at the given path.
#[must_use]
pub fn check_daemon_binary(path: &Path) -> Check {
    if crate::service_activation::daemon_installed(path) {
        Check::pass("daemon binary", format!("found {}", path.display()))
    } else {
        Check::fail(
            "daemon binary",
            format!(
                "{} is missing; install the homelab-d binary first",
                path.display()
            ),
        )
    }
}

/// Checks the loopback `/healthz` readiness endpoint.
#[must_use]
pub fn check_health(address: &str) -> Check {
    let request = format!("GET /healthz HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
    match exchange(address, request.as_bytes()) {
        Ok(response) if crate::service_activation::healthz_ok(&response) => {
            Check::pass("healthz readiness", format!("200 OK from {address}"))
        }
        Ok(response) => Check::fail(
            "healthz readiness",
            format!("{address} returned {}", first_line(&response)),
        ),
        Err(error) => Check::fail("healthz readiness", format!("{address}: {error}")),
    }
}

/// Checks that the webhook listener accepts a TCP connection.
#[must_use]
pub fn check_webhook_reachable(address: &str) -> Check {
    match connect(address) {
        Ok(_) => Check::pass("webhook reachability", format!("connected to {address}")),
        Err(error) => Check::fail("webhook reachability", format!("{address}: {error}")),
    }
}

/// Checks that the internal console listener is up and that `/healthz` stays
/// loopback-only. Doctor connects from the host, so the peer address is not
/// loopback and the daemon must answer 403; a 403 therefore proves both that
/// the listener is running and that the loopback guard is enforced.
#[must_use]
pub fn check_internal_health(address: &str) -> Check {
    let request = format!("GET /healthz HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
    match exchange(address, request.as_bytes()) {
        Ok(response) if status_code(&response) == Some(403) => Check::pass(
            "internal console guard",
            format!(
                "{address} is listening and rejects /healthz from non-loopback peers (403), \
                 which also confirms the loopback guard is enforced"
            ),
        ),
        Ok(response) => Check::fail(
            "internal console guard",
            format!("{address} returned {}", first_line(&response)),
        ),
        Err(error) => Check::fail("internal console guard", format!("{address}: {error}")),
    }
}

fn check_mode(path: &Path, expected: u32) -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(path)
        .map_err(|error| format!("{}: {error}", path.display()))?
        .permissions()
        .mode()
        & 0o777;
    if mode == expected {
        Ok(format!("{} has mode {mode:04o}", path.display()))
    } else {
        Err(format!(
            "{} has mode {mode:04o}, expected {expected:04o}",
            path.display()
        ))
    }
}
