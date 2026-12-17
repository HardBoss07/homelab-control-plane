//! Digest normalization and rollback image pinning helpers.

use hl_ipc::{DeploymentRecord, TriggerSource, normalize_digest, pinned_image};

fn record(image: &str, digest: &str) -> DeploymentRecord {
    DeploymentRecord {
        image: image.to_owned(),
        digest: digest.to_owned(),
        timestamp: 42,
        trigger: TriggerSource::Rollback,
    }
}

#[test]
fn normalize_digest_accepts_bare_and_repository_forms() {
    assert_eq!(
        normalize_digest("sha256:abc123").as_deref(),
        Some("sha256:abc123")
    );
    assert_eq!(
        normalize_digest("ghcr.io/example/web-app@sha256:def456").as_deref(),
        Some("sha256:def456")
    );
    assert_eq!(
        normalize_digest("  sha256:trimmed  ").as_deref(),
        Some("sha256:trimmed")
    );
}

#[test]
fn normalize_digest_rejects_non_sha256_inputs() {
    assert_eq!(normalize_digest("md5:abc123"), None);
    assert_eq!(normalize_digest("ghcr.io/example/web-app@sha512:abc"), None);
    assert_eq!(normalize_digest(""), None);
}

#[test]
fn pinned_image_rewrites_tagged_image_to_digest_reference() {
    let pinned = pinned_image(&record("ghcr.io/example/web-app:latest", "sha256:abc"));
    assert_eq!(pinned, "ghcr.io/example/web-app@sha256:abc");
}

#[test]
fn pinned_image_preserves_registry_port_in_repository() {
    let pinned = pinned_image(&record("localhost:5000/app:v1", "sha256:abc"));
    assert_eq!(pinned, "localhost:5000/app@sha256:abc");
}

#[test]
fn pinned_image_replaces_existing_digest_suffix() {
    let pinned = pinned_image(&record("ghcr.io/example/web-app@sha256:old", "sha256:new"));
    assert_eq!(pinned, "ghcr.io/example/web-app@sha256:new");
}

#[test]
fn pinned_image_falls_back_to_original_image_for_invalid_digest() {
    let original = record("ghcr.io/example/web-app:latest", "md5:abc");
    assert_eq!(pinned_image(&original), "ghcr.io/example/web-app:latest");
}
