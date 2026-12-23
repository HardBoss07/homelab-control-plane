//! The web console step guard compares session snapshots that include the
//! in-memory secret fields serde skips, so a Back, edit, Forward cycle that
//! swaps a secret cannot slip a stale event past the Phase 3 check.

use hl_core::DEFAULT_CF_API_TOKEN_KEY;
use hl_wizard::{FlowData, WizardSession};
use homelab_d::clock::now_unix;
use zeroize::Zeroizing;

#[test]
fn wizard_snapshot_ignores_clock_ticks_but_detects_secret_swaps() {
    let mut session = WizardSession::start_init("snapshot-web-01", now_unix());
    let snapshot = session.clone();

    // The comparison never consults the clock: created_at is fixed at
    // creation, so an unchanged session still matches after more than a
    // second of wall time between snapshot and compare.
    std::thread::sleep(std::time::Duration::from_millis(1_100));
    assert!(
        session.snapshot_matches(&snapshot),
        "an unchanged session must match its snapshot across clock ticks"
    );

    // The journal skips secret fields, so a swap that leaves the
    // serialized form untouched must still invalidate the snapshot.
    if let FlowData::InitNode(data) = &mut session.data {
        data.cloudflare_credentials.insert(
            DEFAULT_CF_API_TOKEN_KEY.to_owned(),
            Zeroizing::new("rotated-token".to_owned()),
        );
    }
    assert!(
        !session.snapshot_matches(&snapshot),
        "a swapped skipped secret must invalidate the snapshot"
    );

    // Add-stack sessions compare their own skipped secret fields.
    let mut stack = WizardSession::start_add_stack("snapshot-web-02", now_unix());
    let stack_snapshot = stack.clone();
    if let FlowData::AddStack(data) = &mut stack.data {
        data.secrets
            .insert("API_KEY".to_owned(), Zeroizing::new("first".to_owned()));
    }
    assert!(!stack.snapshot_matches(&stack_snapshot));

    // A journaled field change, such as advancing the step, invalidates.
    stack.next_step += 1;
    assert!(!stack.snapshot_matches(&stack_snapshot));
}
