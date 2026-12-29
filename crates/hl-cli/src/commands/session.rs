use std::process::Command;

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
        for transaction in &pending {
            hl_wizard::discard_transaction(&transaction.path)?;
        }
        prompt.message(
            "Discarded interrupted node initialization state, including any temporary credentials.",
        )?;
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
    let report = engine.commit(&identity)?;
    for warning in &report.warnings {
        prompt.message(warning)?;
    }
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

/// Formats one interrupted session for a resume or discard prompt.
#[must_use]
pub fn describe(session: &hl_wizard::WizardSession) -> String {
    describe_at(session, crate::util::now_unix())
}

/// Formats one interrupted session relative to an explicit current time.
#[must_use]
pub fn describe_at(session: &hl_wizard::WizardSession, now: u64) -> String {
    let flow = match session.flow_label() {
        "init-node" => "Node initialization",
        "add-stack" => "Add stack",
        other => other,
    };
    format!(
        "{flow}, created {} ({}), next step {}",
        format_local_timestamp(session.created_at),
        relative_age(now.saturating_sub(session.created_at)),
        session.current_step().map_or("commit", |step| step.label())
    )
}

fn format_local_timestamp(unix: u64) -> String {
    let spec = format!("@{unix}");
    Command::new("date")
        .args(["-d", spec.as_str(), "+%Y-%m-%d %H:%M"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| unix.to_string())
}

fn relative_age(seconds: u64) -> String {
    if seconds < 60 {
        return "just now".to_owned();
    }
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3_600;
    let minutes = (seconds % 3_600) / 60;
    let mut parts = Vec::new();
    if days > 0 {
        parts.push(format!("{days} {}", if days == 1 { "day" } else { "days" }));
    }
    if hours > 0 {
        parts.push(format!(
            "{hours} {}",
            if hours == 1 { "hour" } else { "hours" }
        ));
    }
    if minutes > 0 || parts.is_empty() {
        parts.push(format!(
            "{minutes} {}",
            if minutes == 1 { "min" } else { "mins" }
        ));
    }
    format!("{} ago", parts.join(" "))
}
