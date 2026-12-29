//! Opt-in live registry checks. These tests run only through
//! `cargo xtask ci-online` and never during the offline CI gate.

use anyhow::{Context, Result, ensure};
use hl_inspect::pinning::{CurlTransport, ImagePolicy, ImageResolver, ImageTrack};

#[test]
#[ignore = "live read-only HTTPS check against Docker Hub; run cargo xtask ci-online"]
fn online_docker_hub_resolves_stable_library_image() -> Result<()> {
    let resolver = ImageResolver::new(&CurlTransport);
    let resolved = resolver
        .resolve(&ImagePolicy::new("alpine", ImageTrack::major(3)))
        .context("Docker Hub must resolve a stable alpine 3.x tag")?;
    ensure!(
        resolved.reference.starts_with("alpine:3."),
        "unexpected alpine reference: {}",
        resolved.reference
    );
    ensure!(
        resolved.reference.contains("@sha256:"),
        "Docker Hub resolution must include a digest: {}",
        resolved.reference
    );
    Ok(())
}

#[test]
#[ignore = "live read-only HTTPS check against GHCR; run cargo xtask ci-online"]
fn online_ghcr_exchanges_bearer_token_and_resolves_public_image() -> Result<()> {
    let resolver = ImageResolver::new(&CurlTransport);
    let resolved = resolver
        .resolve(&ImagePolicy::new(
            "ghcr.io/immich-app/immich-server",
            ImageTrack::any(),
        ))
        .context("GHCR must resolve the public immich-server image")?;
    ensure!(
        resolved
            .reference
            .starts_with("ghcr.io/immich-app/immich-server:"),
        "unexpected GHCR reference: {}",
        resolved.reference
    );
    ensure!(
        resolved.reference.contains("@sha256:"),
        "GHCR resolution must include a manifest digest: {}",
        resolved.reference
    );
    Ok(())
}
