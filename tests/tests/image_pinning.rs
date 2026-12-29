//! Offline mocked-transport tests for dynamic official-registry image pinning.

use std::collections::BTreeMap;

use anyhow::Result;
use hl_inspect::pinning::{
    HttpRequest, HttpResponse, ImagePolicy, ImageResolver, ImageTrack, RegistryTransport,
    TransportError, parse_candidate,
};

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
        "https://ghcr.io/v2/immich-app/immich-server/tags/list?n=1000",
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
        "https://codeberg.org/v2/forgejo/forgejo/tags/list?n=1000",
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

#[path = "image_pinning/edge_cases.rs"]
mod edge_cases;
#[path = "image_pinning/fallback.rs"]
mod fallback;
#[path = "image_pinning/online.rs"]
mod online;
