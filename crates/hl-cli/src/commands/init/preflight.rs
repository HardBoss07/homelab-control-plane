//! Init root access preflight that runs before any interactive prompt.

use std::fs;
use std::io::{Error, ErrorKind};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use hl_core::PathLayout;

struct EffectiveIds {
    uid: u32,
    gid: u32,
    groups: Vec<u32>,
}

/// Verifies that the effective user can create and write the control plane
/// root before the interrupted-session prompt or any filesystem mutation.
pub fn check_init_access(layout: &PathLayout) -> Result<()> {
    let target = layout.root();
    let existing = nearest_existing(target)?;
    let metadata = match fs::metadata(&existing) {
        Ok(metadata) => metadata,
        Err(source) => return Err(access_error(target, &existing, &source)),
    };
    if !metadata.is_dir() {
        return Err(access_error(
            target,
            &existing,
            &Error::from_raw_os_error(20),
        ));
    }
    let Some(ids) = effective_ids() else {
        return Ok(());
    };
    if ids.uid != 0 && !can_write_execute(&metadata, &ids) {
        return Err(access_error(
            target,
            &existing,
            &Error::from_raw_os_error(13),
        ));
    }
    Ok(())
}

fn nearest_existing(path: &Path) -> Result<PathBuf> {
    let mut current = path.to_path_buf();
    loop {
        match fs::metadata(&current) {
            Ok(_) => return Ok(current),
            Err(source) if source.kind() == ErrorKind::NotFound => {
                let Some(parent) = current.parent() else {
                    bail!(
                        "cannot resolve control plane root {}: {}",
                        path.display(),
                        source
                    );
                };
                if parent.as_os_str().is_empty() {
                    bail!(
                        "cannot resolve control plane root {}: {}",
                        path.display(),
                        source
                    );
                }
                current = parent.to_path_buf();
            }
            Err(source) => {
                return Err(access_error(path, &current, &source));
            }
        }
    }
}

fn effective_ids() -> Option<EffectiveIds> {
    let text = fs::read_to_string("/proc/self/status").ok()?;
    let uid = proc_numeric_field(&text, "Uid:")?;
    let gid = proc_numeric_field(&text, "Gid:")?;
    let groups = text
        .lines()
        .find(|line| line.starts_with("Groups:"))?
        .split_whitespace()
        .skip(1)
        .filter_map(|value| value.parse::<u32>().ok())
        .collect();
    Some(EffectiveIds { uid, gid, groups })
}

fn proc_numeric_field(text: &str, prefix: &str) -> Option<u32> {
    let line = text.lines().find(|line| line.starts_with(prefix))?;
    line.split_whitespace().nth(2)?.parse::<u32>().ok()
}

fn can_write_execute(metadata: &fs::Metadata, ids: &EffectiveIds) -> bool {
    if ids.uid == 0 {
        return true;
    }
    let mode = metadata.mode() & 0o777;
    let class = if ids.uid == metadata.uid() {
        (mode >> 6) & 0o7
    } else if ids.gid == metadata.gid() || ids.groups.contains(&metadata.gid()) {
        (mode >> 3) & 0o7
    } else {
        mode & 0o7
    };
    class & 0o2 != 0 && class & 0o1 != 0
}

fn access_error(target: &Path, checked: &Path, source: &Error) -> anyhow::Error {
    let user = crate::diagnostics::effective_user();
    if checked == target {
        anyhow::anyhow!(
            "cannot initialize control plane root {} as user '{}': {}; run \
             `sudo hl-cli init`",
            target.display(),
            user,
            source
        )
    } else {
        anyhow::anyhow!(
            "cannot initialize control plane root {} (blocking path {}): user '{}' \
             lacks access: {}; run `sudo hl-cli init`",
            target.display(),
            checked.display(),
            user,
            source
        )
    }
}
