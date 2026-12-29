//! Official registry endpoint mapping and response parsing.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::pinning::reference::{ImageRef, Registry};
use crate::pinning::transport::{HttpRequest, HttpResponse};

mod auth;
pub(crate) use auth::{parse_bearer_challenge, parse_token_response, token_request};

/// One tag entry returned by a registry tag API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagEntry {
    pub name: String,
    pub digest: Option<String>,
}

/// Parsing failures for registry responses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryResponseError {
    InvalidResponse(String),
    HttpStatus(u16),
}

/// Builds the official tag-list request for a registry family.
#[must_use]
pub fn tags_request(image: &ImageRef) -> HttpRequest {
    let url = match image.registry {
        Registry::DockerHub => format!(
            "https://hub.docker.com/v2/repositories/{}/tags?page_size=100&ordering=last_updated",
            image.api_path
        ),
        Registry::Ghcr | Registry::Codeberg | Registry::Quay => {
            let host = image
                .host
                .as_deref()
                .unwrap_or(registry_host(image.registry));
            format!("https://{host}/v2/{}/tags/list?n=1000", image.repository)
        }
        Registry::Unsupported => String::new(),
    };
    HttpRequest {
        url,
        headers: vec![("Accept".to_owned(), "application/json".to_owned())],
    }
}

/// Builds the official OCI v2 manifest request used to read the digest header.
#[must_use]
pub fn manifest_request(image: &ImageRef, tag: &str) -> HttpRequest {
    let host = image
        .host
        .as_deref()
        .unwrap_or(registry_host(image.registry));
    HttpRequest {
        url: format!("https://{host}/v2/{}/manifests/{tag}", image.api_path),
        headers: vec![(
            "Accept".to_owned(),
            "application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.docker.distribution.manifest.v2+json".to_owned(),
        )],
    }
}

/// Parses a tag-list response for the requested registry family.
pub fn parse_tags(
    image: &ImageRef,
    response: &HttpResponse,
) -> Result<Vec<TagEntry>, RegistryResponseError> {
    if response.status == 429 {
        return Err(RegistryResponseError::HttpStatus(429));
    }
    if response.status < 200 || response.status >= 300 {
        return Err(RegistryResponseError::HttpStatus(response.status));
    }
    match image.registry {
        Registry::DockerHub => parse_hub_tags(&response.body),
        Registry::Ghcr | Registry::Codeberg | Registry::Quay => parse_oci_tags(&response.body),
        Registry::Unsupported => Err(RegistryResponseError::InvalidResponse(
            "unsupported registry".into(),
        )),
    }
}

/// Extracts a `sha256:` digest from response headers when present.
#[must_use]
pub fn parse_manifest_digest(response: &HttpResponse) -> Option<String> {
    if response.status < 200 || response.status >= 300 {
        return None;
    }
    header_value(response, "docker-content-digest")
        .map(|value| value.trim().to_owned())
        .filter(|value| is_valid_sha256_digest(value))
}

/// Returns the next tag-list page URL from a response, when present.
#[must_use]
pub(crate) fn next_page_url(image: &ImageRef, response: &HttpResponse) -> Option<String> {
    if response.status < 200 || response.status >= 300 {
        return None;
    }
    match image.registry {
        Registry::DockerHub => {
            let parsed: HubTags = serde_json::from_str(&response.body).ok()?;
            parsed
                .next
                .map(|next| next.trim().to_owned())
                .filter(|next| !next.is_empty())
        }
        Registry::Ghcr | Registry::Codeberg | Registry::Quay => header_value(response, "link")
            .and_then(parse_link_next)
            .map(|link| resolve_link(image, link)),
        Registry::Unsupported => None,
    }
}

fn resolve_link(image: &ImageRef, link: &str) -> String {
    if link.starts_with("http://") || link.starts_with("https://") {
        return link.to_owned();
    }
    if link.starts_with("//") {
        return format!("https:{link}");
    }
    let host = image
        .host
        .as_deref()
        .unwrap_or(registry_host(image.registry));
    if link.starts_with('/') {
        format!("https://{host}{link}")
    } else {
        format!("https://{host}/{link}")
    }
}

pub(crate) fn header_value_for_auth<'a>(response: &'a HttpResponse, name: &str) -> Option<&'a str> {
    header_value(response, name)
}

fn header_value<'a>(response: &'a HttpResponse, name: &str) -> Option<&'a str> {
    response
        .headers
        .iter()
        .find(|(header, _)| header.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn parse_link_next(header: &str) -> Option<&str> {
    for part in header.split(',') {
        let mut segments = part.split(';');
        let Some(target) = segments.next() else {
            continue;
        };
        let target = target.trim();
        let Some(url) = target
            .strip_prefix('<')
            .and_then(|rest| rest.strip_suffix('>'))
        else {
            continue;
        };
        let is_next = segments.any(|segment| {
            let segment = segment.trim();
            segment == "rel=\"next\"" || segment == "rel=next"
        });
        if is_next {
            return Some(url);
        }
    }
    None
}

fn registry_host(registry: Registry) -> &'static str {
    match registry {
        Registry::DockerHub => "registry-1.docker.io",
        Registry::Ghcr => "ghcr.io",
        Registry::Codeberg => "codeberg.org",
        Registry::Quay => "quay.io",
        Registry::Unsupported => "",
    }
}

#[derive(Debug, Deserialize)]
struct HubTags {
    #[serde(default)]
    results: Vec<HubTag>,
    #[serde(default)]
    next: Option<String>,
}

#[derive(Debug, Deserialize)]
struct HubTag {
    name: String,
    #[serde(default)]
    digest: Option<String>,
}

fn parse_hub_tags(body: &str) -> Result<Vec<TagEntry>, RegistryResponseError> {
    let parsed: HubTags = serde_json::from_str(body)
        .map_err(|error| RegistryResponseError::InvalidResponse(error.to_string()))?;
    Ok(parsed
        .results
        .into_iter()
        .map(|tag| TagEntry {
            name: tag.name,
            digest: tag.digest.filter(|digest| is_valid_sha256_digest(digest)),
        })
        .collect())
}

#[derive(Debug, Deserialize)]
struct OciTags {
    #[serde(default)]
    tags: Option<Vec<String>>,
}

fn parse_oci_tags(body: &str) -> Result<Vec<TagEntry>, RegistryResponseError> {
    let parsed: OciTags = serde_json::from_str(body)
        .map_err(|error| RegistryResponseError::InvalidResponse(error.to_string()))?;
    Ok(parsed
        .tags
        .unwrap_or_default()
        .into_iter()
        .map(|name| TagEntry { name, digest: None })
        .collect())
}

/// Returns true when a digest is `sha256:` followed by exactly 64 hex digits.
#[must_use]
pub fn is_valid_sha256_digest(value: &str) -> bool {
    let Some(hex) = value.strip_prefix("sha256:") else {
        return false;
    };
    hex.len() == 64 && hex.chars().all(|character| character.is_ascii_hexdigit())
}

/// Returns a lower-cased header map view for custom transports.
#[must_use]
pub fn normalize_headers(headers: BTreeMap<String, String>) -> BTreeMap<String, String> {
    headers
        .into_iter()
        .map(|(name, value)| (name.to_ascii_lowercase(), value))
        .collect()
}
