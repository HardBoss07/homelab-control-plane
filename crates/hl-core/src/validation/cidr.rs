//! IPv4 and IPv6 CIDR validation.

use std::net::{Ipv4Addr, Ipv6Addr};

use crate::error::{CoreError, CoreResult};

/// Validates an IPv4 or IPv6 CIDR such as `172.16.0.0/12`.
pub fn validate_cidr(raw: &str) -> CoreResult<()> {
    let raw = raw.trim();
    let (address, prefix) = raw
        .split_once('/')
        .ok_or_else(|| invalid("CIDR must use the address/prefix form"))?;
    let prefix: u8 = prefix
        .parse()
        .map_err(|_| invalid("CIDR prefix must be a number"))?;
    let max_prefix = if address.parse::<Ipv4Addr>().is_ok() {
        32
    } else if address.parse::<Ipv6Addr>().is_ok() {
        128
    } else {
        return Err(invalid("CIDR address must be an IPv4 or IPv6 literal"));
    };
    if prefix > max_prefix {
        return Err(invalid(format!("CIDR prefix must be 0-{max_prefix}")));
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::Validation(message.into())
}
