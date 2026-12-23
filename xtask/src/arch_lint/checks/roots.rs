//! Managed-root lint: flags hardcoded managed root paths in crate sources.
//! Comment lines are documentation, not hardcoded logic, so they are exempt.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::Result;

use super::common::{content_of, walk_files};

// Assembled from parts so this lint source never contains the flagged
// literal verbatim.
const ROOT_NEEDLE: &str = concat!("/srv/", "homelab");

/// Files allowed to define the managed root as a documented constant.
const ROOT_ALLOWLIST: &[&str] = &[
    "hl-core/src/layout.rs",
    "hl-cli/src/firewall.rs",
    "hl-core/src/validation/restic.rs",
];

/// Flags hardcoded managed-root paths in crates sources. Test fixtures under
/// tests/ are out of scope by design and must not be rewritten.
pub fn check_hardcoded_roots(crates_dir: &Path, violations: &mut Vec<String>) -> Result<()> {
    let allowed: BTreeSet<String> = ROOT_ALLOWLIST
        .iter()
        .map(|item| (*item).to_string())
        .collect();
    walk_files(crates_dir, &mut |path| {
        if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
            return Ok(());
        }
        let relative = match path.strip_prefix(crates_dir) {
            Ok(relative) => relative.to_string_lossy().into_owned(),
            Err(_) => path.to_string_lossy().into_owned(),
        };
        if allowed.contains(&relative) {
            return Ok(());
        }
        let content = content_of(path)?;
        check_source_roots(path, &content, violations)
    })?;
    Ok(())
}

fn check_source_roots(path: &Path, content: &str, violations: &mut Vec<String>) -> Result<()> {
    for (index, line) in content.lines().enumerate() {
        if !line.contains(ROOT_NEEDLE) {
            continue;
        }
        if line.trim_start().starts_with("//") {
            continue;
        }
        violations.push(format!(
            "{}:{}: hardcoded managed root path; resolve through hl_core::PathLayout (AGENTS.md rule 6)",
            path.display(),
            index + 1
        ));
    }
    Ok(())
}
