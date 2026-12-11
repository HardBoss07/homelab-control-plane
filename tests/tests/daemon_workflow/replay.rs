//! Webhook delivery replay cache bounds and expiry.

use homelab_d::webhook::replay::{
    DELIVERY_TTL_SECS, DeliveryCache, MAX_TRACKED_DELIVERIES,
};

#[test]
fn delivery_cache_rejects_replays_and_expires_entries() {
    let mut cache = DeliveryCache::default();
    assert!(cache.check_and_record("delivery-a", 0));
    assert!(!cache.check_and_record("delivery-a", 0));
    assert!(cache.check_and_record("delivery-a", DELIVERY_TTL_SECS));
}

#[test]
fn delivery_cache_stays_bounded() {
    let mut cache = DeliveryCache::default();
    for index in 0..MAX_TRACKED_DELIVERIES + 32 {
        assert!(cache.check_and_record(&format!("delivery-{index}"), 0));
    }
    assert_eq!(cache.len(), MAX_TRACKED_DELIVERIES);
}
