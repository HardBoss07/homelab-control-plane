//! Restic repository target validation.

use std::path::Path;

use crate::error::{CoreError, CoreResult};

/// Restic backends accepted by the control plane.
const BACKENDS: [&str; 8] = ["local", "s3", "b2", "rest", "sftp", "rclone", "gs", "azure"];

/// Reserved host trees managed by the control plane itself. A Restic
/// repository must never write into these directories.
const PROTECTED_PATHS: [&str; 2] = ["/srv/homelab/data", "/srv/homelab/staging"];

/// Validates a Restic repository target: either a supported backend URI such
/// as `s3:s3.us-east-1.amazonaws.com/bucket` or an absolute local filesystem
/// path. Relative paths, `~/`, and the reserved `/srv/homelab/data` and
/// `/srv/homelab/staging` trees are rejected.
pub fn validate_restic_repository(repository: &str) -> CoreResult<()> {
    let value = repository.trim();
    if value.is_empty() {
        return Err(invalid("restic repository must not be empty"));
    }
    if let Some((scheme, _)) = value.split_once(':')
        && !scheme.contains('/')
        && !scheme.contains('\\')
    {
        if !BACKENDS.contains(&scheme.to_ascii_lowercase().as_str()) {
            return Err(invalid(format!(
                "restic repository backend '{scheme}' is not one of local, s3, b2, rest, \
                 sftp, rclone, gs, or azure"
            )));
        }
        return Ok(());
    }
    if !value.starts_with('/') {
        return Err(invalid(
            "restic repository must be a supported backend URI or an absolute local path",
        ));
    }
    let path = Path::new(value);
    if PROTECTED_PATHS.iter().any(|protected| {
        let reserved = Path::new(protected);
        path == reserved || path.starts_with(reserved)
    }) {
        return Err(invalid(
            "restic repository must not live under /srv/homelab/data or /srv/homelab/staging",
        ));
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::Validation(message.into())
}
