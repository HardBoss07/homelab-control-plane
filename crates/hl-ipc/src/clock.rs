//! Wall-clock helper shared by the daemon, CLI, and MCP server.

use std::time::{SystemTime, UNIX_EPOCH};

/// Returns the current Unix timestamp in whole seconds, or `0` on clock error.
#[must_use]
pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}
