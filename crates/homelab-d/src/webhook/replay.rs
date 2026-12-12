//! Bounded TTL cache that rejects replayed GitHub delivery ids.

use std::collections::HashMap;

/// Header carrying the unique GitHub delivery id.
pub const DELIVERY_HEADER: &str = "x-github-delivery";
/// Time a delivery id is remembered, in seconds.
pub const DELIVERY_TTL_SECS: u64 = 300;
/// Maximum number of delivery ids held at once.
pub const MAX_TRACKED_DELIVERIES: usize = 1_024;

#[derive(Debug, Default)]
pub struct DeliveryCache {
    seen: HashMap<String, u64>,
}

impl DeliveryCache {
    /// Records a delivery id, returning false when it was already seen.
    pub fn check_and_record(&mut self, id: &str, now: u64) -> bool {
        self.seen
            .retain(|_, seen| now.saturating_sub(*seen) < DELIVERY_TTL_SECS);
        if self.seen.contains_key(id) {
            return false;
        }
        if self.seen.len() >= MAX_TRACKED_DELIVERIES
            && let Some(oldest) = self
                .seen
                .iter()
                .min_by_key(|(_, seen)| **seen)
                .map(|(key, _)| key.clone())
        {
            self.seen.remove(&oldest);
        }
        self.seen.insert(id.to_owned(), now);
        true
    }

    /// Number of tracked delivery ids.
    #[must_use]
    pub fn len(&self) -> usize {
        self.seen.len()
    }

    /// Returns true when no delivery id is tracked.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }
}
