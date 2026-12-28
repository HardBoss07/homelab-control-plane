//! Docker image reference parsing for the stable pinning resolver.

use crate::error::{InspectError, InspectResult};

/// Registry endpoint family behind an image reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Registry {
    DockerHub,
    Ghcr,
    Codeberg,
    Quay,
    /// A registry host the resolver cannot query; pinning is skipped.
    Unsupported,
}

/// A parsed Docker image reference split into queryable parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRef {
    /// Reference exactly as supplied, trimmed.
    pub original: String,
    pub registry: Registry,
    /// Registry host when the reference names one explicitly.
    pub host: Option<String>,
    /// Repository path as users write it, without the Hub `library/` prefix.
    pub repository: String,
    /// Repository path as the registry API expects it.
    pub api_path: String,
    pub tag: Option<String>,
    pub digest: Option<String>,
}

impl ImageRef {
    /// Parses a Docker image reference such as `postgres:16-alpine`.
    pub fn parse(reference: &str) -> InspectResult<Self> {
        let trimmed = reference.trim();
        if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
            return Err(InspectError::InvalidImageReference(format!(
                "'{reference}' is not a valid image reference"
            )));
        }
        let (name, digest) = match trimmed.split_once('@') {
            Some((name, digest)) => (name, Some(digest.to_owned())),
            None => (trimmed, None),
        };
        if let Some(digest) = &digest
            && (digest.is_empty() || !valid_digest(digest))
        {
            return Err(InspectError::InvalidImageReference(format!(
                "'{reference}' carries an invalid digest"
            )));
        }
        let (repo_text, tag) = split_tag(name);
        let (host, repository) = split_host(repo_text);
        if repository.is_empty() || !valid_path(repository) {
            return Err(InspectError::InvalidImageReference(format!(
                "'{reference}' has an invalid repository path"
            )));
        }
        if let Some(tag) = tag
            && (tag.is_empty() || !valid_tag(tag))
        {
            return Err(InspectError::InvalidImageReference(format!(
                "'{reference}' has an invalid tag"
            )));
        }
        let registry = registry_from_host(host.unwrap_or("hub.docker.com"));
        let api_path = match registry {
            Registry::DockerHub => hub_api_path(repository),
            _ => repository.to_owned(),
        };
        Ok(Self {
            original: trimmed.to_owned(),
            registry,
            host: host.map(str::to_owned),
            repository: repository.to_owned(),
            api_path,
            tag: tag.map(str::to_owned),
            digest,
        })
    }

    /// Renders `repository:tag` with an optional `@sha256:` digest suffix.
    #[must_use]
    pub fn pinned(&self, tag: &str, digest: Option<&str>) -> String {
        let mut reference = match self.host.as_deref() {
            Some(host) => format!("{host}/{}", self.repository),
            None => self.repository.clone(),
        };
        reference.push(':');
        reference.push_str(tag);
        if let Some(digest) = digest {
            reference.push('@');
            reference.push_str(digest);
        }
        reference
    }
}

fn registry_from_host(host: &str) -> Registry {
    match host.to_ascii_lowercase().as_str() {
        "ghcr.io" => Registry::Ghcr,
        "quay.io" => Registry::Quay,
        "codeberg.org" => Registry::Codeberg,
        "docker.io" | "index.docker.io" => Registry::DockerHub,
        "hub.docker.com" => Registry::DockerHub,
        _ => Registry::Unsupported,
    }
}

fn hub_api_path(repository: &str) -> String {
    if repository.contains('/') || repository.starts_with("library/") {
        repository.to_owned()
    } else {
        format!("library/{repository}")
    }
}

/// Splits the tag at the last colon that follows the last path separator.
fn split_tag(name: &str) -> (&str, Option<&str>) {
    match name.rfind('/') {
        Some(slash) => match name[slash + 1..].rfind(':') {
            Some(colon) => (
                &name[..slash + 1 + colon],
                Some(&name[slash + 1 + colon + 1..]),
            ),
            None => (name, None),
        },
        None => match name.rfind(':') {
            Some(colon) => (&name[..colon], Some(&name[colon + 1..])),
            None => (name, None),
        },
    }
}

fn split_host(repo_text: &str) -> (Option<&str>, &str) {
    match repo_text.split_once('/') {
        Some((first, rest)) if !rest.is_empty() => {
            let is_registry = first.contains('.') || first.contains(':') || first == "localhost";
            if is_registry {
                (Some(first), rest)
            } else {
                (None, repo_text)
            }
        }
        _ => (None, repo_text),
    }
}

fn valid_path(repository: &str) -> bool {
    if repository.is_empty()
        || repository.starts_with('/')
        || repository.ends_with('/')
        || repository.contains("//")
    {
        return false;
    }
    repository.split('/').all(|segment| {
        !segment.is_empty()
            && segment != "."
            && segment != ".."
            && segment
                .chars()
                .all(|char| char.is_ascii_alphanumeric() || matches!(char, '.' | '_' | '-'))
    })
}

fn valid_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag
            .chars()
            .all(|char| char.is_ascii_alphanumeric() || matches!(char, '.' | '_' | '-'))
}

fn valid_digest(digest: &str) -> bool {
    let Some(hex) = digest.strip_prefix("sha256:") else {
        return false;
    };
    hex.len() == 64 && hex.chars().all(|char| char.is_ascii_hexdigit())
}
