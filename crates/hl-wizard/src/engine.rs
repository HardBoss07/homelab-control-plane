use std::path::Path;

use hl_core::PathLayout;
use hl_secrets::{VaultData, VaultIdentity};

use crate::commit::commit_session;
use crate::error::WizardResult;
use crate::events::{StepOutcome, WizardEvent};
use crate::journal::{discard_transaction, journal_path, resume_transaction, save_session};
use crate::session::WizardSession;

/// Persistence-aware wizard driver that journals every state transition.
#[derive(Debug)]
pub struct WizardEngine {
    layout: PathLayout,
    session: WizardSession,
}

impl WizardEngine {
    /// Starts and journals a fresh node initialization flow.
    pub fn start_init(
        layout: PathLayout,
        id: impl Into<String>,
        created_at: u64,
    ) -> WizardResult<Self> {
        Self::start(layout, WizardSession::start_init(id, created_at))
    }

    /// Starts and journals a fresh stack onboarding flow.
    pub fn start_add_stack(
        layout: PathLayout,
        id: impl Into<String>,
        created_at: u64,
    ) -> WizardResult<Self> {
        Self::start(layout, WizardSession::start_add_stack(id, created_at))
    }

    /// Resumes a session from an existing journal file.
    pub fn resume(layout: PathLayout, path: &Path) -> WizardResult<Self> {
        let session = resume_transaction(path)?;
        Ok(Self { layout, session })
    }

    fn start(layout: PathLayout, session: WizardSession) -> WizardResult<Self> {
        save_session(&layout, &session)?;
        Ok(Self { layout, session })
    }

    /// Returns the wrapped session.
    #[must_use]
    pub fn session(&self) -> &WizardSession {
        &self.session
    }

    /// Applies an event and journals the resulting state immediately.
    pub fn apply(
        &mut self,
        event: WizardEvent,
        vault: Option<&VaultData>,
    ) -> WizardResult<StepOutcome> {
        let outcome = self.session.apply_event(event, vault)?;
        save_session(&self.layout, &self.session)?;
        Ok(outcome)
    }

    /// Commits the completed session to the vault and manifest.
    pub fn commit(&self, identity: &VaultIdentity) -> WizardResult<()> {
        commit_session(&self.layout, identity, &self.session)
    }

    /// Deletes the journal and drops the session.
    pub fn discard(self) -> WizardResult<()> {
        discard_transaction(&journal_path(&self.layout, &self.session))
    }
}
