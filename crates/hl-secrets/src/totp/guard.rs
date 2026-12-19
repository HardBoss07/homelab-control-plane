//! TOTP replay and failure-lockout state, optionally persisted to disk.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use hl_core::{PathLayout, atomic_write_str};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{TOTP_STEP_SECONDS, TotpSeed};
use crate::error::{SecretsError, SecretsResult};

/// Number of failed attempts before a temporary lockout.
pub const TOTP_MAX_ATTEMPTS: u32 = 5;
/// Lockout duration after repeated failures, in seconds.
pub const TOTP_LOCKOUT_SECONDS: u64 = 60;

#[derive(Debug, Default, Serialize, Deserialize)]
struct GuardState {
    used: HashMap<String, u64>,
    failures: u32,
    locked_until: u64,
}

/// Tracks accepted codes and failed attempts to block replay and brute force.
#[derive(Debug, Default)]
pub struct TotpGuard {
    state: Mutex<GuardState>,
    path: Option<PathBuf>,
}

impl TotpGuard {
    /// Loads persisted guard state so lockouts survive a daemon restart.
    ///
    /// A missing guard file starts with empty state. A corrupt or unreadable
    /// guard file also starts with empty state to preserve availability, but
    /// the condition is logged because any prior lockouts are discarded.
    #[must_use]
    pub fn load(layout: &PathLayout) -> Self {
        let path = layout.runtime_dir().join("totp_guard.toml");
        let state = match std::fs::read_to_string(&path) {
            Ok(text) => match toml::from_str(&text) {
                Ok(state) => state,
                Err(error) => {
                    tracing::warn!(
                        %error,
                        path = %path.display(),
                        "totp_guard.toml is corrupt; starting with empty guard state"
                    );
                    GuardState::default()
                }
            },
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => GuardState::default(),
            Err(source) => {
                tracing::warn!(
                    %source,
                    path = %path.display(),
                    "totp_guard.toml could not be read; starting with empty guard state"
                );
                GuardState::default()
            }
        };
        Self {
            state: Mutex::new(state),
            path: Some(path),
        }
    }

    /// Keys replay state by credential fingerprint and 30-second time step.
    #[must_use]
    pub fn replay_key(seed: &TotpSeed, unix_time: u64) -> String {
        Self::replay_key_step(seed, unix_time / TOTP_STEP_SECONDS)
    }

    fn replay_key_step(seed: &TotpSeed, step: u64) -> String {
        let fingerprint = format!("{:x}", Sha256::digest(seed.secret_bytes()));
        format!("{fingerprint}:{step}")
    }

    /// Verifies a code once, rejecting replays and enforcing a failure lockout.
    pub fn verify(
        &self,
        seed: &TotpSeed,
        issuer: &str,
        account: &str,
        code: &str,
        unix_time: u64,
    ) -> SecretsResult<()> {
        {
            let state = self.lock();
            if unix_time < state.locked_until {
                return Err(SecretsError::InvalidTotpCode(format!(
                    "too many failed attempts; retry after {}",
                    state.locked_until
                )));
            }
        }
        let result = seed.verify_code_step(issuer, account, code, unix_time);
        let mut state = self.lock();
        match result {
            Ok(step) => {
                state
                    .used
                    .retain(|_, seen| unix_time.saturating_sub(*seen) < TOTP_LOCKOUT_SECONDS);
                let key = Self::replay_key_step(seed, step);
                if state.used.contains_key(&key) {
                    return Err(SecretsError::InvalidTotpCode(
                        "code was already used".to_owned(),
                    ));
                }
                state.used.insert(key, unix_time);
                state.failures = 0;
                self.persist(&state);
                Ok(())
            }
            Err(error) => {
                state.failures = state.failures.saturating_add(1);
                if state.failures >= TOTP_MAX_ATTEMPTS {
                    state.failures = 0;
                    state.locked_until = unix_time.saturating_add(TOTP_LOCKOUT_SECONDS);
                }
                self.persist(&state);
                Err(error)
            }
        }
    }

    fn persist(&self, state: &GuardState) {
        // Best effort: a failed write keeps the in-memory lockout in force.
        let Some(path) = &self.path else {
            return;
        };
        if let Ok(text) = toml::to_string(state) {
            let _ = atomic_write_str(path, &text);
        }
    }

    fn lock(&self) -> MutexGuard<'_, GuardState> {
        match self.state.lock() {
            Ok(state) => state,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}
