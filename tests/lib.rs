//! Shared fixtures and isolated environment helpers for the centralized test suite.

use anyhow::{Context, Result};
use hl_core::PathLayout;
use tempfile::TempDir;

/// Ephemeral homelab directory tree backed by an OS temp directory.
#[derive(Debug)]
pub struct TestEnv {
    _temp_dir: TempDir,
    layout: PathLayout,
}

impl TestEnv {
    /// Creates an isolated root directory and initializes base control-plane folders.
    pub fn new() -> Result<Self> {
        let temp_dir = TempDir::new().context("failed to create temporary test directory")?;
        let layout = PathLayout::new(temp_dir.path());
        layout
            .ensure_base_dirs()
            .context("failed to initialize base PathLayout directories")?;
        Ok(Self {
            _temp_dir: temp_dir,
            layout,
        })
    }

    /// Returns the `PathLayout` rooted at the temporary directory.
    #[must_use]
    pub fn layout(&self) -> &PathLayout {
        &self.layout
    }
}
