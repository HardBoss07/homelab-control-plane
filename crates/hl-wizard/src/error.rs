use std::path::PathBuf;

use thiserror::Error;

/// Typed errors produced by wizard state transitions, journals, gates, and commits.
#[derive(Debug, Error)]
pub enum WizardError {
    #[error("invalid wizard transition: {0}")]
    InvalidTransition(String),

    #[error("wizard validation failed: {0}")]
    Validation(String),

    #[error("missing prerequisite: {0}")]
    MissingPrerequisite(String),

    #[error("wizard session is incomplete: step {0} has not been answered")]
    IncompleteSession(usize),

    #[error("failed to read or write wizard journal at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to parse wizard journal: {0}")]
    JournalParse(#[from] serde_json::Error),

    #[error(transparent)]
    Core(#[from] hl_core::CoreError),

    #[error(transparent)]
    Secrets(#[from] hl_secrets::SecretsError),

    #[error(transparent)]
    Inspect(#[from] hl_inspect::InspectError),
}

/// Convenience result alias for `hl-wizard`.
pub type WizardResult<T> = Result<T, WizardError>;
