//! Bounded, expiring in-memory wizard sessions, pending TOTP seeds, and
//! server-generated admin credentials.

use std::collections::HashMap;

use hl_secrets::TotpSeed;
use hl_wizard::{WizardEngine, generate_secret};
use zeroize::Zeroizing;

/// Maximum number of simultaneously active wizard sessions.
pub const MAX_ACTIVE_SESSIONS: usize = 8;
/// Idle time after which a wizard session or pending seed is discarded.
pub const SESSION_TTL_SECS: u64 = 3_600;

#[derive(Debug)]
struct StoredEngine {
    engine: WizardEngine,
    touched: u64,
}

struct StoredSeed {
    seed: Zeroizing<Vec<u8>>,
    touched: u64,
}

/// Wizard sessions keyed by id with idle expiry and a hard capacity limit.
#[derive(Debug, Default)]
pub struct WizardSessions {
    entries: HashMap<String, StoredEngine>,
}

impl WizardSessions {
    /// Inserts a session, returning it back when the capacity is reached.
    pub fn insert(
        &mut self,
        id: String,
        engine: WizardEngine,
        now: u64,
    ) -> Result<(), Box<WizardEngine>> {
        self.evict(now);
        if self.entries.len() >= MAX_ACTIVE_SESSIONS {
            return Err(Box::new(engine));
        }
        self.entries.insert(
            id,
            StoredEngine {
                engine,
                touched: now,
            },
        );
        Ok(())
    }

    /// Returns true when a live session with this id is stored.
    pub fn contains(&mut self, id: &str, now: u64) -> bool {
        self.evict(now);
        self.entries.contains_key(id)
    }

    /// Returns a live session, refreshing its idle timer.
    pub fn get_mut(&mut self, id: &str, now: u64) -> Option<&mut WizardEngine> {
        self.evict(now);
        self.entries.get_mut(id).map(|stored| {
            stored.touched = now;
            &mut stored.engine
        })
    }

    /// Returns live session ids after evicting expired entries.
    pub fn active_ids(&mut self, now: u64) -> Vec<String> {
        self.evict(now);
        self.entries.keys().cloned().collect()
    }

    /// Removes and returns a session.
    pub fn remove(&mut self, id: &str) -> Option<WizardEngine> {
        self.entries.remove(id).map(|stored| stored.engine)
    }

    /// Number of live sessions after the caller last evicted expired entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns true when no live session is stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn evict(&mut self, now: u64) {
        self.entries
            .retain(|_, stored| now.saturating_sub(stored.touched) < SESSION_TTL_SECS);
    }
}

/// Pending TOTP seeds kept in zeroizing memory with idle expiry and a cap.
#[derive(Default)]
pub struct TotpSeeds {
    entries: HashMap<String, StoredSeed>,
}

impl std::fmt::Debug for TotpSeeds {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TotpSeeds")
            .field("entries", &self.entries.len())
            .finish()
    }
}

impl TotpSeeds {
    /// Returns the seed for a session, generating one on first use.
    pub fn get_or_create(&mut self, id: &str, now: u64) -> Zeroizing<Vec<u8>> {
        self.evict(now);
        if !self.entries.contains_key(id)
            && self.entries.len() >= MAX_ACTIVE_SESSIONS
            && let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, stored)| stored.touched)
                .map(|(key, _)| key.clone())
        {
            self.entries.remove(&oldest);
        }
        let stored = self
            .entries
            .entry(id.to_owned())
            .or_insert_with(|| StoredSeed {
                seed: Zeroizing::new(TotpSeed::generate().secret_bytes().to_vec()),
                touched: now,
            });
        stored.touched = now;
        stored.seed.clone()
    }

    /// Discards a pending seed.
    pub fn remove(&mut self, id: &str) {
        self.entries.remove(id);
    }

    /// Number of live seeds after the caller last evicted expired entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns true when no live seed is stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn evict(&mut self, now: u64) {
        self.entries
            .retain(|_, stored| now.saturating_sub(stored.touched) < SESSION_TTL_SECS);
    }
}

/// A generated admin credential pair held in zeroizing memory.
#[derive(Clone)]
pub struct AdminSecretPair {
    pub web_api_token: Zeroizing<String>,
    pub webhook_secret: Zeroizing<String>,
}

impl std::fmt::Debug for AdminSecretPair {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never render the secret values, even in debug output.
        formatter
            .debug_struct("AdminSecretPair")
            .finish_non_exhaustive()
    }
}

struct StoredSecrets {
    web_api_token: Zeroizing<String>,
    webhook_secret: Zeroizing<String>,
    touched: u64,
}

/// Server-generated admin credentials keyed by session id with idle expiry
/// and a hard capacity limit. Values stay in memory until commit or abort
/// and never reach the wizard journal or any log.
#[derive(Default)]
pub struct AdminSecrets {
    entries: HashMap<String, StoredSecrets>,
}

impl std::fmt::Debug for AdminSecrets {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AdminSecrets")
            .field("entries", &self.entries.len())
            .finish()
    }
}

impl AdminSecrets {
    /// Returns the generated pair for a session, generating one on first use.
    pub fn get_or_create(&mut self, id: &str, now: u64) -> AdminSecretPair {
        self.evict(now);
        if !self.entries.contains_key(id)
            && self.entries.len() >= MAX_ACTIVE_SESSIONS
            && let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, stored)| stored.touched)
                .map(|(key, _)| key.clone())
        {
            self.entries.remove(&oldest);
        }
        let stored = self
            .entries
            .entry(id.to_owned())
            .or_insert_with(|| StoredSecrets {
                web_api_token: Zeroizing::new(generate_secret(32)),
                webhook_secret: Zeroizing::new(generate_secret(32)),
                touched: now,
            });
        stored.touched = now;
        AdminSecretPair {
            web_api_token: stored.web_api_token.clone(),
            webhook_secret: stored.webhook_secret.clone(),
        }
    }

    /// Discards a generated pair.
    pub fn remove(&mut self, id: &str) {
        self.entries.remove(id);
    }

    /// Number of live pairs after the caller last evicted expired entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns true when no live pair is stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn evict(&mut self, now: u64) {
        self.entries
            .retain(|_, stored| now.saturating_sub(stored.touched) < SESSION_TTL_SECS);
    }
}
