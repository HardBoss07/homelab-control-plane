use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;

/// Returns the current Unix timestamp in whole seconds, or `0` on clock error.
#[must_use]
pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}

/// Injectable wall clock so health-gate windows run without real sleeps in tests.
#[async_trait]
pub trait Clock: Send + Sync + std::fmt::Debug {
    /// Waits for the given duration.
    async fn sleep(&self, duration: Duration);

    /// Returns the current Unix timestamp in whole seconds.
    fn now_unix(&self) -> u64;
}

/// Production clock backed by Tokio timers and the system time.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

#[async_trait]
impl Clock for SystemClock {
    async fn sleep(&self, duration: Duration) {
        tokio::time::sleep(duration).await;
    }

    fn now_unix(&self) -> u64 {
        now_unix()
    }
}
