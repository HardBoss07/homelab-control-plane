//! Dynamic stable image resolver backed by an injectable registry transport.

use thiserror::Error;

use crate::pinning::policy::{ImagePolicy, TagCandidate, highest_candidate, parse_candidate};
use crate::pinning::reference::{ImageRef, Registry};
use crate::pinning::registry::{
    RegistryResponseError, header_value_for_auth, manifest_request, next_page_url,
    parse_bearer_challenge, parse_manifest_digest, parse_tags, parse_token_response, tags_request,
    token_request,
};
use crate::pinning::transport::{HttpRequest, HttpResponse, RegistryTransport, TransportError};

/// Maximum number of tag-list pages followed for one resolution.
const MAX_TAG_PAGES: usize = 3;

/// Explicit resolution failure surfaced to callers.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ResolveError {
    #[error("invalid image reference: {0}")]
    InvalidReference(String),
    #[error("registry is unsupported for dynamic pinning: {0}")]
    UnsupportedRegistry(String),
    #[error("no stable tag matches track policy for {repository}: {reason}")]
    NoMatchingTag { repository: String, reason: String },
    #[error("registry is offline or unreachable for {url}: {detail}")]
    Offline { url: String, detail: String },
    #[error("registry request failed for {url}: {detail}")]
    Failed { url: String, detail: String },
    #[error("registry rate limited the request for {url}")]
    RateLimited { url: String },
    #[error("registry returned HTTP {status} for {url}")]
    Http { url: String, status: u16 },
    #[error("registry returned an invalid response for {url}: {detail}")]
    InvalidResponse { url: String, detail: String },
}

/// A resolved image reference with its selected tag and optional digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedImage {
    /// Full `repository:tag@sha256:<digest>` reference when available.
    pub reference: String,
    pub tag: String,
    pub digest: Option<String>,
}

/// Resolves preset image policies against official registries.
#[derive(Debug)]
pub struct ImageResolver<'a, T: RegistryTransport> {
    transport: &'a T,
}

impl<'a, T: RegistryTransport> ImageResolver<'a, T> {
    /// Creates a resolver using the supplied transport.
    #[must_use]
    pub fn new(transport: &'a T) -> Self {
        Self { transport }
    }

    /// Resolves one repository and track policy to a stable pinned reference.
    pub fn resolve(&self, policy: &ImagePolicy) -> Result<ResolvedImage, ResolveError> {
        let image = ImageRef::parse(&policy.repository)
            .map_err(|error| ResolveError::InvalidReference(error.to_string()))?;
        if image.registry == Registry::Unsupported {
            return Err(ResolveError::UnsupportedRegistry(policy.repository.clone()));
        }
        let mut client = RegistryClient {
            transport: self.transport,
            token: None,
        };
        let (entries, truncated) = self.fetch_entries(&mut client, &image)?;
        let candidates: Vec<TagCandidate> = entries
            .iter()
            .filter_map(|entry| parse_candidate(&entry.name, &policy.track))
            .collect();
        let chosen = highest_candidate(candidates).ok_or_else(|| ResolveError::NoMatchingTag {
            repository: policy.repository.clone(),
            reason: if truncated {
                format!("no stable tag matched within the first {MAX_TAG_PAGES} tag pages")
            } else {
                "all returned tags were rolling, pre-release, variant-mismatched, or off-track"
                    .into()
            },
        })?;
        let mut digest = entries
            .iter()
            .find(|entry| entry.name == chosen.tag)
            .and_then(|entry| entry.digest.clone());
        if digest.is_none()
            && let Ok(found) = self.manifest_digest(&mut client, &image, &chosen.tag)
        {
            digest = found;
        }
        let reference = image.pinned(&chosen.tag, digest.as_deref());
        Ok(ResolvedImage {
            reference,
            tag: chosen.tag,
            digest,
        })
    }

    fn fetch_entries(
        &self,
        client: &mut RegistryClient<'_, T>,
        image: &ImageRef,
    ) -> Result<(Vec<crate::pinning::registry::TagEntry>, bool), ResolveError> {
        let mut request = tags_request(image);
        let mut entries = Vec::new();
        let mut truncated = false;
        for page_index in 0..MAX_TAG_PAGES {
            let request_url = request.url.clone();
            let response = client.send(&request)?;
            let page = parse_tags(image, &response)
                .map_err(|error| map_registry_error(&request_url, error))?;
            entries.extend(page);
            let Some(next) = next_page_url(image, &response) else {
                truncated = false;
                break;
            };
            truncated = page_index + 1 == MAX_TAG_PAGES;
            request = HttpRequest {
                url: next,
                headers: request.headers,
            };
        }
        Ok((entries, truncated))
    }

    fn manifest_digest(
        &self,
        client: &mut RegistryClient<'_, T>,
        image: &ImageRef,
        tag: &str,
    ) -> Result<Option<String>, ResolveError> {
        let request = manifest_request(image, tag);
        let response = client.send(&request)?;
        if response.status == 429 {
            return Err(ResolveError::RateLimited { url: request.url });
        }
        if response.status < 200 || response.status >= 300 {
            return Err(ResolveError::Http {
                url: request.url,
                status: response.status,
            });
        }
        Ok(parse_manifest_digest(&response))
    }
}

struct RegistryClient<'a, T: RegistryTransport> {
    transport: &'a T,
    token: Option<String>,
}

impl<T: RegistryTransport> RegistryClient<'_, T> {
    fn raw_send(&self, request: &HttpRequest) -> Result<HttpResponse, ResolveError> {
        self.transport.send(request).map_err(|error| match error {
            TransportError::Offline(detail) => ResolveError::Offline {
                url: request.url.clone(),
                detail,
            },
            TransportError::Failed(detail) => ResolveError::Failed {
                url: request.url.clone(),
                detail,
            },
        })
    }

    fn send(&mut self, request: &HttpRequest) -> Result<HttpResponse, ResolveError> {
        let mut authorized = request.clone();
        if let Some(token) = &self.token {
            set_bearer(&mut authorized, token);
        }
        let response = self.raw_send(&authorized)?;
        if response.status != 401 {
            return Ok(response);
        }
        let challenge =
            header_value_for_auth(&response, "www-authenticate").and_then(parse_bearer_challenge);
        let Some(challenge) = challenge else {
            return Ok(response);
        };
        let token_request = token_request(&challenge);
        let token_response = self.raw_send(&token_request)?;
        if token_response.status < 200 || token_response.status >= 300 {
            return Err(ResolveError::Http {
                url: token_request.url,
                status: token_response.status,
            });
        }
        let Some(token) = parse_token_response(&token_response.body) else {
            return Err(ResolveError::InvalidResponse {
                url: token_request.url,
                detail: "token response does not contain a bearer token".into(),
            });
        };
        set_bearer(&mut authorized, &token);
        self.token = Some(token);
        self.raw_send(&authorized)
    }
}

fn set_bearer(request: &mut HttpRequest, token: &str) {
    request
        .headers
        .retain(|(name, _)| !name.eq_ignore_ascii_case("authorization"));
    request
        .headers
        .push(("Authorization".to_owned(), format!("Bearer {token}")));
}

fn map_registry_error(url: &str, error: RegistryResponseError) -> ResolveError {
    match error {
        RegistryResponseError::HttpStatus(429) => ResolveError::RateLimited {
            url: url.to_owned(),
        },
        RegistryResponseError::HttpStatus(status) => ResolveError::Http {
            url: url.to_owned(),
            status,
        },
        RegistryResponseError::InvalidResponse(detail) => ResolveError::InvalidResponse {
            url: url.to_owned(),
            detail,
        },
    }
}
