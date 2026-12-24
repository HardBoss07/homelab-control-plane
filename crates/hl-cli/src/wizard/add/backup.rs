use anyhow::Result;
use hl_core::{PathLayout, SourceType};
use hl_wizard::{AddStackData, WizardEvent};

use crate::prompts::Prompt;

pub(super) fn backup_hook_selected(
    data: &AddStackData,
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
) -> Result<WizardEvent> {
    let preset_hook = preset_backup_hook(data, layout)?;
    let hook = if let Some(hook) = preset_hook {
        let options = vec![
            format!("Use preset hook ({hook})"),
            "Skip (none)".to_owned(),
            "Custom command".to_owned(),
        ];
        match prompt.select("Database dump pre-hook", &options)? {
            0 => Some(hook),
            1 => None,
            _ => prompt_backup_hook(prompt)?,
        }
    } else {
        prompt_backup_hook(prompt)?
    };
    Ok(WizardEvent::BackupHookSelected { hook })
}

fn preset_backup_hook(data: &AddStackData, layout: &PathLayout) -> Result<Option<String>> {
    if data.source_type != Some(SourceType::Preset) {
        return Ok(None);
    }
    let Some(location) = data.location.as_deref() else {
        return Ok(None);
    };
    let hook = hl_inspect::find_preset(&layout.presets_dir(), location)?
        .and_then(|preset| preset.backup_hook)
        .map(|hook| hook.trim().to_owned())
        .filter(|hook| !hook.is_empty());
    Ok(hook)
}

fn prompt_backup_hook(prompt: &mut dyn Prompt) -> Result<Option<String>> {
    loop {
        let raw = prompt.text(
            "Database dump pre-hook (blank skips; e.g. pg_dump -U app app)",
            None,
        )?;
        match validate_backup_hook(&raw) {
            Ok(hook) => return Ok(hook),
            Err(error) => prompt.message(&error.to_string())?,
        }
    }
}

/// Rejects boolean-looking answers and normalizes a dump pre-hook command.
pub fn validate_backup_hook(raw: &str) -> Result<Option<String>> {
    let hook = raw.trim();
    if hook.is_empty() {
        return Ok(None);
    }
    if matches!(
        hook.to_ascii_lowercase().as_str(),
        "yes" | "no" | "y" | "n" | "true" | "false"
    ) {
        anyhow::bail!(
            "'{hook}' is not a database dump command. Leave blank to skip the pre-hook, \
             or enter a real command such as pg_dump -U app app."
        );
    }
    Ok(Some(hook.to_owned()))
}
