//! Canonical path assertions that protect the control plane from over-deletion.

use std::path::{Path, PathBuf};

use super::error::WipeError;
use super::model::WipePlan;

/// Paths that a wipe may never delete, regardless of the configured root.
const FORBIDDEN_PATHS: &[&str] = &["/", "/srv"];

/// Paths that a wipe may never use as the control plane root. Each entry is a
/// system directory whose direct children are not control plane state.
const FORBIDDEN_ROOTS: &[&str] = &[
    "/etc",
    "/etc/systemd",
    "/etc/credstore.encrypted",
    "/usr",
    "/usr/local",
    "/var",
    "/home",
    "/root",
    "/boot",
    "/opt",
    "/mnt",
    "/media",
    "/run",
    "/tmp",
    "/srv",
    "/proc",
    "/sys",
    "/dev",
];

/// Host paths outside the control plane root that a wipe is allowed to remove.
const EXTERNAL_ALLOWLIST: &[&str] = &[
    "/run/homelab-d",
    "/etc/systemd/system/homelab-d.service",
    "/etc/systemd/system/homelab-d.service.d",
    "/etc/credstore.encrypted/homelab-age.cred",
];

/// Verifies that `root` is a plausible control plane root.
///
/// A root of `/` or of a system directory such as `/etc` or `/usr/local` would
/// make every state subdirectory (`config`, `data`, `logs`, ...) a system path.
/// The guard therefore rejects those roots, roots shallower than two path
/// components, and roots inside a preserved `deploy/` directory.
pub fn validate_root(root: &Path) -> Result<(), WipeError> {
    if !root.is_absolute() {
        return Err(unsafe_path(root, "the control plane root is not absolute"));
    }

    let root = normalize(root);
    if root == Path::new("/") {
        return Err(unsafe_path(
            &root,
            "the filesystem root cannot be a wipe root",
        ));
    }
    if FORBIDDEN_ROOTS.iter().any(|path| root == Path::new(path)) {
        return Err(unsafe_path(
            &root,
            "the control plane root must not be a system directory",
        ));
    }
    if root.components().count() < 3 {
        return Err(unsafe_path(
            &root,
            "the control plane root must be at least two levels deep",
        ));
    }
    if root
        .components()
        .any(|component| component.as_os_str() == "deploy")
    {
        return Err(unsafe_path(
            &root,
            "a deploy/ directory is preserved, never used as a wipe root",
        ));
    }
    Ok(())
}

/// Verifies that `target` may be deleted for a control plane rooted at `root`.
///
/// The guard canonicalizes both paths so symlinked roots and `..` segments
/// cannot escape the intended tree. It always rejects `/`, `/srv`, the root
/// itself, anything containing the preserved `deploy/` directory, ancestors of
/// the root, and paths outside the explicit host allowlist.
pub fn validate_delete_target(target: &Path, root: &Path) -> Result<(), WipeError> {
    if !target.is_absolute() {
        return Err(unsafe_path(target, "path is not absolute"));
    }

    let target = normalize(target);
    let root = normalize(root);

    if FORBIDDEN_PATHS.iter().any(|path| target == Path::new(path)) {
        return Err(unsafe_path(&target, "path is a protected system directory"));
    }
    if target == root {
        return Err(unsafe_path(
            &target,
            "the control plane root itself is preserved",
        ));
    }
    if root.starts_with(&target) {
        return Err(unsafe_path(
            &target,
            "path is an ancestor of the control plane root",
        ));
    }
    let deploy = root.join("deploy");
    if target == deploy || target.starts_with(&deploy) {
        return Err(unsafe_path(
            &target,
            "deploy/ is preserved so hl-cli init can read the unit and ingress files",
        ));
    }
    if target.starts_with(&root) {
        return Ok(());
    }
    if EXTERNAL_ALLOWLIST
        .iter()
        .any(|path| target == Path::new(path))
    {
        return Ok(());
    }
    Err(unsafe_path(
        &target,
        "path is outside the control plane root and the explicit allowlist",
    ))
}

/// Validates every path that the plan intends to delete.
pub fn validate_plan_paths(plan: &WipePlan) -> Result<(), WipeError> {
    for path in plan
        .paths_to_delete
        .iter()
        .chain(plan.credential_files.iter())
    {
        validate_delete_target(path, &plan.root)?;
    }
    for path in plan
        .systemd_actions
        .iter()
        .filter_map(|action| action.path())
    {
        validate_delete_target(path, &plan.root)?;
    }
    Ok(())
}

fn unsafe_path(path: &Path, reason: &'static str) -> WipeError {
    WipeError::UnsafePath {
        path: path.to_path_buf(),
        reason,
    }
}

/// Canonicalizes a path, resolving the deepest existing ancestor when the leaf
/// does not exist yet.
fn normalize(path: &Path) -> PathBuf {
    if let Ok(canonical) = path.canonicalize() {
        return canonical;
    }

    let mut current = path.to_path_buf();
    let mut suffix = Vec::new();
    loop {
        if let Ok(canonical) = current.canonicalize() {
            let mut result = canonical;
            for component in suffix.iter().rev() {
                result.push(component);
            }
            return result;
        }
        let Some(parent) = current.parent() else {
            return path.to_path_buf();
        };
        let Some(name) = current.file_name() else {
            return path.to_path_buf();
        };
        suffix.push(name.to_os_string());
        current = parent.to_path_buf();
    }
}
