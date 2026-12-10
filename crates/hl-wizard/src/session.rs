use hl_secrets::VaultData;
use serde::{Deserialize, Serialize};

use crate::data::{AddStackData, FlowData, NodeInitData};
use crate::error::{WizardError, WizardResult};
use crate::events::{StepOutcome, WizardEvent};
use crate::flows;
use crate::steps::{ADD_STACK_STEPS, INIT_NODE_STEPS, WizardStep};

/// Serializable wizard session persisted to `runtime/transactions/<flow>-<id>.wizard.tmp`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WizardSession {
    pub id: String,
    pub created_at: u64,
    pub next_step: usize,
    pub data: FlowData,
}

impl WizardSession {
    /// Starts a fresh node initialization flow.
    #[must_use]
    pub fn start_init(id: impl Into<String>, created_at: u64) -> Self {
        Self {
            id: id.into(),
            created_at,
            next_step: 0,
            data: FlowData::InitNode(NodeInitData::default()),
        }
    }

    /// Starts a fresh stack onboarding flow.
    #[must_use]
    pub fn start_add_stack(id: impl Into<String>, created_at: u64) -> Self {
        Self {
            id: id.into(),
            created_at,
            next_step: 0,
            data: FlowData::AddStack(AddStackData::default()),
        }
    }

    /// Returns the flow label used in journal filenames.
    #[must_use]
    pub fn flow_label(&self) -> &'static str {
        self.data.flow_label()
    }

    /// Returns the ordered steps for this session's flow.
    #[must_use]
    pub fn steps(&self) -> &'static [WizardStep] {
        match self.data {
            FlowData::InitNode(_) => &INIT_NODE_STEPS,
            FlowData::AddStack(_) => &ADD_STACK_STEPS,
        }
    }

    /// Returns the step awaiting input, or `None` when the flow is complete.
    #[must_use]
    pub fn current_step(&self) -> Option<WizardStep> {
        self.steps().get(self.next_step).copied()
    }

    /// Returns true when every step has been answered and the session can commit.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.next_step >= self.steps().len()
    }

    /// Returns the journal filename for this session.
    #[must_use]
    pub fn journal_file_name(&self) -> String {
        format!("{}-{}.wizard.tmp", self.flow_label(), self.id)
    }

    /// Returns node initialization data when this is an init session.
    #[must_use]
    pub fn node_data(&self) -> Option<&NodeInitData> {
        match &self.data {
            FlowData::InitNode(data) => Some(data),
            FlowData::AddStack(_) => None,
        }
    }

    /// Returns stack onboarding data when this is an add-stack session.
    #[must_use]
    pub fn add_stack_data(&self) -> Option<&AddStackData> {
        match &self.data {
            FlowData::AddStack(data) => Some(data),
            FlowData::InitNode(_) => None,
        }
    }

    /// Applies an event at the current step and advances the state machine.
    ///
    /// The caller persists the session afterwards. Secret values are never
    /// serialized because their fields are skipped by serde.
    pub fn apply_event(
        &mut self,
        event: WizardEvent,
        vault: Option<&VaultData>,
    ) -> WizardResult<StepOutcome> {
        let step = self
            .current_step()
            .ok_or_else(|| WizardError::InvalidTransition("flow is already complete".into()))?;

        if matches!(event, WizardEvent::Back) {
            return self.apply_back();
        }

        match &mut self.data {
            FlowData::InitNode(data) => flows::init::apply(data, step, &mut self.next_step, event),
            FlowData::AddStack(data) => {
                flows::add_stack::apply(data, step, &mut self.next_step, event, vault)
            }
        }
    }

    fn apply_back(&mut self) -> WizardResult<StepOutcome> {
        if self.next_step == 0 {
            return Err(WizardError::InvalidTransition(
                "cannot move back from the first step".into(),
            ));
        }
        self.next_step -= 1;
        let previous = self.steps()[self.next_step];
        Ok(StepOutcome::Advanced(Some(previous)))
    }
}
