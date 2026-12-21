//! Typed failures raised by the wipe planner, guards, and executor.

use std::path::PathBuf;

use thiserror::Error;

/// Reasons a wipe can refuse to run or stop part way.
#[derive(Debug, Error)]
pub enum WipeError {
    /// Execution requires effective uid 0. `--dry-run` is always allowed.
    #[error("wipe must run as root (effective uid 0); re-run with sudo, or use --dry-run")]
    RootRequired,

    /// A delete target failed the canonical path safety assertions.
    #[error("refusing to delete unsafe path {}: {reason}", path.display())]
    UnsafePath {
        /// Rejected path.
        path: PathBuf,
        /// Human-readable reason the path is protected.
        reason: &'static str,
    },

    /// The operator typed a phrase that does not match the exact phrase.
    #[error("confirmation phrase mismatch: type exactly '{expected}'")]
    ConfirmationMismatch {
        /// Exact phrase required by the plan.
        expected: String,
    },

    /// `--confirm` was supplied without the final acknowledgment flag.
    #[error("--confirm requires --i-know-there-is-no-undo")]
    MissingAcknowledgement,

    /// The final acknowledgment flag was supplied without a confirmation phrase.
    #[error("--i-know-there-is-no-undo requires --confirm <PHRASE>")]
    MissingConfirmation,

    /// No confirmation was supplied and the prompt cannot read a terminal.
    #[error(
        "wipe needs an interactive terminal, or pass --confirm <PHRASE> with \
         --i-know-there-is-no-undo"
    )]
    NonInteractive,

    /// The operator declined the final interactive confirmation.
    #[error("wipe cancelled; nothing was deleted")]
    Cancelled,

    /// A prompt or message call failed.
    #[error("wipe prompt failed: {0}")]
    Prompt(#[from] anyhow::Error),
}
