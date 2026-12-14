//! Persistent bearer failure counters so a restart cannot clear a cooldown.

use std::path::PathBuf;

use hl_core::{PathLayout, atomic_write_str};
use serde::{Deserialize, Serialize};

const AUTH_STATE_FILE: &str = "web-auth.json";

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct AuthFailures {
    #[serde(default)]
    pub(crate) failures: u32,
    #[serde(default)]
    pub(crate) locked_until: u64,
}

impl AuthFailures {
    pub(crate) fn load(layout: &PathLayout) -> Self {
        let path = state_path(layout);
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(state) => state,
                Err(error) => {
                    tracing::warn!(%error, path = %path.display(), "ignoring corrupt web auth state");
                    Self::default()
                }
            },
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(source) => {
                tracing::warn!(%source, path = %path.display(), "cannot read web auth state");
                Self::default()
            }
        }
    }

    pub(crate) fn save(&self, layout: &PathLayout) {
        let path = state_path(layout);
        let result = serde_json::to_string(self)
            .map_err(|error| error.to_string())
            .and_then(|text| atomic_write_str(&path, &text).map_err(|error| error.to_string()));
        if let Err(error) = result {
            tracing::warn!(%error, path = %path.display(), "failed to persist web auth state");
        }
    }
}

fn state_path(layout: &PathLayout) -> PathBuf {
    layout.runtime_dir().join(AUTH_STATE_FILE)
}
