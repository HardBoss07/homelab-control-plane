//! Classification of local Restic repository paths against the managed root.

use std::path::{Component, Path, PathBuf};

/// Restic backend schemes that are remote and need no local path checks.
const REMOTE_SCHEMES: [&str; 7] = ["s3", "b2", "sftp", "rest", "rclone", "gs", "azure"];

/// Maximum edit distance accepted as a likely typo of the managed root.
const MAX_TYPO_EDITS: usize = 2;

/// Problem detected for a Restic repository path before host preparation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResticRootIssue {
    /// The value is relative or not a filesystem path at all.
    Relative,
    /// The absolute path looks like a small typo of the managed backup root.
    RootTypo,
    /// The absolute local path lives outside the managed backup root.
    OutsideRoot,
}

/// Returns `None` when the repository is remote or safely under the default
/// `/srv/homelab/backups` tree, otherwise reports the first root-level problem.
#[must_use]
pub fn validate_restic_root(repository: &str) -> Option<ResticRootIssue> {
    validate_restic_root_under(repository, crate::PathLayout::system_default().root())
}

/// Returns `None` when the repository is remote or safely under
/// `<homelab_root>/backups`, otherwise reports the first root-level problem.
#[must_use]
pub fn validate_restic_root_under(
    repository: &str,
    homelab_root: &Path,
) -> Option<ResticRootIssue> {
    let trimmed = repository.trim();
    let value = strip_local(trimmed);
    if value.is_empty() {
        return Some(ResticRootIssue::Relative);
    }
    if let Some((scheme, _)) = value.split_once(':')
        && !scheme.contains('/')
        && !scheme.contains('\\')
        && REMOTE_SCHEMES.contains(&scheme.to_ascii_lowercase().as_str())
    {
        return None;
    }
    if !value.starts_with('/') {
        return Some(ResticRootIssue::Relative);
    }
    let path = normalize_absolute(Path::new(value));
    let expected = normalize_absolute(homelab_root).join("backups");
    if path.starts_with(&expected) {
        return None;
    }
    if is_root_typo(&path, &expected) {
        return Some(ResticRootIssue::RootTypo);
    }
    Some(ResticRootIssue::OutsideRoot)
}

/// Alias for [`validate_restic_root`] matching preflight call sites.
#[must_use]
pub fn check_restic_root(repository: &str) -> Option<ResticRootIssue> {
    validate_restic_root(repository)
}

fn strip_local(value: &str) -> &str {
    let Some((scheme, rest)) = value.split_once(':') else {
        return value;
    };
    if scheme.eq_ignore_ascii_case("local") {
        rest.trim()
    } else {
        value
    }
}

fn normalize_absolute(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::from("/");
    for component in path.components() {
        match component {
            Component::Normal(part) => normalized.push(part),
            Component::ParentDir => {
                normalized.pop();
            }
            Component::RootDir | Component::CurDir | Component::Prefix(_) => {}
        }
    }
    normalized
}

fn is_root_typo(path: &Path, expected: &Path) -> bool {
    let expected_segments = normal_segments(expected);
    if expected_segments.is_empty() {
        return false;
    }
    let actual_segments = normal_segments(path);
    if actual_segments.is_empty() {
        return false;
    }
    let depth = expected_segments.len().min(actual_segments.len());
    let actual_prefix = format!("/{}", actual_segments[..depth].join("/"));
    let expected_prefix = format!("/{}", expected_segments[..depth].join("/"));
    let distance = levenshtein(&actual_prefix, &expected_prefix);
    (1..=MAX_TYPO_EDITS).contains(&distance)
}

fn normal_segments(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(part) => part.to_str().map(str::to_owned),
            _ => None,
        })
        .collect()
}

fn levenshtein(left: &str, right: &str) -> usize {
    let right_chars: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right_chars.len()).collect();
    let mut current = vec![0; right_chars.len() + 1];
    for (left_index, left_char) in left.chars().enumerate() {
        current[0] = left_index + 1;
        for (right_index, right_char) in right_chars.iter().enumerate() {
            let substitution = previous[right_index] + usize::from(left_char != *right_char);
            let deletion = previous[right_index + 1] + 1;
            let insertion = current[right_index] + 1;
            current[right_index + 1] = substitution.min(deletion).min(insertion);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[right_chars.len()]
}
