//! Bind-mount source validation and pre-creation for rendered Compose files.
//!
//! Docker rejects `compose up` when a bind source path does not exist on the
//! host. This module extracts every bind source from a rendered Compose
//! document, refuses traversal and symlink escapes out of the data directory,
//! and creates the missing directories before Compose starts. Sources outside
//! the data directory are left to Docker, which reports them itself.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use hl_core::{HOMELAB_USER, PathLayout, host::user_uid_gid};
use serde::Deserialize;
use serde_yaml_ng::Value;

use crate::compose_runner::ComposeInvocation;
use crate::error::{DockerError, DockerResult};

/// A bind-mount host source declared by one Compose service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindSource {
    /// Name of the service that declares the mount.
    pub service: String,
    /// Host source exactly as written in the Compose file.
    pub source: String,
}

#[derive(Deserialize)]
struct ComposeDoc {
    #[serde(default)]
    services: BTreeMap<String, Value>,
}

/// Extracts every bind-mount host source from a Compose YAML document.
///
/// Short syntax counts as a bind only when the host segment starts with `/`,
/// `.`, or `~`; other segments name Docker volumes and are skipped. Long
/// syntax counts only when `type` is `bind` and a `source` is present.
pub fn bind_sources(yaml: &str) -> DockerResult<Vec<BindSource>> {
    let doc: ComposeDoc = serde_yaml_ng::from_str(yaml)?;
    let mut sources = Vec::new();
    for (name, service) in &doc.services {
        let Some(map) = service.as_mapping() else {
            continue;
        };
        if let Some(volumes) = map
            .get(Value::String("volumes".to_owned()))
            .and_then(Value::as_sequence)
        {
            for volume in volumes {
                if let Some(source) = bind_source_entry(name, volume) {
                    sources.push(source);
                }
            }
        }
    }
    Ok(sources)
}

fn bind_source_entry(service: &str, volume: &Value) -> Option<BindSource> {
    if let Some(spec) = volume.as_str() {
        let host = spec.split(':').next().unwrap_or(spec);
        return is_bind_host(host).then(|| BindSource {
            service: service.to_owned(),
            source: host.to_owned(),
        });
    }
    let map = volume.as_mapping()?;
    let kind = map
        .get(Value::String("type".to_owned()))
        .and_then(Value::as_str);
    if kind != Some("bind") {
        return None;
    }
    let source = map
        .get(Value::String("source".to_owned()))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())?;
    Some(BindSource {
        service: service.to_owned(),
        source: source.to_owned(),
    })
}

/// Returns true when a short-syntax host segment names a bind mount.
fn is_bind_host(segment: &str) -> bool {
    segment.starts_with('/') || segment.starts_with('.') || segment.starts_with('~')
}

/// Resolves a raw bind source against the Compose project directory.
///
/// Returns `None` for `~` sources when the home directory is unknown.
fn resolve_source(base_dir: &Path, raw: &str) -> Option<PathBuf> {
    if let Some(rest) = raw.strip_prefix('~') {
        let home = std::env::var_os("HOME")?;
        let trimmed = rest.trim_start_matches('/');
        Some(if trimmed.is_empty() {
            PathBuf::from(home)
        } else {
            PathBuf::from(home).join(trimmed)
        })
    } else if Path::new(raw).is_absolute() {
        Some(PathBuf::from(raw))
    } else {
        Some(base_dir.join(raw))
    }
}

/// Validates one bind source and returns the path that must exist on the host.
///
/// Returns `Ok(None)` when the source lives outside the data directory. Errors
/// when the source escapes the data directory through `..` components or
/// symlinks.
fn bind_source_target(
    layout: &PathLayout,
    source: &BindSource,
    base_dir: &Path,
) -> DockerResult<Option<PathBuf>> {
    let Some(resolved) = resolve_source(base_dir, &source.source) else {
        return Ok(None);
    };
    if !resolved.starts_with(layout.data_dir()) {
        return Ok(None);
    }
    if resolved
        .components()
        .any(|component| component == Component::ParentDir)
    {
        return Err(DockerError::BindMountRejected {
            raw_source: source.source.clone(),
            reason: "contains '..' which could escape the data directory".to_owned(),
        });
    }
    if let Some(existing) = longest_existing_ancestor(&resolved)
        && let (Ok(existing_canon), Ok(data_canon)) =
            (existing.canonicalize(), layout.data_dir().canonicalize())
        && !existing_canon.starts_with(&data_canon)
    {
        return Err(DockerError::BindMountRejected {
            raw_source: source.source.clone(),
            reason: "resolves outside the data directory through a symlink".to_owned(),
        });
    }
    Ok(Some(resolved))
}

/// Returns the longest existing ancestor of a path, including the path itself.
fn longest_existing_ancestor(path: &Path) -> Option<&Path> {
    let mut cursor: &Path = path;
    loop {
        if cursor.exists() {
            return Some(cursor);
        }
        cursor = cursor.parent()?;
    }
}

/// Creates missing bind source directories declared by a rendered Compose file.
///
/// The rendered Compose file is the last entry of `invocation.files`. Sources
/// outside the data directory are left to Docker. Missing sources under the
/// data directory are created and handed to the `homelab` user on a best
/// effort. Existing sources, including file mounts, are never touched.
pub fn ensure_bind_mount_dirs(
    layout: &PathLayout,
    invocation: &ComposeInvocation,
) -> DockerResult<Vec<PathBuf>> {
    let rendered = invocation
        .files
        .last()
        .ok_or_else(|| DockerError::InvalidStack("compose invocation has no files".to_owned()))?;
    let yaml = fs::read_to_string(rendered).map_err(|source| DockerError::Io {
        path: rendered.clone(),
        source,
    })?;
    let base_dir: &Path = match rendered.parent() {
        Some(dir) => dir,
        None => Path::new("/"),
    };

    let sources = bind_sources(&yaml)?;
    let mut created = Vec::new();
    for source in sources {
        let Some(target) = bind_source_target(layout, &source, base_dir)? else {
            continue;
        };
        if target.exists() {
            continue;
        }
        fs::create_dir_all(&target).map_err(|source| DockerError::Io {
            path: target.clone(),
            source,
        })?;
        if let Some((uid, gid)) = user_uid_gid(HOMELAB_USER)
            && let Err(source) = std::os::unix::fs::chown(&target, Some(uid), Some(gid))
        {
            // Unprivileged runs defer ownership to the init-perms container.
            if source.kind() != std::io::ErrorKind::PermissionDenied {
                return Err(DockerError::Io {
                    path: target,
                    source,
                });
            }
        }
        created.push(target);
    }
    Ok(created)
}

/// Reports bind source directories under the data directory that are missing
/// on the host and that `apply` will create.
///
/// This is the read-only half of `ensure_bind_mount_dirs` used by `hl-cli
/// plan`. Sources outside the data directory, existing sources, and rejected
/// sources are omitted: `apply` enforces rejection and Docker reports
/// everything else.
pub fn missing_bind_dirs(
    layout: &PathLayout,
    yaml: &str,
    base_dir: &Path,
) -> DockerResult<Vec<String>> {
    let sources = bind_sources(yaml)?;
    let mut missing = BTreeSet::new();
    for source in sources {
        match bind_source_target(layout, &source, base_dir) {
            Ok(Some(target)) if !target.exists() => {
                missing.insert(target.display().to_string());
            }
            _ => {}
        }
    }
    Ok(missing.into_iter().collect())
}
