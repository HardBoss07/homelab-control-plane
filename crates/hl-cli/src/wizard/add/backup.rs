use anyhow::Result;
use hl_core::{PathLayout, SourceType};
use hl_inspect::{DatabaseEngine, Preset};
use hl_wizard::{AddStackData, WizardEvent};

use crate::prompts::Prompt;

pub(super) fn backup_hook_selected(
    data: &AddStackData,
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
) -> Result<WizardEvent> {
    let preset = selected_preset(data, layout)?;
    let db_example = preset.as_ref().and_then(database_example);
    let default = preset
        .as_ref()
        .and_then(|preset| preset.backup_hook.as_deref())
        .map(str::trim)
        .filter(|hook| !hook.is_empty())
        .map(str::to_owned)
        .or_else(|| db_example.clone());
    let example = db_example.or_else(|| default.clone());
    let hook = prompt_backup_hook(prompt, default.as_deref(), example.as_deref())?;
    Ok(WizardEvent::BackupHookSelected { hook })
}

fn selected_preset(data: &AddStackData, layout: &PathLayout) -> Result<Option<Preset>> {
    if data.source_type != Some(SourceType::Preset) {
        return Ok(None);
    }
    let Some(location) = data.location.as_deref() else {
        return Ok(None);
    };
    Ok(hl_inspect::find_preset(&layout.presets_dir(), location)?)
}

fn database_example(preset: &Preset) -> Option<String> {
    let engine = preset.volumes.iter().find_map(|volume| {
        volume
            .image
            .as_deref()
            .and_then(DatabaseEngine::from_image)
            .filter(|engine| !matches!(engine, DatabaseEngine::Redis))
    })?;
    let name = &preset.name;
    match engine {
        DatabaseEngine::Postgres => Some(format!(
            "PGPASSWORD=\"$POSTGRES_PASSWORD\" pg_dump -U {name} {name}"
        )),
        DatabaseEngine::Mariadb => Some(format!(
            "MYSQL_PWD=\"$MYSQL_PASSWORD\" mariadb-dump -u {name} {name}"
        )),
        DatabaseEngine::Mysql => Some(format!(
            "MYSQL_PWD=\"$MYSQL_PASSWORD\" mysqldump -u {name} {name}"
        )),
        DatabaseEngine::Redis => None,
    }
}

fn prompt_backup_hook(
    prompt: &mut dyn Prompt,
    default: Option<&str>,
    example: Option<&str>,
) -> Result<Option<String>> {
    if let Some(default) = default {
        prompt.message(&format!(
            "Default database dump pre-hook: {default}\n\
             Enter accepts the default; typing overrides; clearing skips."
        ))?;
    }
    let label = match (default, example) {
        (Some(_), _) => {
            "Database dump pre-hook (Enter accepts the default; typing overrides; clearing skips)"
                .to_owned()
        }
        (None, Some(example)) => {
            format!(
                "Database dump pre-hook (type a command, for example {example}; leave blank to skip)"
            )
        }
        (None, None) => "Database dump pre-hook (type a command; leave blank to skip)".to_owned(),
    };
    loop {
        let raw = match default {
            Some(default) => prompt.prefilled_text(&label, default)?,
            None => prompt.text(&label, None)?,
        };
        match validate_backup_hook_with_example(&raw, example) {
            Ok(hook) => return Ok(hook),
            Err(error) => prompt.message(&error.to_string())?,
        }
    }
}

/// Rejects boolean-looking answers and normalizes a dump pre-hook command.
pub fn validate_backup_hook(raw: &str) -> Result<Option<String>> {
    validate_backup_hook_with_example(raw, None)
}

fn validate_backup_hook_with_example(raw: &str, example: Option<&str>) -> Result<Option<String>> {
    let hook = raw.trim();
    if hook.is_empty() {
        return Ok(None);
    }
    if matches!(
        hook.to_ascii_lowercase().as_str(),
        "yes" | "no" | "y" | "n" | "true" | "false" | "on" | "off" | "1" | "0"
    ) {
        let example = example.unwrap_or("pg_dump or mariadb-dump");
        anyhow::bail!(
            "'{hook}' is not a database dump command. Leave blank to skip the pre-hook, \
             or enter a real command such as {example}."
        );
    }
    Ok(Some(hook.to_owned()))
}
