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
pub mod steps;

pub use commit::commit_session;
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
    PendingTransaction, delete_session_journal, discard_transaction, journal_path,
    list_pending_transactions, resume_transaction, save_session,
};
pub use session::WizardSession;
pub use steps::{ADD_STACK_STEPS, INIT_NODE_STEPS, WizardStep};

/// TOTP issuer label shown in authenticator applications.
pub const TOTP_ISSUER: &str = "Homelab Control Plane";
/// TOTP account label shown in authenticator applications.
pub const TOTP_ACCOUNT: &str = "admin";
