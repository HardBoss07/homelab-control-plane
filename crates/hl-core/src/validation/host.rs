//! Stack, network, hostname, CGNAT address, port, and socket validators.

use std::net::{Ipv4Addr, SocketAddr};

use crate::constants::{
    TAILSCALE_FIRST_OCTET, TAILSCALE_SECOND_OCTET_MAX, TAILSCALE_SECOND_OCTET_MIN,
};
use crate::error::{CoreError, CoreResult};

use super::{MAX_HOSTNAME_LEN, MAX_LABEL_LEN};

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

fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::Validation(message.into())
}
