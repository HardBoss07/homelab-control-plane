//! Edge-case coverage for image pinning, auth, pagination, and validation.

use std::collections::BTreeMap;
use std::sync::Mutex;

use anyhow::Result;
use hl_inspect::pinning::{
    HttpRequest, HttpResponse, ImagePolicy, ImageRef, ImageResolver, ImageTrack, Registry,
    RegistryTransport, ResolveError, TransportError, highest_candidate, parse_candidate,
    parse_curl_response, parse_manifest_digest, registry::is_valid_sha256_digest,
};

use super::MockTransport;

fn digest(char: char) -> String {
    format!("sha256:{}", char.to_string().repeat(64))
}

fn header(name: &str, value: &str) -> BTreeMap<String, String> {
    let mut headers = BTreeMap::new();
    headers.insert(name.to_owned(), value.to_owned());
    headers
}

#[test]
fn parses_consecutive_redirect_and_final_http_blocks() -> Result<()> {
    let raw = "HTTP/1.1 301 Moved Permanently\r\nLocation: https://ghcr.io/v2/x\r\n\r\nHTTP/2 200\r\nDocker-Content-Digest: SHA256:abc\r\n\r\n{\"body\":\"HTTP/1.1 999 not a header\"}";
    let response = parse_curl_response(raw).map_err(|error| anyhow::anyhow!("{error}"))?;
    assert_eq!(response.status, 200);
    assert_eq!(
        response
            .headers
            .get("docker-content-digest")
            .map(String::as_str),
        Some("SHA256:abc")
    );
    assert!(response.body.contains("HTTP/1.1 999 not a header"));
    Ok(())
}

#[test]
fn follows_docker_hub_and_oci_pagination() -> Result<()> {
    let first = digest('a');
    let second = digest('b');
    let hub_first = format!(
        r#"{{"next":"https://hub.docker.com/v2/repositories/library/demo/tags?page=2","results":[{{"name":"1.0.0","digest":"{first}"}}]}}"#
    );
    let hub_second = format!(r#"{{"results":[{{"name":"1.1.0","digest":"{second}"}}]}}"#);
    let mut transport = MockTransport::default();
    transport.insert(
        "https://hub.docker.com/v2/repositories/library/demo/tags?page_size=100&ordering=last_updated",
        Ok(HttpResponse { status: 200, headers: BTreeMap::new(), body: hub_first }),
    );
    transport.insert(
        "https://hub.docker.com/v2/repositories/library/demo/tags?page=2",
        Ok(HttpResponse {
            status: 200,
            headers: BTreeMap::new(),
            body: hub_second,
        }),
    );
    let resolver = ImageResolver::new(&transport);
    let resolved = resolver.resolve(&ImagePolicy::new("demo", ImageTrack::any()))?;
    assert_eq!(resolved.tag, "1.1.0");
    assert_eq!(resolved.reference, format!("demo:1.1.0@{second}"));
    let mut transport = MockTransport::default();
    transport.insert(
        "https://ghcr.io/v2/demo/app/tags/list?n=1000",
        Ok(HttpResponse {
            status: 200,
            headers: header(
                "Link",
                "<https://ghcr.io/v2/demo/app/tags/list?page=2>; rel=\"next\"",
            ),
            body: r#"{"tags":["1.0.0"]}"#.to_owned(),
        }),
    );
    let oci_digest = digest('c');
    transport.insert(
        "https://ghcr.io/v2/demo/app/tags/list?page=2",
        Ok(HttpResponse {
            status: 200,
            headers: BTreeMap::new(),
            body: r#"{"tags":["1.2.0"]}"#.to_owned(),
        }),
    );
    transport.insert(
        "https://ghcr.io/v2/demo/app/manifests/1.2.0",
        Ok(HttpResponse {
            status: 200,
            headers: header("docker-content-digest", &oci_digest),
            body: "{}".to_owned(),
        }),
    );
    let resolver = ImageResolver::new(&transport);
    let resolved = resolver.resolve(&ImagePolicy::new("ghcr.io/demo/app", ImageTrack::any()))?;
    assert_eq!(resolved.tag, "1.2.0");
    assert_eq!(resolved.digest.as_deref(), Some(oci_digest.as_str()));
    Ok(())
}
#[test]
fn resolves_relative_oci_link_pagination_target() -> Result<()> {
    let mut transport = MockTransport::default();
    transport.insert(
        "https://ghcr.io/v2/demo/app/tags/list?n=1000",
        Ok(HttpResponse {
            status: 200,
            headers: header(
                "Link",
                "</v2/demo/app/tags/list?last=1.0.0&n=100>; rel=\"next\"",
            ),
            body: r#"{"tags":["1.0.0"]}"#.to_owned(),
        }),
    );
    transport.insert(
        "https://ghcr.io/v2/demo/app/tags/list?last=1.0.0&n=100",
        Ok(HttpResponse {
            status: 200,
            headers: BTreeMap::new(),
            body: r#"{"tags":["1.4.0"]}"#.to_owned(),
        }),
    );
    let oci_digest = digest('e');
    transport.insert(
        "https://ghcr.io/v2/demo/app/manifests/1.4.0",
        Ok(HttpResponse {
            status: 200,
            headers: header("docker-content-digest", &oci_digest),
            body: "{}".to_owned(),
        }),
    );
    let resolver = ImageResolver::new(&transport);
    let resolved = resolver.resolve(&ImagePolicy::new("ghcr.io/demo/app", ImageTrack::any()))?;
    assert_eq!(resolved.tag, "1.4.0");
    assert_eq!(resolved.digest.as_deref(), Some(oci_digest.as_str()));
    Ok(())
}
struct AuthMock {
    state: Mutex<u8>,
}
impl RegistryTransport for AuthMock {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        if request.url == "https://ghcr.io/v2/demo/app/tags/list?n=1000" {
            let mut state = self
                .state
                .lock()
                .map_err(|_| TransportError::Failed("lock poisoned".into()))?;
            if *state == 0 {
                *state = 1;
                return Ok(HttpResponse {
                    status: 401,
                    headers: header(
                        "WWW-Authenticate",
                        "Bearer realm=\"https://ghcr.io/token\",service=\"ghcr.io,quoted %2F\",scope=\"repository:demo/app:pull\"",
                    ),
                    body: String::new(),
                });
            }
            if !request.headers.iter().any(|(name, value)| {
                name.eq_ignore_ascii_case("authorization") && value == "Bearer anonymous-token"
            }) {
                return Err(TransportError::Failed("missing bearer token".into()));
            }
            return Ok(HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: r#"{"tags":["1.0.0"]}"#.to_owned(),
            });
        }
        if request.url
            == "https://ghcr.io/token?service=ghcr.io%2Cquoted%20%2F&scope=repository%3Ademo%2Fapp%3Apull"
        {
            return Ok(HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: r#"{"token":"anonymous-token"}"#.to_owned(),
            });
        }
        Err(TransportError::Failed(format!(
            "unexpected url {}",
            request.url
        )))
    }
}
#[test]
fn exchanges_bearer_token_after_oci_401_challenge() -> Result<()> {
    let transport = AuthMock {
        state: Mutex::new(0),
    };
    let resolver = ImageResolver::new(&transport);
    let resolved = resolver.resolve(&ImagePolicy::new("ghcr.io/demo/app", ImageTrack::any()))?;
    assert_eq!(resolved.tag, "1.0.0");
    Ok(())
}
#[test]
fn failed_transport_is_not_reported_as_offline() {
    let mut transport = MockTransport::default();
    transport.insert(
        "https://hub.docker.com/v2/repositories/library/alpine/tags?page_size=100&ordering=last_updated",
        Err(TransportError::Failed("http 500".into())),
    );
    let resolver = ImageResolver::new(&transport);
    let error = resolver.resolve(&ImagePolicy::new("alpine", ImageTrack::major(3)));
    assert!(matches!(error, Err(ResolveError::Failed { .. })));
}
#[test]
fn rejects_invalid_paths_and_accepts_case_insensitive_hosts() -> Result<()> {
    for bad in ["a/../b", "a//b", "/a", "a/"] {
        assert!(ImageRef::parse(bad).is_err(), "{bad} must be rejected");
    }
    let ghcr = ImageRef::parse("GHCR.IO/acme/app:1.0")?;
    assert_eq!(ghcr.registry, Registry::Ghcr);
    assert_eq!(ghcr.repository, "acme/app");
    let docker = ImageRef::parse("Docker.io/library/alpine")?;
    assert_eq!(docker.registry, Registry::DockerHub);
    Ok(())
}
#[test]
fn validates_sha256_digests_strictly() -> Result<()> {
    let valid = digest('a');
    assert!(is_valid_sha256_digest(&valid));
    assert!(!is_valid_sha256_digest("sha256:abc"));
    assert!(!is_valid_sha256_digest(&format!(
        "sha256:{}g",
        "a".repeat(63)
    )));
    let response = HttpResponse {
        status: 200,
        headers: header("docker-content-digest", "sha256:short"),
        body: String::new(),
    };
    assert!(parse_manifest_digest(&response).is_none());
    Ok(())
}
#[test]
fn demotes_build_date_tags_and_filters_dev_prereleases() {
    let track = ImageTrack::any();
    assert!(parse_candidate("1.2.3-dev1", &track).is_none());
    let plain = parse_candidate("1.2.3", &track);
    let dated = parse_candidate("1.2.3.20241028", &track);
    assert!(plain.is_some(), "plain tag must parse");
    assert!(dated.is_some(), "build-date tag must parse");
    if let (Some(plain), Some(dated)) = (plain, dated) {
        let winner = highest_candidate(vec![plain, dated]);
        assert_eq!(
            winner.map(|candidate| candidate.tag).as_deref(),
            Some("1.2.3")
        );
    }
}
