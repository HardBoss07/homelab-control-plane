//! Warning tracker for the fail-closed Access console state.

use tokio::sync::Mutex;

use super::DaemonContext;

/// Remembers whether the admin console Access app was previously closed.
///
/// The reconcile loop uses this to warn exactly once per transition into the
/// empty-`access_emails` state instead of on every tick.
#[derive(Default)]
pub(super) struct AccessEmailsWarned(Mutex<bool>);

impl DaemonContext {
    /// Tracks the empty-access-emails warning so it fires only on transition.
    ///
    /// Pass whether the admin console Access app is currently closed (Cloudflare
    /// is configured and `access_emails` is empty). Returns true when the closed
    /// state is newly entered, so the reconcile loop logs one warning instead of
    /// repeating it every tick. Configuring emails again resets the state.
    pub async fn note_access_emails_state(&self, closed: bool) -> bool {
        let mut warned = self.access_emails_warned.0.lock().await;
        let fresh = closed && !*warned;
        *warned = closed;
        fresh
    }
}
