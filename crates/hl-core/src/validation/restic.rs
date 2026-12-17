//! Restic repository target validation.

use crate::error::{CoreError, CoreResult};

/// Restic backends accepted by the control plane.
const BACKENDS: [&str; 8] = ["local", "s3", "b2", "rest", "sftp", "rclone", "gs", "azure"];

/// Validates a Restic repository target: either a supported backend URI such
/// as `s3:s3.us-east-1.amazonaws.com/bucket` or a local filesystem path
/// starting with `/`, `./`, `../`, or `~/`.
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
    if value.starts_with('/')
        || value.starts_with("./")
        || value.starts_with("../")
        || value.starts_with("~/")
    {
        return Ok(());
    }
    Err(invalid(
        "restic repository must be a supported backend URI or a local path",
    ))
}

fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::Validation(message.into())
}
