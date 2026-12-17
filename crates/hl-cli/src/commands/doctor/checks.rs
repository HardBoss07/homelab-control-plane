//! Read-only host checks reported by `hl-cli doctor`.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

use hl_core::PathLayout;

/// Default loopback readiness probe served by `homelab-d`.
pub fn default_health_addr() -> String {
    format!("127.0.0.1:{}", hl_core::WEB_CONSOLE_PORT)
}
/// Default Docker bridge address the webhook listener binds.
pub const DEFAULT_WEBHOOK_ADDR: &str = "172.17.0.1:8787";
/// Installed daemon binary path checked by activation and doctor.
pub const DAEMON_BINARY: &str = "/usr/local/bin/homelab-d";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const READ_TIMEOUT: Duration = Duration::from_secs(3);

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

/// Checks that `identity.key` is readable and carries mode `0600` where supported.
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

/// Sends one HTTP request bytes and returns the raw response.
pub(crate) fn exchange(address: &str, request: &[u8]) -> Result<String, String> {
    let mut stream = connect(address)?;
    stream
        .set_read_timeout(Some(READ_TIMEOUT))
        .map_err(|error| error.to_string())?;
    stream
        .write_all(request)
        .map_err(|error| error.to_string())?;
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .map_err(|error| error.to_string())?;
    Ok(response)
}

/// Returns the HTTP status line of a raw response.
pub(crate) fn first_line(response: &str) -> String {
    response
        .lines()
        .next()
        .unwrap_or("no response")
        .trim()
        .to_owned()
}

fn connect(address: &str) -> Result<TcpStream, String> {
    let addresses = address
        .to_socket_addrs()
        .map_err(|error| format!("invalid address: {error}"))?;
    let mut last = "no resolved address".to_owned();
    for socket in addresses {
        match TcpStream::connect_timeout(&socket, CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = format!("{socket}: {error}"),
        }
    }
    Err(last)
}

#[cfg(unix)]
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

#[cfg(not(unix))]
fn check_mode(path: &Path, _expected: u32) -> Result<String, String> {
    Ok(format!(
        "{} is readable (mode check unsupported on this platform)",
        path.display()
    ))
}
