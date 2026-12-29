//! Track policies and stable tag filtering for image pinning.

use serde::{Deserialize, Serialize};

use crate::pinning::reference::ImageRef;

/// Tags that always move and must never be selected as pinned versions.
pub const ROLLING_TAGS: &[&str] = &[
    "latest", "edge", "nightly", "dev", "main", "master", "canary", "rolling", "stable",
];

/// Tokens that mark a pre-release or non-default variant.
pub const PRERELEASE_MARKERS: &[&str] = &[
    "alpha", "beta", "dev", "rc", "pre", "snapshot", "test", "ubi",
];

/// Preset track constraint: optional major line plus optional variant suffix.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageTrack {
    /// Major version line to stay on, for example 11 for MariaDB 11.x.y.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub major: Option<u64>,
    /// Expected tag suffix without the dash, for example `alpine` or `fpm`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
}

impl ImageTrack {
    /// Tracks the latest stable major version with no variant suffix.
    #[must_use]
    pub fn any() -> Self {
        Self::default()
    }

    /// Tracks the latest stable patch release on one major line.
    #[must_use]
    pub fn major(major: u64) -> Self {
        Self {
            major: Some(major),
            variant: None,
        }
    }

    /// Sets the expected variant suffix, such as `alpine` or `fpm`.
    #[must_use]
    pub fn with_variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Offline display hint derived only from the declared policy, never a
    /// fabricated patch version or digest.
    #[must_use]
    pub fn track_hint(&self) -> String {
        match (&self.major, &self.variant) {
            (Some(major), Some(variant)) => format!("{major}-{variant}"),
            (Some(major), None) => major.to_string(),
            (None, Some(variant)) => variant.clone(),
            (None, None) => String::new(),
        }
    }
}

/// A repository plus the policy that selects its stable tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImagePolicy {
    pub repository: String,
    pub track: ImageTrack,
}

impl ImagePolicy {
    /// Builds a policy from a repository reference and track constraint.
    #[must_use]
    pub fn new(repository: impl Into<String>, track: ImageTrack) -> Self {
        Self {
            repository: repository.into(),
            track,
        }
    }
}

/// A stable numeric tag candidate parsed from a registry tag list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagCandidate {
    pub tag: String,
    pub parts: Vec<u64>,
    pub variant: Option<String>,
}

/// Parses a tag against a track policy, returning `None` when rejected.
#[must_use]
pub fn parse_candidate(tag: &str, track: &ImageTrack) -> Option<TagCandidate> {
    let trimmed = tag.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if ROLLING_TAGS.contains(&lower.as_str()) {
        return None;
    }
    let (version_text, suffix) = match trimmed.split_once('-') {
        Some((version, suffix)) => (version, Some(suffix)),
        None => (trimmed, None),
    };
    let version_text = version_text
        .strip_prefix('v')
        .or_else(|| version_text.strip_prefix('V'))
        .unwrap_or(version_text);
    let mut parts = Vec::new();
    for segment in version_text.split('.') {
        if segment.is_empty() || !segment.chars().all(|char| char.is_ascii_digit()) {
            return None;
        }
        parts.push(segment.parse::<u64>().ok()?);
    }
    if parts.len() < 2 {
        return None;
    }
    if let Some(suffix) = suffix
        && contains_prerelease(suffix)
    {
        return None;
    }
    let variant = suffix.map(str::to_owned);
    if variant != track.variant {
        return None;
    }
    if let Some(major) = track.major
        && parts.first().copied() != Some(major)
    {
        return None;
    }
    Some(TagCandidate {
        tag: trimmed.to_owned(),
        parts,
        variant,
    })
}

/// Picks the newest stable candidate according to numeric version ordering.
#[must_use]
pub fn highest_candidate(mut candidates: Vec<TagCandidate>) -> Option<TagCandidate> {
    candidates.sort_by(|left, right| compare_parts(&left.parts, &right.parts));
    candidates.pop()
}

fn compare_parts(left: &[u64], right: &[u64]) -> std::cmp::Ordering {
    for index in 0..3 {
        let left_value = left.get(index).copied().unwrap_or(0);
        let right_value = right.get(index).copied().unwrap_or(0);
        match left_value.cmp(&right_value) {
            std::cmp::Ordering::Equal => continue,
            other => return other,
        }
    }
    let left_build_date = left.len() > 3;
    let right_build_date = right.len() > 3;
    right_build_date
        .cmp(&left_build_date)
        .then_with(|| {
            let width = left.len().max(right.len());
            for index in 3..width {
                let left_value = left.get(index).copied().unwrap_or(0);
                let right_value = right.get(index).copied().unwrap_or(0);
                match left_value.cmp(&right_value) {
                    std::cmp::Ordering::Equal => continue,
                    other => return other,
                }
            }
            std::cmp::Ordering::Equal
        })
        .then_with(|| left.len().cmp(&right.len()))
}

fn contains_prerelease(suffix: &str) -> bool {
    suffix
        .split(|char: char| !char.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .any(|token| {
            let lower = token.to_ascii_lowercase();
            PRERELEASE_MARKERS.iter().any(|marker| {
                lower == *marker
                    || lower
                        .strip_prefix(marker)
                        .is_some_and(|rest| rest.chars().all(|char| char.is_ascii_digit()))
            })
        })
}

/// Resolves a policy repository into a parsed image reference.
pub fn policy_reference(policy: &ImagePolicy) -> crate::error::InspectResult<ImageRef> {
    ImageRef::parse(&policy.repository)
}

/// Offline fallback reference: repository plus policy hint only, never a
/// fabricated patch version or digest.
#[must_use]
pub fn fallback_reference(policy: &ImagePolicy) -> String {
    let hint = policy.track.track_hint();
    if hint.is_empty() {
        policy.repository.clone()
    } else {
        format!("{}:{}", policy.repository, hint)
    }
}
