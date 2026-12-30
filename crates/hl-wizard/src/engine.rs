use std::path::Path;

use hl_core::PathLayout;
use hl_secrets::{VaultData, VaultIdentity};

use crate::commit::commit_session;
use crate::data::{FlowData, wrap_secrets};
use crate::error::{WizardError, WizardResult};
use crate::events::{StepOutcome, WizardEvent};
use crate::journal::{discard_transaction, journal_path, resume_transaction, save_session};
use crate::session::WizardSession;
use crate::temp_secrets;

/// Persistence-aware wizard driver that journals every state transition.
#[derive(Debug, Clone)]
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
        let mut session = resume_transaction(path)?;
        temp_secrets::restore(&layout, &mut session);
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
        temp_secrets::persist(&self.layout, &mut self.session)?;
        save_session(&self.layout, &self.session)?;
        Ok(outcome)
    }

    /// Replaces Cloudflare credentials on a resumed init session and journal
    /// encrypts them with the saved age recipient.
    pub fn set_cloudflare_credentials(
        &mut self,
        secrets: std::collections::BTreeMap<String, String>,
    ) -> WizardResult<()> {
        let FlowData::InitNode(data) = &mut self.session.data else {
            return Err(WizardError::InvalidTransition(
                "Cloudflare credentials belong to node initialization".into(),
            ));
        };
        for key in [
            hl_core::DEFAULT_CF_API_TOKEN_KEY,
            hl_core::DEFAULT_CF_ACCOUNT_ID_KEY,
            hl_core::DEFAULT_CF_ZONE_ID_KEY,
        ] {
            if secrets.get(key).is_none_or(|value| value.trim().is_empty()) {
                return Err(WizardError::Validation(format!(
                    "missing Cloudflare credential {key}"
                )));
            }
        }
        data.cloudflare_credentials = wrap_secrets(secrets);
        temp_secrets::persist(&self.layout, &mut self.session)?;
        save_session(&self.layout, &self.session).map(|_| ())
    }

    /// Replaces tunnel credentials on a resumed init session and journal
    /// encrypts them with the saved age recipient.
    pub fn set_tunnel_credentials(
        &mut self,
        credentials_json: zeroize::Zeroizing<String>,
    ) -> WizardResult<()> {
        let FlowData::InitNode(data) = &mut self.session.data else {
            return Err(WizardError::InvalidTransition(
                "tunnel credentials belong to node initialization".into(),
            ));
        };
        if credentials_json.trim().is_empty() {
            return Err(WizardError::Validation(
                "tunnel credentials cannot be empty".into(),
            ));
        }
        data.tunnel_credentials = Some(credentials_json);
        temp_secrets::persist(&self.layout, &mut self.session)?;
        save_session(&self.layout, &self.session).map(|_| ())
    }

    /// Commits the completed session to the vault and manifest.
    pub fn commit(&self, identity: &VaultIdentity) -> WizardResult<crate::CommitReport> {
        commit_session(&self.layout, identity, &self.session)
    }

    /// Deletes the journal and drops the session.
    pub fn discard(self) -> WizardResult<()> {
        discard_transaction(&journal_path(&self.layout, &self.session))
    }
}
