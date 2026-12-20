//! Persistent bearer failure counters so a restart cannot clear a cooldown.

use std::path::PathBuf;

use hl_core::{PathLayout, atomic_write_str};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use super::{AUTH_COOLDOWN_SECS, AUTH_MAX_FAILURES};

const AUTH_STATE_FILE: &str = "web-auth.json";

/// Outcome of one bearer auth attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AuthDecision {
    Allowed,
    Unauthorized,
    TooManyRequests,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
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

    fn save(&self, layout: &PathLayout) -> Result<(), String> {
        let path = state_path(layout);
        let text = serde_json::to_string(self).map_err(|error| error.to_string())?;
        atomic_write_str(&path, &text).map_err(|error| error.to_string())
    }
}

#[derive(Debug, Default)]
struct VersionedAuthFailures {
    failures: AuthFailures,
    revision: u64,
}

/// Serialized auth state with version-guarded out-of-lock persistence.
#[derive(Debug)]
pub(crate) struct AuthFailureStore {
    state: Mutex<VersionedAuthFailures>,
    persisted: Mutex<u64>,
}

impl AuthFailureStore {
    pub(crate) fn load(layout: &PathLayout) -> Self {
        Self {
            state: Mutex::new(VersionedAuthFailures {
                failures: AuthFailures::load(layout),
                revision: 0,
            }),
            persisted: Mutex::new(0),
        }
    }

    /// Records one attempt in memory under a short lock, then persists it.
    pub(crate) async fn record_attempt(
        &self,
        allowed: bool,
        now: u64,
        layout: &PathLayout,
    ) -> AuthDecision {
        let decision = if allowed {
            AuthDecision::Allowed
        } else {
            AuthDecision::Unauthorized
        };
        let snapshot = {
            let mut state = self.state.lock().await;
            if now < state.failures.locked_until {
                return AuthDecision::TooManyRequests;
            }
            if allowed {
                if state.failures.failures == 0 && state.failures.locked_until == 0 {
                    return AuthDecision::Allowed;
                }
                state.failures.failures = 0;
                state.failures.locked_until = 0;
            } else {
                state.failures.failures = state.failures.failures.saturating_add(1);
                if state.failures.failures >= AUTH_MAX_FAILURES {
                    state.failures.failures = 0;
                    state.failures.locked_until = now.saturating_add(AUTH_COOLDOWN_SECS);
                }
            }
            state.revision = state.revision.wrapping_add(1);
            (state.failures.clone(), state.revision)
        };
        self.persist(snapshot.0, snapshot.1, layout).await;
        decision
    }

    async fn persist(&self, snapshot: AuthFailures, revision: u64, layout: &PathLayout) {
        let mut persisted = self.persisted.lock().await;
        if *persisted >= revision {
            return;
        }
        let path = state_path(layout);
        let layout = layout.clone();
        let result = tokio::task::spawn_blocking(move || snapshot.save(&layout)).await;
        match result {
            Ok(Ok(())) => {
                *persisted = revision;
            }
            Ok(Err(error)) => {
                tracing::warn!(%error, path = %path.display(), "failed to persist web auth state");
            }
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "failed to persist web auth state");
            }
        }
    }
}

fn state_path(layout: &PathLayout) -> PathBuf {
    layout.runtime_dir().join(AUTH_STATE_FILE)
}
