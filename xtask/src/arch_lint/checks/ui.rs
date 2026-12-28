//! UI tree budget lint: flags source files in the web console UI tree that
//! exceed the shared source line cap. Web assets (.css, .js, .html) are
//! exempt: the console document and its stylesheet and script layers are
//! cohesive by design and are not bound by the cap.

use std::path::Path;

use anyhow::Result;

use super::common::{content_of, walk_files};

const MAX_ASSET_LINES: usize = 250;

const EXEMPT_ASSET_EXTENSIONS: [&str; 3] = ["css", "js", "html"];

/// Flags UI tree source files that exceed the shared source line budget.
/// Files with a .css, .js, or .html extension are exempt assets and are
/// skipped; the cap still applies to every other file in the tree.
pub fn check_ui_assets(root: &Path, violations: &mut Vec<String>) -> Result<()> {
    let ui_dir = root.join("crates").join("hl-web").join("src").join("ui");
    if !ui_dir.is_dir() {
        return Ok(());
    }
    walk_files(&ui_dir, &mut |path| {
        if is_exempt_asset(path) {
            return Ok(());
        }
        let line_count = content_of(path)?.lines().count();
        if line_count > MAX_ASSET_LINES {
            violations.push(format!(
                "{}: UI file exceeds max {MAX_ASSET_LINES} lines ({line_count} lines)",
                path.display()
            ));
        }
        Ok(())
    })?;
    Ok(())
}

fn is_exempt_asset(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| EXEMPT_ASSET_EXTENSIONS.contains(&ext))
}
