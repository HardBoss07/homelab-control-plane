//! On-disk manifest refresh so running daemons observe CLI changes.

use hl_core::Manifest;

use super::DaemonContext;

impl DaemonContext {
    /// Reloads `homelab.toml` when it exists, otherwise keeps the in-memory manifest.
    pub(crate) async fn refresh_manifest(&self) {
        let path = self.layout.manifest_path();
        if !path.is_file() {
            return;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            return;
        };
        let Ok(manifest) = Manifest::from_toml_str(&text) else {
            return;
        };
        *self.manifest.write().await = manifest;
    }
}
