//! Serialization lock for local ingress file writes.

use tokio::sync::Mutex;

use super::DaemonContext;

impl DaemonContext {
    /// Returns the lock that serializes local Traefik ingress writes.
    ///
    /// The scheduler reconcile pass and the operator apply handler both take
    /// this lock so concurrent `dynamic.yml` writes cannot race.
    pub(crate) fn ingress_lock(&self) -> &Mutex<()> {
        &self.ingress_lock
    }
}
