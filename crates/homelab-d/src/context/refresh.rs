//! On-disk manifest refresh so running daemons observe CLI changes.

use std::path::Path;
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

/// Result of one blocking metadata, read, and parse pass.
enum RefreshOutcome {
    Missing,
    Unchanged,
    Unreadable,
    Corrupt,
    Updated {
        stamp: ManifestStamp,
        manifest: Arc<Manifest>,
    },
}

/// Stats, reads, and parses the manifest in one blocking-pool hop.
fn load_manifest(path: &Path, cached: Option<ManifestStamp>) -> RefreshOutcome {
    let Ok(metadata) = std::fs::metadata(path) else {
        return RefreshOutcome::Missing;
    };
    let stamp = ManifestStamp::of(&metadata);
    if cached == Some(stamp) {
        return RefreshOutcome::Unchanged;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return RefreshOutcome::Unreadable;
    };
    let Ok(manifest) = Manifest::from_toml_str(&text) else {
        return RefreshOutcome::Corrupt;
    };
    RefreshOutcome::Updated {
        stamp,
        manifest: Arc::new(manifest),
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
        let cached = *self.manifest_stamp.lock().await;
        let loaded = tokio::task::spawn_blocking(move || load_manifest(&path, cached)).await;
        let outcome = match loaded {
            Ok(outcome) => outcome,
            Err(error) => {
                tracing::warn!(%error, "manifest refresh blocking task failed");
                return false;
            }
        };
        let RefreshOutcome::Updated { stamp, manifest } = outcome else {
            return false;
        };
        // Hold the stamp guard across the compare and the manifest replacement so
        // two refreshes that read the same cached stamp cannot both publish, and
        // an older write cannot overwrite a newer manifest. Lock order is
        // manifest_stamp then manifest at every call site.
        let mut current = self.manifest_stamp.lock().await;
        if *current != cached {
            return false;
        }
        *self.manifest.write().await = manifest;
        *current = Some(stamp);
        true
    }
}
