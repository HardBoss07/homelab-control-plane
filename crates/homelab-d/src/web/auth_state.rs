//! Persistent bearer failure counters so a restart cannot clear a cooldown.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use hl_core::{PathLayout, atomic_write_secret};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use super::{AUTH_COOLDOWN_SECS, AUTH_MAX_FAILURES};

const AUTH_STATE_FILE: &str = "web-auth.json";
/// Ceiling for a monotonic lock anchor. Real locks are at most
/// `AUTH_COOLDOWN_SECS` ahead, so clamping here keeps every legitimate lock
/// while preventing a corrupt `locked_until` from overflowing `Instant`.
const MAX_LOCK_ANCHOR_SECS: u64 = 24 * 60 * 60;

/// Outcome of one bearer auth attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AuthDecision {
    Allowed,
    Unauthorized,
    TooManyRequests,
}

/// Additive persistence-freshness signal for the loopback health probe.
#[derive(Debug, Clone, Copy, Serialize)]
pub(crate) struct AuthPersistenceStatus {
    /// True while the persisted revision lags the in-memory revision or the
    /// most recent persistence write failed. Clears once persistence catches
    /// up and no write has failed since.
    pub(crate) lagging: bool,
    /// True when the most recent persistence write failed.
    pub(crate) last_write_failed: bool,
    /// Revision of the most recent auth attempt recorded in memory.
    pub(crate) current_revision: u64,
    /// Last revision successfully written to web-auth.json.
    pub(crate) persisted_revision: u64,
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

    /// Writes with restrictive 0600 permissions: auth state lives in the
    /// runtime directory and should stay readable by the daemon only.
    fn save(&self, layout: &PathLayout) -> Result<(), String> {
        let path = state_path(layout);
        let text = serde_json::to_string(self).map_err(|error| error.to_string())?;
        atomic_write_secret(&path, text.as_bytes()).map_err(|error| error.to_string())
    }
}

#[derive(Debug, Default)]
struct VersionedAuthFailures {
    failures: AuthFailures,
    revision: u64,
    /// Monotonic mirror of `locked_until` so the in-memory cooldown decision
    /// ignores wall-clock jumps; the persisted value stays unix seconds.
    lock_until_mono: Option<Instant>,
}

#[derive(Debug, Default)]
struct PersistedState {
    revision: u64,
    last_write_failed: bool,
    /// Highest revision whose write failed and that no later success covers.
    last_failed_revision: Option<u64>,
}

/// Serialized auth state with version-guarded out-of-lock persistence.
#[derive(Debug)]
pub(crate) struct AuthFailureStore {
    state: Mutex<VersionedAuthFailures>,
    persisted: Mutex<PersistedState>,
}

impl AuthFailureStore {
    pub(crate) fn load(layout: &PathLayout) -> Self {
        let failures = AuthFailures::load(layout);
        // Anchor any persisted lock to a monotonic deadline at load time so a
        // wall-clock jump after startup cannot distort the cooldown. The
        // remaining duration is clamped so a corrupt `locked_until` such as
        // `u64::MAX` can never overflow the monotonic clock: the account stays
        // locked for the ceiling instead of panicking or silently unlocking.
        let lock_until_mono = match failures.locked_until {
            0 => None,
            locked => {
                let remaining = locked.saturating_sub(crate::clock::now_unix());
                (remaining > 0).then(|| {
                    let now = Instant::now();
                    let anchor = remaining.min(MAX_LOCK_ANCHOR_SECS);
                    now.checked_add(Duration::from_secs(anchor))
                        .or_else(|| now.checked_add(Duration::from_secs(1)))
                        // Both adds only fail when the monotonic clock sits at
                        // its representational limit, where no future deadline
                        // exists and `now` is the only non-panicking choice.
                        .unwrap_or(now)
                })
            }
        };
        Self {
            state: Mutex::new(VersionedAuthFailures {
                failures,
                revision: 0,
                lock_until_mono,
            }),
            persisted: Mutex::new(PersistedState::default()),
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
            if state
                .lock_until_mono
                .is_some_and(|deadline| Instant::now() < deadline)
            {
                return AuthDecision::TooManyRequests;
            }
            if allowed {
                if state.failures.failures == 0 && state.failures.locked_until == 0 {
                    return AuthDecision::Allowed;
                }
                state.failures.failures = 0;
                state.failures.locked_until = 0;
                state.lock_until_mono = None;
            } else {
                state.failures.failures = state.failures.failures.saturating_add(1);
                if state.failures.failures >= AUTH_MAX_FAILURES {
                    state.failures.failures = 0;
                    state.failures.locked_until = now.saturating_add(AUTH_COOLDOWN_SECS);
                    state.lock_until_mono =
                        Some(Instant::now() + Duration::from_secs(AUTH_COOLDOWN_SECS));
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
        if persisted.revision >= revision {
            return;
        }
        let path = state_path(layout);
        let layout = layout.clone();
        let outcome = match tokio::task::spawn_blocking(move || snapshot.save(&layout)).await {
            Ok(saved) => saved,
            Err(error) => Err(error.to_string()),
        };
        match outcome {
            Ok(()) => {
                persisted.revision = revision;
                // A stale lower revision that lands after a higher revision
                // failed must not clear the failure signal: only a success at
                // or above the failed revision covers the failed write.
                if persisted
                    .last_failed_revision
                    .is_none_or(|failed| revision >= failed)
                {
                    persisted.last_write_failed = false;
                    persisted.last_failed_revision = None;
                }
            }
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "failed to persist web auth state");
                persisted.last_write_failed = true;
                persisted.last_failed_revision = Some(
                    persisted
                        .last_failed_revision
                        .map_or(revision, |failed| failed.max(revision)),
                );
            }
        }
    }

    /// Additive lag signal: persists under both mutexes, which are never held
    /// in the opposite order elsewhere, so this cannot deadlock with persist.
    pub(crate) async fn persistence_status(&self) -> AuthPersistenceStatus {
        let current_revision = self.state.lock().await.revision;
        let persisted = self.persisted.lock().await;
        AuthPersistenceStatus {
            lagging: persisted.last_write_failed || persisted.revision < current_revision,
            last_write_failed: persisted.last_write_failed,
            current_revision,
            persisted_revision: persisted.revision,
        }
    }
}

fn state_path(layout: &PathLayout) -> PathBuf {
    layout.runtime_dir().join(AUTH_STATE_FILE)
}
