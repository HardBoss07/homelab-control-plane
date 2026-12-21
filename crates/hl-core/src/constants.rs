//! Cross-crate domain constants shared by control plane binaries and libraries.

/// Tailscale CGNAT range accepted for the node address.
pub const TAILSCALE_CIDR: &str = "100.64.0.0/10";
/// First octet of the Tailscale CGNAT range.
pub const TAILSCALE_FIRST_OCTET: u8 = 100;
/// Minimum second octet of the Tailscale CGNAT range.
pub const TAILSCALE_SECOND_OCTET_MIN: u8 = 64;
/// Maximum second octet of the Tailscale CGNAT range.
pub const TAILSCALE_SECOND_OCTET_MAX: u8 = 127;

/// Port of the operator web console served by `homelab-d`.
pub const WEB_CONSOLE_PORT: u16 = 8443;

/// Default vault key name holding the Cloudflare API token.
pub const DEFAULT_CF_API_TOKEN_KEY: &str = "CF_API_TOKEN";
/// Default vault key name holding the Cloudflare account identifier.
pub const DEFAULT_CF_ACCOUNT_ID_KEY: &str = "CF_ACCOUNT_ID";
/// Default vault key name holding the Cloudflare zone identifier.
pub const DEFAULT_CF_ZONE_ID_KEY: &str = "CF_ZONE_ID";
/// Default vault key name holding the Cloudflare tunnel identifier.
pub const DEFAULT_CF_TUNNEL_ID_KEY: &str = "CF_TUNNEL_ID";

/// Vault key name holding the GitHub webhook shared secret.
pub const GITHUB_WEBHOOK_SECRET_KEY: &str = "GITHUB_WEBHOOK_SECRET";
/// Vault key name holding the operator web console API token.
pub const WEB_API_TOKEN_KEY: &str = "WEB_API_TOKEN";

/// Name of the service account that owns the control plane runtime files.
pub const HOMELAB_USER: &str = "homelab";

/// Name of the shared external Docker network used by the reverse proxy.
pub const PROXY_NETWORK: &str = "proxy-net";

/// File name of the generated Compose override layered onto the upstream file.
pub const COMPOSE_OVERRIDE_FILE_NAME: &str = "compose.override.yml";
/// File name of the generated standalone Compose file.
pub const COMPOSE_STANDALONE_FILE_NAME: &str = "compose.yml";
/// Flags appended to `docker compose up` by every boot path.
pub const COMPOSE_UP_FLAGS: &[&str] = &["-d", "--remove-orphans"];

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
/// Maximum length of a bounded log or journal search pattern.
pub const MAX_LOG_SEARCH_LEN: usize = 256;
/// Minimum length of a validated log time window value.
pub const MIN_LOG_WINDOW_LEN: usize = 10;
/// Maximum length of a validated log time window value.
pub const MAX_LOG_WINDOW_LEN: usize = 64;

/// Size cap of the control-plane event journal before it rotates.
pub const JOURNAL_MAX_BYTES: u64 = 50 * BYTES_PER_MIB;
/// File name of the control-plane event journal.
pub const JOURNAL_FILE_NAME: &str = "events.jsonl";
/// Suffix of the single retained journal archive.
pub const JOURNAL_ARCHIVE_SUFFIX: &str = ".1";

/// Fixed width of the stack name column in log output.
pub const STACK_COLUMN_WIDTH: usize = 12;
/// Fixed width of the severity column in log output.
pub const SEVERITY_COLUMN_WIDTH: usize = 5;
