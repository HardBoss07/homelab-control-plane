//! UI-agnostic crash-safe wizard state machine for node init and stack onboarding.

pub mod commit;
pub mod data;
pub mod engine;
pub mod error;
pub mod events;
pub mod flows;
pub mod gates;
pub mod journal;
pub mod session;
pub mod source;
pub mod steps;
mod temp_secrets;

pub use commit::{CommitReport, commit_session};
pub use data::{AddStackData, FlowData, NodeInitData, SecretValues, wrap_secrets};
pub use engine::WizardEngine;
pub use error::{WizardError, WizardResult};
pub use events::{StepOutcome, WizardEvent};
pub use gates::{
    REQUIRED_CLOUDFLARE_KEYS, exposure_requires_cloudflare, generate_secret,
    map_contains_cloudflare, missing_cloudflare_keys, secrets_contain_cloudflare,
    vault_has_cloudflare,
};
pub use journal::{
    PendingTransaction, WIZARD_TRANSACTION_TTL_SECS, delete_session_journal, discard_transaction,
    journal_path, list_pending_transactions, prune_expired_transactions,
    prune_expired_transactions_except, resume_transaction, save_session,
};
pub use session::WizardSession;
pub use source::{ensure_git_checkout, inspected};
pub use steps::{ADD_STACK_STEPS, INIT_NODE_STEPS, WizardStep};

/// Re-exported from `hl-secrets` so every entry point shares one TOTP label.
pub use hl_secrets::{TOTP_ACCOUNT, TOTP_ISSUER};
