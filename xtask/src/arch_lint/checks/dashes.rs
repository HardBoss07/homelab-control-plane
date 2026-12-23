//! Dash lint: flags em and en dashes in Rust sources and documentation
//! markdown, per AGENTS.md rule 8.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

use super::common::{content_of, walk_files};

const EM_DASH: char = '\u{2014}';
const EN_DASH: char = '\u{2013}';

/// Flags em and en dashes in Rust sources. A bare dash outside a comment or
/// string is a syntax error, so a whole-line check covers comments and CLI
/// strings.
pub fn check_source_dashes(path: &Path, content: &str, violations: &mut Vec<String>) -> Result<()> {
    push_dash_violations(path.display(), content, violations);
    Ok(())
}

fn push_dash_violations(
    display: impl std::fmt::Display,
    content: &str,
    violations: &mut Vec<String>,
) {
    for (index, line) in content.lines().enumerate() {
        if line.contains(EM_DASH) || line.contains(EN_DASH) {
            violations.push(format!(
                "{display}:{}: em or en dash is forbidden (AGENTS.md rule 8)",
                index + 1
            ));
        }
    }
}

fn is_markdown(path: &Path) -> bool {
    path.extension().and_then(|ext| ext.to_str()) == Some("md")
}

/// Flags em and en dashes in documentation markdown. Scanned roots: top
/// level workspace files and `docs/` recursively. Generated `graphify-out/`
/// and historical `prompts/` files are excluded because the gap system
/// quotes dash characters verbatim.
pub fn check_markdown_style(root: &Path, violations: &mut Vec<String>) -> Result<()> {
    let entries = fs::read_dir(root)
        .with_context(|| format!("failed to read directory {}", root.display()))?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_file() && is_markdown(&path) {
            check_markdown_file(&path, violations)?;
        }
    }
    let docs_dir = root.join("docs");
    if docs_dir.is_dir() {
        walk_files(&docs_dir, &mut |path| {
            if is_markdown(path) {
                check_markdown_file(path, violations)
            } else {
                Ok(())
            }
        })?;
    }
    Ok(())
}

fn check_markdown_file(path: &Path, violations: &mut Vec<String>) -> Result<()> {
    let content = content_of(path)?;
    push_dash_violations(path.display(), &content, violations);
    Ok(())
}
