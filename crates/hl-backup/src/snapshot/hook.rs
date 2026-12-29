//! Pre-hook command construction and database container selection.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hl_core::{PathLayout, SourceType, StackConfig};
use hl_inspect::{DatabaseEngine, find_preset, parse_compose_file, preset_database_service};

use super::env_parse;
use crate::error::{BackupError, BackupResult};
use crate::runner::CommandSpec;

const DB_DUMP_TOOLS: [&str; 3] = ["mariadb-dump", "mysqldump", "pg_dump"];

/// Builds the pre-hook command, running database dumps inside their DB service.
pub(super) fn pre_hook_command(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
    hook: &str,
    staging: &Path,
) -> BackupResult<CommandSpec> {
    let merged = consume_stack_env(layout, stack_name)?;
    if let Some(service) = database_hook_service(layout, stack_name, stack, hook) {
        return Ok(database_hook_command(
            layout, stack_name, &service, hook, staging,
        ));
    }
    let mut command = CommandSpec::new("sh")
        .args(["-c", hook])
        .env("STAGING_DIR", staging.to_string_lossy().into_owned())
        .env("COMPOSE_PROJECT_NAME", stack_name.to_owned());
    for (key, value) in merged {
        command = command.env(key, value);
    }
    Ok(command)
}

/// Reads and removes every `.env` in the stack directory before the hook runs.
fn consume_stack_env(layout: &PathLayout, stack: &str) -> BackupResult<BTreeMap<String, String>> {
    let mut paths = Vec::new();
    if let Ok(entries) = std::fs::read_dir(layout.stack_env_dir(stack)) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("env") {
                paths.push(path);
            }
        }
    }
    paths.sort();
    if paths.is_empty() {
        let legacy = layout.stack_env_file(stack);
        if legacy.is_file() {
            paths.push(legacy);
        }
    }
    let mut merged = BTreeMap::new();
    let mut sources: BTreeMap<String, (PathBuf, String)> = BTreeMap::new();
    for path in paths {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for (key, value) in env_parse::parse_env(&text) {
            if let Some((first, first_value)) = sources.get(&key) {
                if first_value != &value {
                    return Err(BackupError::DuplicateEnvKey {
                        key,
                        first: first.clone(),
                        second: path,
                    });
                }
                continue;
            }
            sources.insert(key.clone(), (path.clone(), value.clone()));
            merged.insert(key, value);
        }
    }
    hl_secrets::remove_stack_env(layout, stack)?;
    Ok(merged)
}

fn database_hook_service(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
    hook: &str,
) -> Option<String> {
    if !is_database_dump(hook) {
        return None;
    }
    if stack.source_type == SourceType::Preset
        && let Some(name) = stack.preset.as_deref()
        && let Ok(Some(preset)) = find_preset(&layout.presets_dir(), name)
        && let Some(service) = preset_database_service(&preset)
    {
        return Some(service);
    }
    if let Some(service) = compose_database_service(layout, stack_name) {
        return Some(service);
    }
    stack
        .image
        .as_deref()
        .and_then(DatabaseEngine::from_image)
        .filter(|engine| !matches!(engine, DatabaseEngine::Redis))
        .map(|_| stack_name.to_owned())
}

fn compose_database_service(layout: &PathLayout, stack_name: &str) -> Option<String> {
    let compose = hl_inspect::find_compose_file(&layout.stack_source_dir(stack_name))?;
    let inspected = parse_compose_file(&compose).ok()?;
    let mut services: Vec<String> = inspected
        .services
        .into_iter()
        .filter(|service| {
            service
                .image
                .as_deref()
                .and_then(DatabaseEngine::from_image)
                .is_some_and(|engine| !matches!(engine, DatabaseEngine::Redis))
        })
        .map(|service| service.name)
        .collect();
    services.sort();
    services.into_iter().next()
}

fn is_database_dump(hook: &str) -> bool {
    let tokens = command_tokens(hook);
    if tokens
        .iter()
        .any(|(token, command)| *command && token.rsplit('/').next().unwrap_or(token) == "docker")
    {
        return false;
    }
    tokens.iter().any(|(token, _)| {
        let name = token.rsplit('/').next().unwrap_or(token);
        DB_DUMP_TOOLS.contains(&name)
    })
}

/// Splits a shell hook into unquoted command words, ignoring comments and
/// text inside single or double quotes so data strings do not alter routing.
fn command_tokens(hook: &str) -> Vec<(String, bool)> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut chars = hook.chars().peekable();
    let mut quote: Option<char> = None;
    let mut command = true;
    while let Some(character) = chars.next() {
        match quote {
            Some(active) => {
                if character == active {
                    quote = None;
                } else if character == '\\' && active == '"' {
                    let _ = chars.next();
                }
            }
            None => match character {
                '\'' | '"' => {
                    flush_token(&mut tokens, &mut current, &mut command);
                    quote = Some(character);
                }
                '#' => {
                    flush_token(&mut tokens, &mut current, &mut command);
                    while let Some(next) = chars.peek() {
                        if *next == '\n' {
                            break;
                        }
                        chars.next();
                    }
                }
                '\\' => {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                }
                ';' | '|' | '&' | '(' | ')' | '`' | '\n' => {
                    flush_token(&mut tokens, &mut current, &mut command);
                    command = true;
                }
                value if value.is_whitespace() => {
                    flush_token(&mut tokens, &mut current, &mut command);
                }
                value => current.push(value),
            },
        }
    }
    flush_token(&mut tokens, &mut current, &mut command);
    tokens
}

fn flush_token(tokens: &mut Vec<(String, bool)>, current: &mut String, command: &mut bool) {
    if current.is_empty() {
        return;
    }
    let token = std::mem::take(current);
    let assignment = token.contains('=');
    tokens.push((token, *command && !assignment));
    *command = *command && assignment;
}

fn database_hook_command(
    layout: &PathLayout,
    stack_name: &str,
    service: &str,
    hook: &str,
    staging: &Path,
) -> CommandSpec {
    let runtime_dir = layout.runtime_stack_dir(stack_name);
    let override_path = runtime_dir.join(hl_core::COMPOSE_OVERRIDE_FILE_NAME);
    let standalone_path = runtime_dir.join(hl_core::COMPOSE_STANDALONE_FILE_NAME);
    let mut command = CommandSpec::new("docker")
        .arg("compose")
        .arg("--project-name")
        .arg(stack_name);
    if override_path.is_file() {
        if let Some(upstream) = hl_inspect::find_compose_file(&layout.stack_source_dir(stack_name))
        {
            command = command
                .arg("-f")
                .arg(upstream.to_string_lossy().into_owned());
        }
        command = command
            .arg("-f")
            .arg(override_path.to_string_lossy().into_owned());
    } else {
        command = command
            .arg("-f")
            .arg(standalone_path.to_string_lossy().into_owned());
    }
    let staging_value = staging.to_string_lossy().into_owned();
    command
        .arg("exec")
        .arg("-T")
        .arg("-e")
        .arg(format!("STAGING_DIR={staging_value}"))
        .arg("-e")
        .arg(format!("COMPOSE_PROJECT_NAME={stack_name}"))
        .arg(service)
        .arg("sh")
        .arg("-c")
        .arg(hook)
        .env("STAGING_DIR", staging_value)
        .env("COMPOSE_PROJECT_NAME", stack_name.to_owned())
}
