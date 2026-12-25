//! Strict allowlist validators for operator-supplied manifest and wizard values.

use std::net::{Ipv4Addr, SocketAddr};

use crate::constants::{
    TAILSCALE_FIRST_OCTET, TAILSCALE_SECOND_OCTET_MAX, TAILSCALE_SECOND_OCTET_MIN,
};
use crate::error::{CoreError, CoreResult};

mod cidr;
mod cron;
mod env_key;
mod restic;
mod restic_root;

pub use cidr::validate_cidr;
pub use cron::validate_cron;
pub use env_key::is_valid_env_key;
pub use restic::validate_restic_repository;
pub use restic_root::{
    ResticRootIssue, check_restic_root, validate_restic_root, validate_restic_root_under,
};

/// Longest DNS name permitted by the RFC.
pub const MAX_HOSTNAME_LEN: usize = 253;
/// Longest DNS label permitted by the RFC.
pub const MAX_LABEL_LEN: usize = 63;
/// Highest port number.
pub const MAX_PORT: u16 = 65_535;
/// Longest route path prefix permitted in an ingress rule.
pub const MAX_PATH_PREFIX_LEN: usize = 256;

/// Validates a stack name that becomes a directory segment.
pub fn validate_stack_name(name: &str) -> CoreResult<()> {
    if name.is_empty() || name.len() > MAX_LABEL_LEN {
        return Err(invalid(format!(
            "stack name must be 1-{MAX_LABEL_LEN} characters"
        )));
    }
    let mut characters = name.chars();
    let valid_first = characters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit());
    if !valid_first
        || !characters.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(invalid(
            "stack name must start with a lowercase ASCII letter or digit and may only contain lowercase ASCII, digits, '_' or '-'",
        ));
    }
    Ok(())
}

/// Validates a Docker network name.
pub fn validate_network_name(name: &str) -> CoreResult<()> {
    if name.is_empty() || name.len() > MAX_HOSTNAME_LEN {
        return Err(invalid(format!(
            "network name must be 1-{MAX_HOSTNAME_LEN} characters"
        )));
    }
    let mut characters = name.chars();
    let valid_first = characters.next().is_some_and(|c| c.is_ascii_alphanumeric());
    if !valid_first
        || !characters.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
    {
        return Err(invalid(
            "network name must start with an ASCII letter or digit and may only contain ASCII letters, digits, '_', '.' or '-'",
        ));
    }
    Ok(())
}

/// Validates a DNS hostname such as `app.example.com`.
pub fn validate_hostname(hostname: &str) -> CoreResult<()> {
    let hostname = hostname.trim();
    if hostname.is_empty() || hostname.len() > MAX_HOSTNAME_LEN {
        return Err(invalid(format!(
            "hostname must be 1-{MAX_HOSTNAME_LEN} characters"
        )));
    }
    if hostname.ends_with('.') {
        return Err(invalid("hostname must not end with a dot"));
    }
    for label in hostname.split('.') {
        if label.is_empty() || label.len() > MAX_LABEL_LEN {
            return Err(invalid(format!(
                "hostname label must be 1-{MAX_LABEL_LEN} characters"
            )));
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err(invalid("hostname labels must not start or end with '-'"));
        }
        if !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(invalid(
                "hostname labels may only contain ASCII letters, digits, or '-'",
            ));
        }
    }
    Ok(())
}

/// Validates an IPv4 address inside the CGNAT range `100.64.0.0/10`.
pub fn validate_cgnat_ip(raw: &str) -> CoreResult<()> {
    let address: Ipv4Addr = raw
        .trim()
        .parse()
        .map_err(|_| invalid("CGNAT address must be an IPv4 literal"))?;
    let octets = address.octets();
    if octets[0] == TAILSCALE_FIRST_OCTET
        && (TAILSCALE_SECOND_OCTET_MIN..=TAILSCALE_SECOND_OCTET_MAX).contains(&octets[1])
    {
        return Ok(());
    }
    Err(invalid("address must be inside 100.64.0.0/10"))
}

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

/// Validates a TCP or UDP port.
pub fn validate_port(port: u16) -> CoreResult<()> {
    if port == 0 {
        return Err(invalid("port must be between 1 and 65535"));
    }
    Ok(())
}

/// Validates a `host:port` socket address with a permitted port.
pub fn validate_socket_addr(raw: &str) -> CoreResult<SocketAddr> {
    let address: SocketAddr = raw
        .trim()
        .parse()
        .map_err(|_| invalid("value must be an IP:port socket address"))?;
    validate_port(address.port())?;
    Ok(address)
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
