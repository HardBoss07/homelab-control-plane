use std::path::PathBuf;

use thiserror::Error;

/// Typed errors produced by the secrets, TOTP, and recovery bundle engine.
#[derive(Debug, Error)]
pub enum SecretsError {
    #[error("failed to encrypt secret data: {0}")]
    Encryption(String),

    #[error("failed to decrypt secret data: {0}")]
    Decryption(String),

    #[error("invalid or missing secret key: {0}")]
    MissingKey(String),

    #[error("invalid age identity: {0}")]
    InvalidIdentity(String),

    #[error("invalid TOTP code: {0}")]
    InvalidTotpCode(String),

    #[error("invalid TOTP seed: {0}")]
    InvalidTotpSeed(String),

    #[error("invalid environment key: {0}")]
    InvalidEnvKey(String),

    #[error("invalid recovery bundle: {0}")]
    InvalidBundle(String),

    #[error("failed to parse secret vault TOML: {0}")]
    TomlParse(#[from] toml::de::Error),

    #[error("failed to serialize secret vault TOML: {0}")]
    TomlSerialize(#[from] toml::ser::Error),

    #[error("filesystem operation failed at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// Convenience result alias for `hl-secrets`.
pub type SecretsResult<T> = Result<T, SecretsError>;
