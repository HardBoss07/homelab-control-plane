//! Cross-crate domain constants shared by control plane binaries and libraries.

/// Tailscale CGNAT range accepted for the node address.
pub const TAILSCALE_CIDR: &str = "100.64.0.0/10";
/// First octet of the Tailscale CGNAT range.
pub const TAILSCALE_FIRST_OCTET: u8 = 100;
/// Minimum second octet of the Tailscale CGNAT range.
pub const TAILSCALE_SECOND_OCTET_MIN: u8 = 64;
/// Maximum second octet of the Tailscale CGNAT range.
pub const TAILSCALE_SECOND_OCTET_MAX: u8 = 127;

/// Binary mebibyte size in bytes.
pub const BYTES_PER_MIB: u64 = 1_048_576;
/// Binary gibibyte size in bytes.
pub const BYTES_PER_GIB: u64 = 1_073_741_824;

/// Minimum value length treated as a redactable secret.
pub const MIN_REDACTABLE_SECRET_LEN: usize = 3;
/// Random identifier and nonce length in bytes.
pub const RANDOM_ID_BYTES: usize = 16;

/// Git clone and fetch depth used for source inspection.
pub const SHALLOW_CLONE_DEPTH: &str = "1";

/// Default number of log lines returned to an operator.
pub const DEFAULT_LOG_LINES: usize = 200;
/// Maximum number of log lines returned in one response.
pub const MAX_LOG_LINES: usize = 5_000;

/// Fixed width of the stack name column in log output.
pub const STACK_COLUMN_WIDTH: usize = 12;
/// Fixed width of the severity column in log output.
pub const SEVERITY_COLUMN_WIDTH: usize = 5;
