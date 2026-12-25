mod checks;

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

const MAX_SOURCE_LINES: usize = 250;

/// Assembled from parts so this lint source does not contain the forbidden
/// attribute verbatim and never flags its own inline test detection.
const INLINE_TEST_MARK: &str = concat!("#[cfg(", "test)]");

/// Enforces workspace modularity and centralized testing rules across
/// `crates/`, `tests/`, and `xtask/`, plus documentation style, platform
/// gating, hardcoded root paths, and the UI asset budget.
pub fn verify_architecture(workspace_root: &Path) -> Result<()> {
    let mut violations = Vec::new();

    let crates_dir = workspace_root.join("crates");
    visit_dir(&crates_dir, true, true, &mut violations)?;
    let tests_dir = workspace_root.join("tests");
    visit_dir(&tests_dir, false, false, &mut violations)?;
    let xtask_dir = workspace_root.join("xtask");
    visit_dir(&xtask_dir, false, true, &mut violations)?;

    checks::check_hardcoded_roots(&crates_dir, &mut violations)?;
    checks::check_markdown_style(workspace_root, &mut violations)?;
    checks::check_ui_assets(workspace_root, &mut violations)?;

    if !violations.is_empty() {
        for item in &violations {
            eprintln!("arch-lint violation: {item}");
        }
        bail!(
            "architecture check failed with {} violation(s)",
            violations.len()
        );
    }

    println!(
        "Architecture check passed (SRP <= {MAX_SOURCE_LINES} lines, no mod.rs, centralized tests, xtask rules, no platform gating, no hardcoded root paths, docs style, UI budget)."
    );
    Ok(())
}

fn visit_dir(
    dir: &Path,
    forbid_crate_tests: bool,
    check_line_limit: bool,
    violations: &mut Vec<String>,
) -> Result<()> {
    let entries =
        fs::read_dir(dir).with_context(|| format!("failed to read directory {}", dir.display()))?;

    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;

        if file_type.is_dir() {
            if forbid_crate_tests && entry.file_name() == "tests" {
                violations.push(format!(
                    "{}: per-crate tests/ directory is forbidden; move tests to root tests/tests/",
                    path.display()
                ));
                continue;
            }
            visit_dir(&path, forbid_crate_tests, check_line_limit, violations)?;
        } else if file_type.is_file() {
            check_file(&path, check_line_limit, violations)?;
        }
    }

    Ok(())
}

fn check_file(path: &PathBuf, check_line_limit: bool, violations: &mut Vec<String>) -> Result<()> {
    if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
        return Ok(());
    }

    if path.file_name().and_then(|name| name.to_str()) == Some("mod.rs") {
        violations.push(format!(
            "{}: mod.rs is forbidden; use modern module paths (foo.rs + foo/bar.rs)",
            path.display()
        ));
    }

    let content = fs::read_to_string(path)
        .with_context(|| format!("failed to read source file {}", path.display()))?;

    if check_line_limit {
        let line_count = content.lines().count();
        if line_count > MAX_SOURCE_LINES {
            violations.push(format!(
                "{}: exceeds max {MAX_SOURCE_LINES} lines ({line_count} lines)",
                path.display()
            ));
        }
    }

    if content.contains(INLINE_TEST_MARK) {
        violations.push(format!(
            "{}: inline test attribute is forbidden; move tests to root tests/tests/",
            path.display()
        ));
    }

    checks::check_platform_gating(path, &content, violations)?;
    checks::check_source_dashes(path, &content, violations)?;

    Ok(())
}
