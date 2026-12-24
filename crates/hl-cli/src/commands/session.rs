use anyhow::{Context, Result};
use hl_core::PathLayout;
use hl_secrets::VaultData;
use hl_wizard::{PendingTransaction, WizardEngine, discard_transaction, list_pending_transactions};

use super::vault::load_vault_optional;
use crate::identity::load_identity;
use crate::prompts::Prompt;
use crate::wizard;

/// Offers to resume an interrupted add-stack session, or returns `None` to start fresh.
pub fn offer_resume(
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
) -> Result<Option<PendingTransaction>> {
    let pending = add_stack_sessions(layout)?;
    if pending.is_empty() {
        return Ok(None);
    }

    let labels = pending
        .iter()
        .map(|transaction| describe(&transaction.session))
        .collect::<Vec<_>>();
    let start = labels.len();
    let mut options = labels;
    options.push("Start a new stack instead".to_owned());
    let index = prompt.select("Found an interrupted stack wizard", &options)?;
    if index == start {
        return Ok(None);
    }
    prompt.message("Resuming the interrupted wizard at the saved step.")?;
    Ok(pending.into_iter().nth(index))
}

/// Offers to resume an interrupted node-init session, or returns `None` to start fresh.
pub fn offer_init_resume(
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
) -> Result<Option<PendingTransaction>> {
    let pending = init_sessions(layout)?;
    if pending.is_empty() {
        return Ok(None);
    }

    let labels = pending
        .iter()
        .map(|transaction| describe(&transaction.session))
        .collect::<Vec<_>>();
    let start = labels.len();
    let mut options = labels;
    options.push("Start a new node initialization instead".to_owned());
    let index = prompt.select("Found an interrupted node initialization", &options)?;
    if index == start {
        return Ok(None);
    }
    prompt.message("Resuming node initialization at the saved step.")?;
    Ok(pending.into_iter().nth(index))
}

/// Resumes any pending wizard session and commits it on completion.
pub async fn resume(
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
    allow_external_restic: bool,
) -> Result<()> {
    let pending = list_pending_transactions(layout)?;
    if pending.is_empty() {
        prompt.message("No interrupted wizard sessions were found.")?;
        return Ok(());
    }

    let labels = pending
        .iter()
        .map(|transaction| describe(&transaction.session))
        .collect::<Vec<_>>();
    let index = prompt.select("Session to resume", &labels)?;
    let transaction = pending
        .into_iter()
        .nth(index)
        .context("selected session disappeared")?;
    let identity = load_identity(layout)?;

    let mut engine = WizardEngine::resume(layout.clone(), &transaction.path)?;
    if let Some(repository) = engine
        .session()
        .node_data()
        .and_then(|data| data.restic_repository.as_deref())
    {
        crate::commands::init::preflight_saved_restic(layout, repository, allow_external_restic)?;
    }
    let vault = if engine.session().add_stack_data().is_some() {
        load_vault_optional(layout)?
    } else {
        VaultData::new()
    };
    let vault_ref = engine.session().add_stack_data().map(|_| &vault);
    wizard::drive(
        &mut engine,
        layout,
        prompt,
        vault_ref,
        allow_external_restic,
    )
    .await?;
    engine.commit(&identity)?;
    prompt.message("Resumed session committed.")?;
    Ok(())
}

/// Discards one pending wizard session without touching the manifest or vault.
pub fn discard(layout: &PathLayout, prompt: &mut dyn Prompt) -> Result<()> {
    let pending = list_pending_transactions(layout)?;
    if pending.is_empty() {
        prompt.message("No interrupted wizard sessions were found.")?;
        return Ok(());
    }

    let labels = pending
        .iter()
        .map(|transaction| describe(&transaction.session))
        .collect::<Vec<_>>();
    let index = prompt.select("Session to discard", &labels)?;
    let transaction = pending
        .into_iter()
        .nth(index)
        .context("selected session disappeared")?;
    discard_transaction(&transaction.path)?;
    prompt.message(&format!("Discarded {}", transaction.path.display()))?;
    Ok(())
}

/// Returns pending sessions that belong to the add-stack flow.
pub fn add_stack_sessions(layout: &PathLayout) -> Result<Vec<PendingTransaction>> {
    Ok(list_pending_transactions(layout)?
        .into_iter()
        .filter(|transaction| transaction.session.add_stack_data().is_some())
        .collect())
}

/// Returns pending sessions that belong to the node-init flow.
pub fn init_sessions(layout: &PathLayout) -> Result<Vec<PendingTransaction>> {
    Ok(list_pending_transactions(layout)?
        .into_iter()
        .filter(|transaction| transaction.session.node_data().is_some())
        .collect())
}

fn describe(session: &hl_wizard::WizardSession) -> String {
    format!(
        "{} flow, created at {}, next step {}",
        session.flow_label(),
        session.created_at,
        session.current_step().map_or("commit", |step| step.label())
    )
}
