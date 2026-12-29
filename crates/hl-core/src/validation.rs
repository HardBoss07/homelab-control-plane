//! Strict allowlist validators for operator-supplied manifest and wizard values.

use crate::error::{CoreError, CoreResult};

mod cidr;
mod cron;
mod env_key;
mod host;
mod ports;
mod restic;
mod restic_root;

pub use cidr::validate_cidr;
pub use cron::validate_cron;
pub use env_key::is_valid_env_key;
pub use host::{
    validate_cgnat_ip, validate_hostname, validate_network_name, validate_port,
    validate_socket_addr, validate_stack_name,
};
pub use ports::{PortClaim, PortScope, validate_port_claims};
pub use restic::validate_restic_repository;
pub use restic_root::{ResticRootIssue, validate_restic_root, validate_restic_root_under};

/// Longest DNS name permitted by the RFC.
pub const MAX_HOSTNAME_LEN: usize = 253;
/// Longest DNS label permitted by the RFC.
pub const MAX_LABEL_LEN: usize = 63;
/// Highest port number.
pub const MAX_PORT: u16 = 65_535;
/// Longest route path prefix permitted in an ingress rule.
pub const MAX_PATH_PREFIX_LEN: usize = 256;

/// Validates a route path prefix before it is embedded in an ingress rule.
///
/// Accepts a leading `/` followed by segments of ASCII letters, digits, `-`,
/// `_`, or `.`. Backticks, parentheses, quotes, and whitespace are rejected so
/// the prefix cannot corrupt or inject rule syntax. An empty prefix is treated
/// as absent and accepted.
pub fn validate_path_prefix(prefix: &str) -> CoreResult<()> {
    let prefix = prefix.trim();
    if prefix.is_empty() {
        return Ok(());
    }
    if prefix.len() > MAX_PATH_PREFIX_LEN {
        return Err(invalid(format!(
            "path prefix must be at most {MAX_PATH_PREFIX_LEN} characters"
        )));
    }
    if !prefix.starts_with('/') {
        return Err(invalid("path prefix must start with '/'"));
    }
    let mut segments = prefix.split('/');
    segments.next();
    for segment in segments {
        if segment.is_empty() || segment == ".." {
            return Err(invalid(
                "path prefix must not contain empty or parent segments",
            ));
        }
        if !segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        {
            return Err(invalid(
                "path prefix segments may only contain ASCII letters, digits, '-', '_' or '.'",
            ));
        }
    }
    Ok(())
}

/// Validates an ASCII email address.
pub fn validate_email(email: &str) -> CoreResult<()> {
    let email = email.trim();
    if email.len() > MAX_HOSTNAME_LEN {
        return Err(invalid("email address is too long"));
    }
    let Some((local, domain)) = email.split_once('@') else {
        return Err(invalid("email address must contain one '@'"));
    };
    if local.is_empty() || domain.contains('@') {
        return Err(invalid("email address must contain one '@'"));
    }
    if local.starts_with('.') || local.ends_with('.') || local.contains("..") {
        return Err(invalid("email local part has misplaced dots"));
    }
    if !local
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "._%+-".contains(c))
    {
        return Err(invalid("email local part contains a disallowed character"));
    }
    validate_hostname(domain).map_err(|_| invalid("email domain is not a valid hostname"))
}

/// Validates a Git `https://` clone URL.
pub fn validate_git_https_url(url: &str) -> CoreResult<()> {
    let url = url.trim();
    let Some(rest) = url.strip_prefix("https://") else {
        return Err(invalid("repository URL must use https://"));
    };
    if rest.contains(char::is_whitespace) || rest.contains('@') {
        return Err(invalid(
            "repository URL must not embed credentials or whitespace",
        ));
    }
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    validate_hostname(host).map_err(|_| invalid("repository URL host is invalid"))?;
    if let Some(port) = port {
        let port: u16 = port
            .parse()
            .map_err(|_| invalid("repository URL port is invalid"))?;
        validate_port(port)?;
    }
    if path.is_empty() {
        return Err(invalid("repository URL must include a path"));
    }
    Ok(())
}

/// Validates a host or container volume path without traversal segments.
pub fn validate_volume_path(path: &str) -> CoreResult<()> {
    let path = path.trim();
    if path.is_empty() {
        return Err(invalid("volume path cannot be empty"));
    }
    if path.contains('\0') {
        return Err(invalid("volume path cannot contain NUL bytes"));
    }
    if path
        .split(['/', '\\'])
        .any(|segment| segment == ".." || segment == "~")
    {
        return Err(invalid(
            "volume path cannot contain parent or home segments",
        ));
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::Validation(message.into())
}
