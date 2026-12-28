//! Official registry endpoint mapping and response parsing.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::pinning::reference::{ImageRef, Registry};
use crate::pinning::transport::{HttpRequest, HttpResponse};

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
            let host = image.host.as_deref().unwrap_or(registry_host(image.registry));
            format!("https://{host}/v2/{}/tags/list", image.repository)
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
    let host = image.host.as_deref().unwrap_or(registry_host(image.registry));
    HttpRequest {
        url: format!("https://{host}/v2/{}/manifests/{tag}", image.repository),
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
    response
        .headers
        .get("docker-content-digest")
        .map(|value| value.trim().to_owned())
        .filter(|value| value.starts_with("sha256:"))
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
            digest: tag
                .digest
                .filter(|digest| digest.starts_with("sha256:")),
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

/// Returns a lower-cased header map view for custom transports.
#[must_use]
pub fn normalize_headers(headers: BTreeMap<String, String>) -> BTreeMap<String, String> {
    headers
        .into_iter()
        .map(|(name, value)| (name.to_ascii_lowercase(), value))
        .collect()
}
