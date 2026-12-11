use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

const MAX_SOURCE_LINES: usize = 250;

/// Enforces workspace modularity and centralized testing rules across `crates/` and `tests/`.
pub fn verify_architecture(workspace_root: &Path) -> Result<()> {
    let mut violations = Vec::new();
    let crates_dir = workspace_root.join("crates");
    visit_dir(&crates_dir, true, &mut violations)?;
    let tests_dir = workspace_root.join("tests");
    visit_dir(&tests_dir, false, &mut violations)?;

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
        "Architecture check passed (SRP <= {MAX_SOURCE_LINES} lines, no mod.rs, centralized tests)."
    );
    Ok(())
}

fn visit_dir(dir: &Path, forbid_crate_tests: bool, violations: &mut Vec<String>) -> Result<()> {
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
            visit_dir(&path, forbid_crate_tests, violations)?;
        } else if file_type.is_file() {
            check_file(&path, violations)?;
        }
    }

    Ok(())
}

fn check_file(path: &PathBuf, violations: &mut Vec<String>) -> Result<()> {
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

    let line_count = content.lines().count();
    if line_count > MAX_SOURCE_LINES {
        violations.push(format!(
            "{}: exceeds max {MAX_SOURCE_LINES} lines ({line_count} lines)",
            path.display()
        ));
    }

    if content.contains("#[cfg(test)]") {
        violations.push(format!(
            "{}: inline #[cfg(test)] is forbidden; move tests to root tests/tests/",
            path.display()
        ));
    }

    Ok(())
}
