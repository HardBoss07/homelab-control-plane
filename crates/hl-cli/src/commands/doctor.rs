//! `hl-cli doctor`: read-only host, secret, and endpoint readiness checks.

pub mod checks;
pub mod host;
mod probe;
pub mod webhook_test;

use anyhow::{Result, bail};
use hl_core::PathLayout;
use hl_core::terminal_config::{Role, paint, stdout_color_enabled};

use self::checks::Check;

/// Addresses and optional self-test selection for one doctor run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorOptions {
    pub health_addr: String,
    pub internal_addr: String,
    pub webhook_addr: String,
    pub webhook_test: bool,
}

impl Default for DoctorOptions {
    fn default() -> Self {
        Self {
            health_addr: checks::default_health_addr(),
            internal_addr: checks::default_internal_addr(),
            webhook_addr: checks::DEFAULT_WEBHOOK_ADDR.to_owned(),
            webhook_test: false,
        }
    }
}

/// Runs every check, prints the report, and fails when any check fails.
pub fn run(layout: &PathLayout, options: &DoctorOptions) -> Result<()> {
    let report = collect_checks(layout, options);
    let color = stdout_color_enabled(false);
    for check in &report {
        let badge = paint(
            status_role(check.status),
            &format!("[{}]", check.status.label()),
            color,
        );
        println!("{badge} {}: {}", check.name, check.detail);
    }
    if report
        .iter()
        .any(|check| check.status == checks::CheckStatus::Fail)
    {
        bail!("doctor found one or more failing checks");
    }
    let warnings = report
        .iter()
        .filter(|check| check.status == checks::CheckStatus::Warn)
        .count();
    if warnings > 0 {
        println!(
            "{}",
            paint(
                Role::Warn,
                &format!("doctor: completed with {warnings} warning(s)"),
                color
            )
        );
    } else {
        println!("{}", paint(Role::Ok, "doctor: all checks passed", color));
    }
    Ok(())
}

/// Maps a check outcome onto its shared semantic color role.
fn status_role(status: checks::CheckStatus) -> Role {
    match status {
        checks::CheckStatus::Pass => Role::Ok,
        checks::CheckStatus::Warn => Role::Warn,
        checks::CheckStatus::Fail => Role::Fail,
        checks::CheckStatus::Skip => Role::Muted,
    }
}

/// Collects the full ordered check list.
#[must_use]
pub fn collect_checks(layout: &PathLayout, options: &DoctorOptions) -> Vec<Check> {
    vec![
        checks::check_root(layout),
        checks::check_daemon_binary(std::path::Path::new(checks::DAEMON_BINARY)),
        checks::check_identity(layout),
        checks::check_vault(layout),
        host::check_quic_buffers(),
        host::check_service_account_uid(),
        host::check_service_account_gid(),
        host::check_dns_resolution(layout),
        checks::check_health(&options.health_addr),
        checks::check_internal_health(&options.internal_addr),
        checks::check_webhook_reachable(&options.webhook_addr),
        webhook_self_test(layout, options),
    ]
}

fn webhook_self_test(layout: &PathLayout, options: &DoctorOptions) -> Check {
    if !options.webhook_test {
        return Check {
            name: "webhook self-test",
            status: checks::CheckStatus::Skip,
            detail: "run with --webhook-test to send a signed ping".to_owned(),
        };
    }
    let secret = hl_secrets::with_admin_secret(layout, webhook_test::SECRET_KEY, |value| {
        Ok::<_, hl_secrets::SecretsError>(value.clone())
    });
    let secret = match secret {
        Ok(secret) => secret,
        Err(error) => {
            return Check {
                name: "webhook self-test",
                status: checks::CheckStatus::Fail,
                detail: format!(
                    "cannot read {key}: {error}. Generate it with `sudo hl-cli secret set` \
                     (scope admin, key {key})",
                    key = webhook_test::SECRET_KEY
                ),
            };
        }
    };
    match webhook_test::send(&options.webhook_addr, secret.as_bytes()) {
        Ok(detail) => Check {
            name: "webhook self-test",
            status: checks::CheckStatus::Pass,
            detail,
        },
        Err(detail) => Check {
            name: "webhook self-test",
            status: checks::CheckStatus::Fail,
            detail,
        },
    }
}
