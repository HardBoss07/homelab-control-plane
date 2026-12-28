//! Suggested corrected paths for Restic repositories outside the managed root.

use std::path::{Component, Path, PathBuf};

pub(super) fn suggested_restic_path(repository: &str, expected: &Path) -> PathBuf {
    let value = repository.trim();
    let value = match value.split_once(':') {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("local") => rest.trim(),
        _ => value,
    };
    let mut suggestion = expected.to_path_buf();
    let expected_depth = normal_segment_count(expected);
    let remaining = Path::new(value)
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => part.to_str().map(str::to_owned),
            _ => None,
        })
        .skip(expected_depth);
    for segment in remaining {
        suggestion.push(segment);
    }
    suggestion
}

fn normal_segment_count(path: &Path) -> usize {
    path.components()
        .filter(|component| matches!(component, Component::Normal(_)))
        .count()
}
