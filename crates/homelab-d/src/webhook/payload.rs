//! GitHub push and package payload models plus stack matching.

use hl_core::Manifest;
use serde::Deserialize;

/// GitHub webhook event kind that determines stack matching semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebhookEvent {
    Push,
    Package,
}

/// Minimal GitHub webhook payload covering push and package events.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct GitHubPayload {
    #[serde(default)]
    pub repository: Option<RepositoryRef>,
    #[serde(default, rename = "ref")]
    pub git_ref: Option<String>,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default)]
    pub action: Option<String>,
}

/// Repository references present in GitHub webhook payloads.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RepositoryRef {
    #[serde(default)]
    pub full_name: Option<String>,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub clone_url: Option<String>,
    #[serde(default)]
    pub ssh_url: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
}

impl RepositoryRef {
    /// Returns every repository reference the payload carries.
    #[must_use]
    pub fn references(&self) -> Vec<&str> {
        [
            self.full_name.as_deref(),
            self.html_url.as_deref(),
            self.clone_url.as_deref(),
            self.ssh_url.as_deref(),
            self.name.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

/// Reduces a repository URL or slug to a lowercase `owner/name` identity.
#[must_use]
pub fn normalize_repository(reference: &str) -> String {
    let mut text = reference.trim().trim_end_matches('/').to_owned();
    if let Some(stripped) = text.strip_suffix(".git") {
        text = stripped.to_owned();
    }
    if let Some((_, remainder)) = text.split_once("://") {
        text = remainder.to_owned();
    }

    let segments: Vec<&str> = text
        .split(['/', ':'])
        .filter(|segment| !segment.is_empty())
        .collect();
    let tail = segments.len().saturating_sub(2);
    segments[tail..].join("/").to_ascii_lowercase()
}

/// Returns stacks with `auto_deploy = true` matching the payload and event kind.
#[must_use]
pub fn matching_stacks<'a>(
    manifest: &'a Manifest,
    payload: &GitHubPayload,
    event: WebhookEvent,
) -> Vec<&'a str> {
    if payload.deleted {
        return Vec::new();
    }
    let Some(repository) = &payload.repository else {
        return Vec::new();
    };
    if event == WebhookEvent::Push && payload.git_ref.is_none() {
        return Vec::new();
    }
    if event == WebhookEvent::Package
        && !matches!(payload.action.as_deref(), None | Some("published"))
    {
        return Vec::new();
    }
    let wanted: Vec<String> = repository
        .references()
        .into_iter()
        .map(normalize_repository)
        .collect();

    manifest
        .stacks
        .iter()
        .filter(|(_, stack)| stack.auto_deploy)
        .filter(|(_, stack)| {
            stack.repo.as_deref().is_some_and(|repo| {
                let normalized = normalize_repository(repo);
                wanted.contains(&normalized)
            })
        })
        .filter(|(_, stack)| match event {
            WebhookEvent::Push => {
                let Some(git_ref) = payload.git_ref.as_deref() else {
                    return false;
                };
                let branch = stack.branch.as_deref().unwrap_or("main");
                git_ref == format!("refs/heads/{branch}")
            }
            WebhookEvent::Package => true,
        })
        .map(|(name, _)| name.as_str())
        .collect()
}
