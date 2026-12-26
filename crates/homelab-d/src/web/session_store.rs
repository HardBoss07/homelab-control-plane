//! Bounded, expiring in-memory web console sessions.
//!
//! Sessions are keyed by the SHA-256 hash of an opaque 256-bit CSPRNG token,
//! so the store never holds a usable token, not even in a memory dump. The
//! raw token is handed to the caller exactly once at creation inside a
//! zeroizing wrapper. This module never logs tokens, never writes them to
//! disk, and has no cookie knowledge; callers decide how a token travels.

use std::collections::HashMap;

use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// Random bytes backing an opaque session token.
pub const SESSION_TOKEN_BYTES: usize = 32;
/// Length of the hex-encoded opaque session token handed to clients.
pub const SESSION_TOKEN_LEN: usize = SESSION_TOKEN_BYTES * 2;
/// Maximum number of sessions held at once.
pub const MAX_SESSIONS: usize = 64;
/// Idle time after which a session is discarded, in seconds (30 minutes).
pub const SESSION_IDLE_TTL_SECS: u64 = 1_800;
/// Absolute session lifetime regardless of activity, in seconds (12 hours).
pub const SESSION_ABSOLUTE_TTL_SECS: u64 = 43_200;

/// Expiry metadata for a session, in whole Unix seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionInfo {
    /// Session creation time.
    pub created_at: u64,
    /// Time of the most recent active lookup.
    pub last_seen: u64,
    /// The earlier of the idle and absolute deadlines.
    pub expires_at: u64,
}

/// A freshly created session: the opaque token plus its expiry metadata.
///
/// The token is meant to be handed to the client exactly once, for example
/// as a `Set-Cookie` value, and then dropped, at which point the wrapper
/// zeroizes it. Never log, store, or persist the raw token.
pub struct CreatedSession {
    /// Opaque hex token; the only copy the server ever holds.
    pub token: Zeroizing<String>,
    /// Expiry metadata at creation time.
    pub info: SessionInfo,
}

impl std::fmt::Debug for CreatedSession {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never render the raw token, even in debug output.
        formatter
            .debug_struct("CreatedSession")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct StoredSession {
    created_at: u64,
    last_seen: u64,
}

/// In-memory session store keyed by the SHA-256 hash of the opaque token.
#[derive(Default)]
pub struct SessionStore {
    entries: HashMap<[u8; SESSION_TOKEN_BYTES], StoredSession>,
}

impl std::fmt::Debug for SessionStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Expose only the entry count, never key material.
        formatter
            .debug_struct("SessionStore")
            .field("entries", &self.entries.len())
            .finish()
    }
}

impl SessionStore {
    /// Creates a session and returns its opaque token plus expiry metadata.
    ///
    /// Expired entries are swept first. When the store is at capacity the
    /// session idle the longest is evicted, so `MAX_SESSIONS` always holds.
    pub fn create(&mut self, now: u64) -> CreatedSession {
        self.sweep(now);
        if self.entries.len() >= MAX_SESSIONS {
            self.evict_oldest();
        }
        let mut raw = Zeroizing::new([0u8; SESSION_TOKEN_BYTES]);
        rand::fill(&mut raw[..]);
        let token = Zeroizing::new(hex::encode(&raw[..]));
        let info = SessionInfo {
            created_at: now,
            last_seen: now,
            expires_at: deadline(now, now),
        };
        self.entries.insert(
            token_key(token.as_str()),
            StoredSession {
                created_at: now,
                last_seen: now,
            },
        );
        CreatedSession { token, info }
    }

    /// Looks up a live session for an active, user-initiated request,
    /// refreshing its idle timer and sweeping expired entries. Returns `None`
    /// for unknown or expired tokens.
    pub fn lookup(&mut self, token: &str, now: u64) -> Option<SessionInfo> {
        if token.len() != SESSION_TOKEN_LEN {
            return None;
        }
        self.sweep(now);
        let stored = self.entries.get_mut(&token_key(token))?;
        stored.last_seen = now;
        Some(SessionInfo {
            created_at: stored.created_at,
            last_seen: stored.last_seen,
            expires_at: deadline(stored.last_seen, stored.created_at),
        })
    }

    /// Looks up a live session for a passive background poll without moving
    /// the idle deadline. Expired entries are still swept.
    pub fn lookup_passive(&mut self, token: &str, now: u64) -> Option<SessionInfo> {
        if token.len() != SESSION_TOKEN_LEN {
            return None;
        }
        self.sweep(now);
        let stored = self.entries.get(&token_key(token))?;
        Some(SessionInfo {
            created_at: stored.created_at,
            last_seen: stored.last_seen,
            expires_at: deadline(stored.last_seen, stored.created_at),
        })
    }

    /// Removes a session. Returns true when a live entry existed.
    pub fn delete(&mut self, token: &str) -> bool {
        if token.len() != SESSION_TOKEN_LEN {
            return false;
        }
        self.entries.remove(&token_key(token)).is_some()
    }

    /// Drops every session past its idle or absolute deadline and returns
    /// how many entries were removed.
    pub fn sweep(&mut self, now: u64) -> usize {
        let before = self.entries.len();
        self.entries.retain(|_, stored| {
            now.saturating_sub(stored.last_seen) < SESSION_IDLE_TTL_SECS
                && now.saturating_sub(stored.created_at) < SESSION_ABSOLUTE_TTL_SECS
        });
        before.saturating_sub(self.entries.len())
    }

    /// Number of live sessions after the caller last swept expired entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns true when no session is stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn evict_oldest(&mut self) {
        if let Some(oldest) = self
            .entries
            .iter()
            .min_by_key(|(_, stored)| stored.last_seen)
            .map(|(key, _)| *key)
        {
            self.entries.remove(&oldest);
        }
    }
}

/// SHA-256 of the opaque token, used as the store key.
fn token_key(opaque: &str) -> [u8; SESSION_TOKEN_BYTES] {
    Sha256::digest(opaque.as_bytes()).into()
}

/// The earlier of the idle and absolute deadlines, saturating at `u64::MAX`.
fn deadline(last_seen: u64, created_at: u64) -> u64 {
    let idle = last_seen.saturating_add(SESSION_IDLE_TTL_SECS);
    let absolute = created_at.saturating_add(SESSION_ABSOLUTE_TTL_SECS);
    idle.min(absolute)
}
