//! On-disk manifest refresh so running daemons observe CLI changes.

use std::sync::Arc;
use std::time::SystemTime;

use hl_core::Manifest;

use super::DaemonContext;

/// File identity used to skip reparsing an unchanged `homelab.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ManifestStamp {
    modified: Option<SystemTime>,
    len: u64,
}

impl ManifestStamp {
    fn of(metadata: &std::fs::Metadata) -> Self {
        Self {
            modified: metadata.modified().ok(),
            len: metadata.len(),
        }
    }
}

impl DaemonContext {
    /// Reloads `homelab.toml` when its mtime or size changed since the last parse.
    ///
    /// The file is still stat'ed on every call, so CLI edits are observed without
    /// rereading and reparsing the TOML when nothing changed. Returns whether the
    /// in-memory manifest was replaced.
    pub async fn refresh_manifest(&self) -> bool {
        let path = self.layout.manifest_path();
        let Ok(metadata) = std::fs::metadata(&path) else {
            return false;
        };
        let stamp = ManifestStamp::of(&metadata);
        if *self.manifest_stamp.lock().await == Some(stamp) {
            return false;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            return false;
        };
        let Ok(manifest) = Manifest::from_toml_str(&text) else {
            return false;
        };
        *self.manifest.write().await = Arc::new(manifest);
        *self.manifest_stamp.lock().await = Some(stamp);
        true
    }
}
