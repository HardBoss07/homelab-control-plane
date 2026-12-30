//! Core domain models, manifest validation, filesystem layout, and atomic I/O.

pub mod constants;
pub mod error;
pub mod fnv;
pub mod fs_atomic;
pub mod git;
pub mod host;
pub mod layout;
pub mod manifest;
pub mod mode;
pub mod ownership;
pub mod rolling_tail;
pub mod safe_open;
pub mod shell;
pub mod terminal_config;
pub mod validation;

pub use constants::{
    BYTES_PER_GIB, BYTES_PER_MIB, COMPOSE_OVERRIDE_FILE_NAME, COMPOSE_STANDALONE_FILE_NAME,
    COMPOSE_UP_FLAGS, CORE_INGRESS_CLOUDFLARED_SERVICE, CORE_INGRESS_PROJECT,
    CORE_INGRESS_TRAEFIK_SERVICE, DEFAULT_CF_ACCOUNT_ID_KEY, DEFAULT_CF_API_TOKEN_KEY,
    DEFAULT_CF_TUNNEL_ID_KEY, DEFAULT_CF_ZONE_ID_KEY, DEFAULT_LOG_LINES, GITHUB_WEBHOOK_SECRET_KEY,
    HOMELAB_USER, JOURNAL_ARCHIVE_SUFFIX, JOURNAL_FILE_NAME, JOURNAL_MAX_BYTES, MAX_LOG_LINES,
    MAX_LOG_SEARCH_LEN, MAX_LOG_WINDOW_LEN, MIN_LOG_WINDOW_LEN, MIN_REDACTABLE_SECRET_LEN,
    PROXY_NETWORK, QUIC_UDP_RMEM_MAX_KIB, RANDOM_ID_BYTES, RESTIC_DROPIN, SEVERITY_COLUMN_WIDTH,
    SHALLOW_CLONE_DEPTH, STACK_COLUMN_WIDTH, TAILSCALE_CIDR, TAILSCALE_FIRST_OCTET,
    TAILSCALE_SECOND_OCTET_MAX, TAILSCALE_SECOND_OCTET_MIN, WEB_API_TOKEN_KEY, WEB_CONSOLE_PORT,
    core_ingress_container_name,
};
pub use error::CoreError;
pub use fnv::fnv1a_64;
pub use fs_atomic::{
    atomic_write, atomic_write_secret, atomic_write_secret_unmanaged, atomic_write_str,
    atomic_write_unmanaged, previous_path, sha256_hex,
};
pub use git::{is_object_id, validate_revision};
pub use host::{homelab_uid_gid, homelab_uid_gid_with, process_is_root, user_uid_gid};
pub use layout::{
    ACME_FILE_MODE, DEFAULT_RUNTIME_ENV_DIR, LOGS_DIR_MODE, PathLayout, RUNTIME_ENV_DIR_MODE,
    SECRETS_DIR_MODE, TRANSACTIONS_DIR_MODE,
};
pub use manifest::Manifest;
pub use manifest::load_manifest;
pub use manifest::route::{Exposure, RouteConfig};
pub use manifest::stack::{
    BuildMode, SourceType, StackBackupConfig, StackConfig, UpdateMode, UpdatePolicy, VolumeMapping,
};
pub use manifest::{
    BackupConfig, DEFAULT_RECONCILE_INTERVAL_SECS, IngressConfig, NodeConfig, is_valid_stack_name,
};
pub use mode::check_mode;
pub use ownership::{chown_handoff, create_dir_handoff, handoff_owner, handoff_tree};
pub use rolling_tail::{ROLLING_TAIL_LIMIT_BYTES, read_bounded_tail};
pub use safe_open::open_no_follow;
pub use shell::{restic_prepare_commands, shell_quote};
pub use terminal_config::{
    BADGE_FAIL, BADGE_PASS, BADGE_SKIP, BADGE_WARN, BOX_EMPTY, BOX_FULL, CHECK, CONNECTOR, CROSS,
    CURSOR, MARK_ADDED, MARK_CHANGED, MARK_REMOVED, MASK, MIN_RAIL_COLUMNS, PROMPT, RESET, RULE,
    RULE_WIDTH, Role, SEVERITY_DEBUG, SEVERITY_ERROR, SEVERITY_INFO, SEVERITY_TRACE, SEVERITY_WARN,
    STACK_PALETTE, TAG_DEFAULT, TAG_HINT, TAG_RECOMMENDED, TIMESTAMP_COLOR, color_enabled,
    ghost_terminal, paint, rail_enabled, rule, sgr_code, stack_palette, stderr_color_enabled,
    stdout_color_enabled, supports_256_color,
};
