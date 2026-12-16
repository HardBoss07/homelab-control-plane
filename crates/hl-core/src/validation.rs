//! Strict allowlist validators for operator-supplied manifest and wizard values.

use std::net::{Ipv4Addr, SocketAddr};

use crate::error::{CoreError, CoreResult};

mod cidr;

pub use cidr::validate_cidr;

/// Longest DNS name permitted by the RFC.
pub const MAX_HOSTNAME_LEN: usize = 253;
/// Longest DNS label permitted by the RFC.
pub const MAX_LABEL_LEN: usize = 63;
/// Highest port number.
pub const MAX_PORT: u16 = 65_535;
const CGNAT_FIRST_OCTET: u8 = 100;
const CGNAT_SECOND_OCTET_MIN: u8 = 64;
const CGNAT_SECOND_OCTET_MAX: u8 = 127;
const CRON_FIELD_COUNT: usize = 5;
const CRON_MINUTE_RANGE: (u32, u32) = (0, 59);
const CRON_HOUR_RANGE: (u32, u32) = (0, 23);
const CRON_DAY_OF_MONTH_RANGE: (u32, u32) = (1, 31);
const CRON_MONTH_RANGE: (u32, u32) = (1, 12);
const CRON_DAY_OF_WEEK_RANGE: (u32, u32) = (0, 6);

/// Validates a stack name that becomes a directory segment.
pub fn validate_stack_name(name: &str) -> CoreResult<()> {
    if name.is_empty() || name.len() > MAX_LABEL_LEN {
        return Err(invalid(format!(
            "stack name must be 1-{MAX_LABEL_LEN} characters"
        )));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(invalid(
            "stack name may only contain lowercase ASCII, digits, '_' or '-'",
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
    if octets[0] == CGNAT_FIRST_OCTET
        && (CGNAT_SECOND_OCTET_MIN..=CGNAT_SECOND_OCTET_MAX).contains(&octets[1])
    {
        return Ok(());
    }
    Err(invalid("address must be inside 100.64.0.0/10"))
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

/// Validates a five-field cron expression with numeric ranges.
pub fn validate_cron(expression: &str) -> CoreResult<()> {
    let fields: Vec<&str> = expression.split_whitespace().collect();
    if fields.len() != CRON_FIELD_COUNT {
        return Err(invalid("cron expression must have exactly five fields"));
    }
    for (field, (min, max)) in fields.iter().zip([
        CRON_MINUTE_RANGE,
        CRON_HOUR_RANGE,
        CRON_DAY_OF_MONTH_RANGE,
        CRON_MONTH_RANGE,
        CRON_DAY_OF_WEEK_RANGE,
    ]) {
        for term in field.split(',') {
            validate_cron_term(term, min, max)?;
        }
    }
    Ok(())
}

fn validate_cron_term(term: &str, min: u32, max: u32) -> CoreResult<()> {
    if term.is_empty() {
        return Err(invalid("cron field contains an empty term"));
    }
    let range = match term.split_once('/') {
        Some((range, step)) => {
            let step: u32 = step
                .parse()
                .map_err(|_| invalid("cron step must be a number"))?;
            if step == 0 {
                return Err(invalid("cron step must be greater than zero"));
            }
            range
        }
        None => term,
    };
    if range == "*" {
        return Ok(());
    }
    let (start, end) = match range.split_once('-') {
        Some((start, end)) => (
            parse_cron_number(start, min, max)?,
            parse_cron_number(end, min, max)?,
        ),
        None => {
            let value = parse_cron_number(range, min, max)?;
            (value, value)
        }
    };
    if start > end {
        return Err(invalid("cron range start must not exceed its end"));
    }
    Ok(())
}

fn parse_cron_number(raw: &str, min: u32, max: u32) -> CoreResult<u32> {
    let value: u32 = raw
        .parse()
        .map_err(|_| invalid("cron value must be a number"))?;
    if !(min..=max).contains(&value) {
        return Err(invalid(format!("cron value must be {min}-{max}")));
    }
    Ok(value)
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
