//! Offline mocked-transport tests for dynamic official-registry image pinning.

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use hl_inspect::builtin_presets;
use hl_inspect::pinning::{
    CurlTransport, HttpRequest, HttpResponse, ImagePolicy, ImageResolver, ImageTrack,
    RegistryTransport, ResolveError, TransportError, load_resolved_images, parse_candidate,
    resolve_preset, resolved_images_path,
};
use homelab_tests::TestEnv;

#[derive(Debug, Default)]
struct MockTransport {
    responses: BTreeMap<String, Result<HttpResponse, TransportError>>,
}

impl MockTransport {
    fn insert(&mut self, url: &str, response: Result<HttpResponse, TransportError>) {
        self.responses.insert(url.to_owned(), response);
    }
}

impl RegistryTransport for MockTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        match self.responses.get(&request.url) {
            Some(response) => response.clone(),
            None => Err(TransportError::Offline(format!(
                "no mock response for {}",
                request.url
            ))),
        }
    }
}

fn json_response(body: &str) -> HttpResponse {
    HttpResponse {
        status: 200,
        headers: BTreeMap::new(),
        body: body.to_owned(),
    }
}

fn digest(char: char) -> String {
    format!("sha256:{}", char.to_string().repeat(64))
}

#[test]
fn semver_filter_rejects_rolling_prerelease_and_variant_tags() {
    let any = ImageTrack::any();
    for tag in [
        "latest",
        "edge",
        "nightly",
        "dev",
        "main",
        "master",
        "canary",
        "rolling",
        "stable",
        "1.2.3-alpha",
        "1.2.3-beta1",
        "1.2.3-rc2",
        "1.2.3-pre",
        "1.2.3-snapshot",
        "1.2.3-test",
        "1.2.3-ubi9",
        "release",
        "3",
        "1.2.3-alpine",
    ] {
        assert!(
            parse_candidate(tag, &any).is_none(),
            "tag {tag} must be rejected"
        );
    }
    let alpine = ImageTrack::major(3).with_variant("alpine");
    assert!(parse_candidate("3.20.3-alpine", &alpine).is_some());
    assert!(parse_candidate("3.20.3", &alpine).is_none());
    assert!(parse_candidate("4.0.0-alpine", &alpine).is_none());
    assert!(parse_candidate("3.20.3-alpine-rc1", &alpine).is_none());
}

#[test]
fn major_track_selects_latest_stable_and_formats_digest() -> Result<()> {
    let digest = digest('a');
    let body = format!(
        r#"{{"results":[
            {{"name":"latest","digest":"{digest}"}},
            {{"name":"12.0.1","digest":"{digest}"}},
            {{"name":"11.4.2","digest":"{digest}"}},
            {{"name":"11.5.1","digest":"{digest}"}},
            {{"name":"11.6.0-rc1","digest":"{digest}"}},
            {{"name":"11.4.9-fpm","digest":"{digest}"}}
        ]}}"#
    );
    let mut transport = MockTransport::default();
    transport.insert(
        "https://hub.docker.com/v2/repositories/library/mariadb/tags?page_size=100&ordering=last_updated",
        Ok(json_response(&body)),
    );
    let resolver = ImageResolver::new(&transport);
    let resolved = resolver.resolve(&ImagePolicy::new("mariadb", ImageTrack::major(11)))?;
    assert_eq!(resolved.tag, "11.5.1");
    assert_eq!(resolved.digest.as_deref(), Some(digest.as_str()));
    assert_eq!(resolved.reference, format!("mariadb:11.5.1@{digest}"));
    Ok(())
}

#[test]
fn namespaced_hub_and_oci_registries_use_official_endpoints() -> Result<()> {
    let hub_digest = digest('b');
    let hub_body = format!(r#"{{"results":[{{"name":"1.32.0","digest":"{hub_digest}"}}]}}"#);
    let mut transport = MockTransport::default();
    transport.insert(
        "https://hub.docker.com/v2/repositories/vaultwarden/server/tags?page_size=100&ordering=last_updated",
        Ok(json_response(&hub_body)),
    );
    transport.insert(
        "https://ghcr.io/v2/immich-app/immich-server/tags/list",
        Ok(json_response(
            r#"{"name":"immich-app/immich-server","tags":["release","v1.118.0","v1.119.1"]}"#,
        )),
    );
    let manifest_digest = digest('c');
    let mut headers = BTreeMap::new();
    headers.insert("docker-content-digest".to_owned(), manifest_digest.clone());
    transport.insert(
        "https://ghcr.io/v2/immich-app/immich-server/manifests/v1.119.1",
        Ok(HttpResponse {
            status: 200,
            headers,
            body: "{}".to_owned(),
        }),
    );
    transport.insert(
        "https://codeberg.org/v2/forgejo/forgejo/tags/list",
        Ok(json_response(r#"{"tags":["latest","9.0.1"]}"#)),
    );
    let forgejo_digest = digest('d');
    let mut forgejo_headers = BTreeMap::new();
    forgejo_headers.insert("docker-content-digest".to_owned(), forgejo_digest.clone());
    transport.insert(
        "https://codeberg.org/v2/forgejo/forgejo/manifests/9.0.1",
        Ok(HttpResponse {
            status: 200,
            headers: forgejo_headers,
            body: "{}".to_owned(),
        }),
    );
    let resolver = ImageResolver::new(&transport);
    let vaultwarden =
        resolver.resolve(&ImagePolicy::new("vaultwarden/server", ImageTrack::any()))?;
    assert_eq!(
        vaultwarden.reference,
        format!("vaultwarden/server:1.32.0@{hub_digest}")
    );
    let immich = resolver.resolve(&ImagePolicy::new(
        "ghcr.io/immich-app/immich-server",
        ImageTrack::any(),
    ))?;
    assert_eq!(
        immich.reference,
        format!("ghcr.io/immich-app/immich-server:v1.119.1@{manifest_digest}")
    );
    let forgejo = resolver.resolve(&ImagePolicy::new(
        "codeberg.org/forgejo/forgejo",
        ImageTrack::any(),
    ))?;
    assert_eq!(
        forgejo.reference,
        format!("codeberg.org/forgejo/forgejo:9.0.1@{forgejo_digest}")
    );
    Ok(())
}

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
    let _transport = CurlTransport;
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

#[path = "image_pinning/edge_cases.rs"]
mod edge_cases;
#[path = "image_pinning/online.rs"]
mod online;
