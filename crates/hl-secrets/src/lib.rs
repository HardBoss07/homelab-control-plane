//! Pure-Rust secret vaults, RFC 6238 TOTP gates, and scoped `.env` materialization.

pub mod bundle;
pub mod doctor;
pub mod env_guard;
pub mod env_writer;
pub mod error;
pub mod redact;
pub mod scoped;
pub mod service_env;
pub mod totp;
pub mod vault;
pub mod vault_model;

pub use bundle::{export_recovery_bundle, import_recovery_bundle};
pub use doctor::{vault_check, vault_pass_detail};
pub use env_guard::StackEnvGuard;
pub use env_writer::{
    escape_env_value, materialize_cf_dns_token, materialize_cf_dns_token_for_key, render_env_file,
    unescape_env_value,
};
pub use error::SecretsError;
pub use redact::{REDACTED, Redactor};
pub use scoped::{identity_path, load_identity, with_admin_secret, with_stack_secret, with_vault};
#[allow(deprecated)]
pub use service_env::{materialize_stack_env, materialize_stack_service_envs, remove_stack_env};
pub use totp::{
    TOTP_ACCOUNT, TOTP_ISSUER, TOTP_MAX_ATTEMPTS, TOTP_SEED_BYTES, TotpGuard, TotpSeed,
    canonical_totp_issuer, load_totp, store_totp,
};
pub use vault::{
    VaultIdentity, decrypt_with_identity, decrypt_with_passphrase, encrypt_with_identity,
    encrypt_with_passphrase, load_vault, load_vault_or_default, save_vault, vault_identity,
};
pub use vault_model::VaultData;
