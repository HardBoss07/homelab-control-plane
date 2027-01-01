//! Offline fallback, transport reuse, cache, and pagination cap tests.

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use hl_inspect::builtin_presets;
use hl_inspect::pinning::{
    CurlTransport, HttpRequest, HttpResponse, ImagePolicy, ImageResolver, ImageTrack,
    RegistryTransport, ResolveError, TransportError, load_resolved_images, resolve_preset,
    resolved_images_path,
};
use homelab_tests::TestEnv;

use super::{MockTransport, digest, json_response};

#[test]
fn offline_and_rate_limited_responses_return_explicit_errors() {
    let mut transport = MockTransport::default();
    let url = "https://hub.docker.com/v2/repositories/library/alpine/tags?page_size=100&ordering=last_updated";
    transport.insert(url, Err(TransportError::Offline("network down".into())));
    let resolver = ImageResolver::new(&transport);
    let offline = resolver.resolve(&ImagePolicy::new("alpine", ImageTrack::major(3)));
    assert!(
        matches!(
            &offline,
            Err(ResolveError::Offline { detail, .. }) if detail.contains("network down")
        ),
        "expected offline error, got {offline:?}"
    );
    transport.insert(
        url,
        Ok(HttpResponse {
            status: 429,
            headers: BTreeMap::new(),
            body: String::new(),
        }),
    );
    let resolver = ImageResolver::new(&transport);
    let limited = resolver.resolve(&ImagePolicy::new("alpine", ImageTrack::major(3)));
    assert!(matches!(limited, Err(ResolveError::RateLimited { .. })));
}

#[test]
fn preset_resolution_warns_offline_and_uses_policy_hint_only() -> Result<()> {
    let presets = builtin_presets();
    for preset in &presets {
        assert!(
            !preset.image.contains(":latest"),
            "preset {} must not hardcode :latest",
            preset.name
        );
    }
    let nextcloud = presets
        .iter()
        .find(|preset| preset.name == "nextcloud")
        .ok_or_else(|| anyhow::anyhow!("nextcloud preset missing"))?;
    let transport = MockTransport::default();
    let resolution = resolve_preset(nextcloud, &transport);
    assert!(!resolution.warnings.is_empty());
    assert_eq!(
        resolution.images.get("nextcloud").map(String::as_str),
        Some("nextcloud")
    );
    assert_eq!(
        resolution.images.get("nextcloud_db").map(String::as_str),
        Some("mariadb:11")
    );
    if preset_has_digest(&resolution) {
        bail!("offline fallback must not fabricate digests");
    }
    Ok(())
}

fn preset_has_digest(resolution: &hl_inspect::pinning::PresetResolution) -> bool {
    resolution
        .images
        .values()
        .any(|reference| reference.contains("@sha256:"))
}

#[test]
fn curl_transport_is_reusable_without_network_calls() {
    let transport = CurlTransport;
    let request = HttpRequest {
        url: "https://".to_owned(),
        headers: Vec::new(),
    };
    let first = transport.send(&request);
    let second = transport.send(&request);
    assert!(
        matches!(&first, Err(TransportError::Offline(detail)) if !detail.is_empty()),
        "expected deterministic offline rejection, got {first:?}"
    );
    assert_eq!(
        first, second,
        "repeated calls must return the same offline error"
    );
    let default_transport = CurlTransport;
    assert_eq!(
        default_transport.send(&request),
        first,
        "default transport must preserve the same offline behavior"
    );
}

#[test]
fn corrupt_resolved_images_cache_returns_error() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    assert!(
        load_resolved_images(layout, "missing")?.is_empty(),
        "absent cache must load as an empty map"
    );
    let path = resolved_images_path(layout, "broken");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, "not = [valid toml")?;
    assert!(
        load_resolved_images(layout, "broken").is_err(),
        "corrupt cache must surface an error"
    );
    Ok(())
}

#[test]
fn pagination_cap_stops_before_deep_pages_and_reports_truncation() -> Result<()> {
    let base = "https://hub.docker.com/v2/repositories/library/demo/tags?page_size=100&ordering=last_updated";
    let page_url = |page: usize| {
        if page == 1 {
            base.to_owned()
        } else {
            format!("{base}&page={page}")
        }
    };
    let mut transport = MockTransport::default();
    for (page, tag, ch) in [(1, "1.0.0", 'a'), (2, "1.2.0", 'b'), (3, "1.3.0", 'c')] {
        let value = digest(ch);
        let next = page_url(page + 1);
        let body =
            format!(r#"{{"next":"{next}","results":[{{"name":"{tag}","digest":"{value}"}}]}}"#);
        transport.insert(&page_url(page), Ok(json_response(&body)));
    }
    let resolver = ImageResolver::new(&transport);
    let resolved = resolver.resolve(&ImagePolicy::new("demo", ImageTrack::any()))?;
    assert_eq!(resolved.tag, "1.3.0");

    let mut empty = MockTransport::default();
    for page in 1..=3 {
        let next = page_url(page + 1);
        let tag = if page == 3 { "latest" } else { "dev" };
        let body = format!(r#"{{"next":"{next}","results":[{{"name":"{tag}"}}]}}"#);
        empty.insert(&page_url(page), Ok(json_response(&body)));
    }
    let error = ImageResolver::new(&empty)
        .resolve(&ImagePolicy::new("demo", ImageTrack::major(9)))
        .err();
    assert!(matches!(
        error,
        Some(ResolveError::NoMatchingTag { ref reason, .. }) if reason.contains("tag pages")
    ));
    Ok(())
}
