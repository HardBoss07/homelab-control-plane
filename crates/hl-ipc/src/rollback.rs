//! Digest pinning helpers shared by daemon and CLI rollback paths.

use crate::state::DeploymentRecord;

/// Pins an image reference to a stored digest so a rollback runs the prior image.
///
/// Accepts both `sha256:...` and `repo@sha256:...` digest formats.
#[must_use]
pub fn pinned_image(record: &DeploymentRecord) -> String {
    let Some(digest) = normalize_digest(&record.digest) else {
        return record.image.clone();
    };
    let repository = record.image.split('@').next().unwrap_or(&record.image);
    let repository = match repository.rsplit_once(':') {
        Some((head, tail)) if !tail.contains('/') => head,
        _ => repository,
    };
    format!("{repository}@{digest}")
}

/// Extracts a normalized `sha256:...` digest from `repo@sha256:...` or bare input.
#[must_use]
pub fn normalize_digest(value: &str) -> Option<String> {
    let value = value.trim();
    let digest = value.rsplit('@').next().unwrap_or(value);
    digest.starts_with("sha256:").then(|| digest.to_owned())
}
