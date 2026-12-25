//! Bounded, expiring web console auth session store.

use anyhow::Result;
use homelab_d::web::session_store::{
    MAX_SESSIONS, SESSION_ABSOLUTE_TTL_SECS, SESSION_IDLE_TTL_SECS, SESSION_TOKEN_LEN, SessionStore,
};

#[test]
fn session_tokens_are_opaque_hex_and_unique() {
    let mut store = SessionStore::default();
    let first = store.create(0);
    let second = store.create(1);
    assert_eq!(first.token.len(), SESSION_TOKEN_LEN);
    assert!(first.token.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_ne!(
        first.token.as_str(),
        second.token.as_str(),
        "session tokens must come from a CSPRNG"
    );
}

#[test]
fn lookup_refreshes_idle_and_returns_expiry_metadata() -> Result<()> {
    let mut store = SessionStore::default();
    let created = store.create(100);
    let token = created.token.clone();
    assert_eq!(created.info.created_at, 100);
    assert_eq!(created.info.last_seen, 100);
    assert_eq!(created.info.expires_at, 100 + SESSION_IDLE_TTL_SECS);

    let info = store
        .lookup(token.as_str(), 200)
        .ok_or_else(|| anyhow::anyhow!("live session must resolve"))?;
    assert_eq!(info.created_at, 100);
    assert_eq!(info.last_seen, 200);
    assert_eq!(info.expires_at, 200 + SESSION_IDLE_TTL_SECS);
    Ok(())
}

#[test]
fn idle_expiry_is_enforced_at_the_ttl_boundary() {
    let mut store = SessionStore::default();
    let alive = store.create(100);
    let doomed = store.create(100);
    assert!(
        store
            .lookup(alive.token.as_str(), 100 + SESSION_IDLE_TTL_SECS - 1)
            .is_some()
    );
    assert!(
        store
            .lookup(doomed.token.as_str(), 100 + SESSION_IDLE_TTL_SECS)
            .is_none(),
        "idle sessions must expire at the TTL boundary"
    );
}

#[test]
fn absolute_ttl_ends_sessions_despite_idle_refresh() {
    let mut store = SessionStore::default();
    let created = store.create(0);
    let token = created.token.clone();
    let step = SESSION_IDLE_TTL_SECS - 1;
    let mut now = step;
    for _ in 0..SESSION_ABSOLUTE_TTL_SECS / step {
        assert!(
            store.lookup(token.as_str(), now).is_some(),
            "idle refresh keeps the session under the absolute deadline"
        );
        now += step;
    }
    assert!(
        store.lookup(token.as_str(), now).is_none(),
        "the absolute TTL must end the session even with a fresh idle timer"
    );
}

#[test]
fn store_evicts_the_session_idle_the_longest_at_capacity() {
    let mut store = SessionStore::default();
    let mut tokens = Vec::new();
    for index in 0..MAX_SESSIONS {
        let created = store.create(index as u64);
        tokens.push(created.token.clone());
    }
    assert_eq!(store.len(), MAX_SESSIONS);

    let overflow = store.create(MAX_SESSIONS as u64);
    assert_eq!(store.len(), MAX_SESSIONS, "the cap must hold");
    assert!(
        store
            .lookup(tokens[0].as_str(), MAX_SESSIONS as u64)
            .is_none(),
        "the session idle the longest must be evicted"
    );
    assert!(
        store
            .lookup(tokens[1].as_str(), MAX_SESSIONS as u64)
            .is_some()
    );
    assert!(
        store
            .lookup(overflow.token.as_str(), MAX_SESSIONS as u64)
            .is_some()
    );
}

#[test]
fn delete_removes_a_live_session_once() {
    let mut store = SessionStore::default();
    let created = store.create(0);
    let token = created.token.clone();
    assert!(store.delete(token.as_str()));
    assert!(!store.delete(token.as_str()));
    assert!(store.lookup(token.as_str(), 0).is_none());
    assert_eq!(store.len(), 0);
    assert!(store.is_empty());
}

#[test]
fn sweep_reports_removed_expired_sessions() {
    let mut store = SessionStore::default();
    store.create(0);
    store.create(0);
    assert_eq!(store.sweep(SESSION_IDLE_TTL_SECS), 2);
    assert!(store.is_empty());
    assert_eq!(store.sweep(SESSION_IDLE_TTL_SECS), 0);
}

#[test]
fn malformed_and_unknown_tokens_miss() {
    let mut store = SessionStore::default();
    store.create(0);
    assert!(store.lookup("too-short", 0).is_none());
    assert!(store.lookup("", 0).is_none());
    assert!(!store.delete("too-short"));
    let unknown = "f".repeat(SESSION_TOKEN_LEN);
    assert!(store.lookup(&unknown, 0).is_none());
    assert!(!store.delete(&unknown));
}

#[test]
fn debug_output_never_renders_tokens() {
    let mut store = SessionStore::default();
    let created = store.create(0);
    let token = created.token.clone();
    let rendered = format!("{created:?}");
    assert!(
        !rendered.contains(token.as_str()),
        "debug output must never contain the raw token"
    );
    let store_rendered = format!("{store:?}");
    assert!(
        !store_rendered.contains(token.as_str()),
        "store debug output must never contain key material"
    );
}
