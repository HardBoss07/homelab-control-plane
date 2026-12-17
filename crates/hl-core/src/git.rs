//! Shared Git revision guards for rollback checkouts.

use crate::error::{CoreError, CoreResult};

/// Validates a revision string supplied for a local-build rollback.
///
/// Trims surrounding whitespace, then rejects empty, flag-like, and
/// whitespace-containing revisions so `git` never receives argument-like
/// values from recorded state.
pub fn validate_revision(revision: &str) -> CoreResult<&str> {
    let trimmed = revision.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Validation(
            "local rollback requires a recorded commit".to_owned(),
        ));
    }
    if trimmed.starts_with('-') || trimmed.chars().any(char::is_whitespace) {
        return Err(CoreError::Validation(format!(
            "recorded commit '{trimmed}' is not a valid git revision"
        )));
    }
    Ok(trimmed)
}

/// Returns true when the value is a full-length Git object id
/// (40 hex characters for SHA-1 or 64 for SHA-256).
#[must_use]
pub fn is_object_id(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}
