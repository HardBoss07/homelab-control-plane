//! UI asset budget lint: flags web console assets that exceed the shared
//! source line cap.

use std::path::Path;

use anyhow::Result;

use super::common::{content_of, walk_files};

const MAX_ASSET_LINES: usize = 250;

/// Flags UI assets that exceed the shared source line budget.
pub fn check_ui_assets(root: &Path, violations: &mut Vec<String>) -> Result<()> {
    let ui_dir = root.join("crates").join("hl-web").join("src").join("ui");
    if !ui_dir.is_dir() {
        return Ok(());
    }
    walk_files(&ui_dir, &mut |path| {
        let line_count = content_of(path)?.lines().count();
        if line_count > MAX_ASSET_LINES {
            violations.push(format!(
                "{}: UI asset exceeds max {MAX_ASSET_LINES} lines ({line_count} lines)",
                path.display()
            ));
        }
        Ok(())
    })?;
    Ok(())
}
