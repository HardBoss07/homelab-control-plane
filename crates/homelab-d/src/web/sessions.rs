//! Bounded, expiring in-memory wizard sessions and pending TOTP seeds.

use std::collections::HashMap;

use hl_secrets::TotpSeed;
use hl_wizard::WizardEngine;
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
