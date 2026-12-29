use anyhow::{Context, Result, bail};
use hl_core::PathLayout;
use hl_secrets::{VaultData, save_vault};
use hl_wizard::gates::generate_secret;

use super::vault::load_vault_with_identity;
use crate::cli::SecretCommand;
use crate::identity::load_identity;
use crate::prompts::{Prompt, validators};
use crate::util::read_manifest;

enum Scope {
    Admin,
    Stack(String),
}

/// Executes one secret management subcommand.
pub fn run(layout: &PathLayout, prompt: &mut dyn Prompt, command: &SecretCommand) -> Result<()> {
    match command {
        SecretCommand::Set => set(layout, prompt),
        SecretCommand::Rotate => rotate(layout, prompt),
        SecretCommand::List => list(layout, prompt),
    }
}

fn set(layout: &PathLayout, prompt: &mut dyn Prompt) -> Result<()> {
    let identity = load_identity(layout)?;
    let mut vault = load_vault_with_identity(layout, &identity)?;
    let scope = choose_scope(layout, prompt)?;
    require_admin_totp(layout, &identity, &scope, prompt)?;
    let key = prompt.text_input(
        "Secret key",
        None,
        Some("API_KEY"),
        Some(validators::secret_key),
    )?;
    let key = key.trim();
    if !crate::util::valid_secret_key(key) {
        bail!("secret key '{key}' must match [A-Za-z_][A-Za-z0-9_]*");
    }
    if key_exists(&vault, &scope, key) {
        bail!("secret key '{key}' already exists; use `hl-cli secret rotate` to change it");
    }
    let value = prompt.password(&format!("Value for {key} (input hidden)"))?;
    apply(&mut vault, &scope, key, value.as_str());
    save_vault(layout, &identity, &vault)?;
    prompt.message(&format!(
        "Stored secret key '{key}'. The value was not printed."
    ))?;
    Ok(())
}

fn rotate(layout: &PathLayout, prompt: &mut dyn Prompt) -> Result<()> {
    let identity = load_identity(layout)?;
    let mut vault = load_vault_with_identity(layout, &identity)?;
    let scope = choose_scope(layout, prompt)?;
    require_admin_totp(layout, &identity, &scope, prompt)?;
    let keys = keys_for(&vault, &scope);
    if keys.is_empty() {
        bail!("no secret keys exist in this scope yet; use `hl-cli secret set` first");
    }
    let index = prompt.select("Secret key to rotate", &keys)?;
    let key = keys
        .get(index)
        .context("selected secret key disappeared")?
        .clone();
    apply(&mut vault, &scope, &key, &generate_secret(32));
    save_vault(layout, &identity, &vault)?;
    prompt.message(&format!(
        "Rotated secret key '{key}'. Run `hl-cli apply` to rematerialize .env files."
    ))?;
    Ok(())
}

fn list(layout: &PathLayout, prompt: &mut dyn Prompt) -> Result<()> {
    let identity = load_identity(layout)?;
    let vault = load_vault_with_identity(layout, &identity)?;
    prompt.message("Admin keys:")?;
    for key in vault.admin.keys() {
        prompt.message(&format!("  {key}"))?;
    }
    for (stack, values) in &vault.stacks {
        prompt.message(&format!("Stack '{stack}' keys:"))?;
        for key in values.keys() {
            prompt.message(&format!("  {key}"))?;
        }
    }
    Ok(())
}

/// Requires a fresh TOTP code before any admin-scope secret mutation.
fn require_admin_totp(
    layout: &PathLayout,
    identity: &hl_secrets::VaultIdentity,
    scope: &Scope,
    prompt: &mut dyn Prompt,
) -> Result<()> {
    if !matches!(scope, Scope::Admin) {
        return Ok(());
    }
    let seed = hl_secrets::load_totp(layout, identity)
        .context("admin secret changes require the TOTP seed from `hl-cli init`")?;
    let code = prompt.text_input(
        "Current 6-digit TOTP code",
        None,
        Some("123456"),
        Some(validators::totp_code),
    )?;
    hl_secrets::TotpGuard::load(layout)
        .verify(
            &seed,
            crate::wizard::TOTP_ISSUER,
            crate::wizard::TOTP_ACCOUNT,
            code.trim(),
            crate::util::now_unix(),
        )
        .context("TOTP verification failed for the admin scope")?;
    Ok(())
}

fn choose_scope(layout: &PathLayout, prompt: &mut dyn Prompt) -> Result<Scope> {
    let choices = ["Admin (control plane)", "Stack"];
    if prompt.select("Secret scope", &to_owned(&choices))? == 0 {
        return Ok(Scope::Admin);
    }

    let manifest = read_manifest(layout)?;
    let stacks = manifest.stacks.keys().cloned().collect::<Vec<_>>();
    if stacks.is_empty() {
        bail!("no stacks are defined; run `hl-cli add` first");
    }
    let index = prompt.select("Stack", &stacks)?;
    let stack = stacks
        .get(index)
        .context("selected stack disappeared")?
        .clone();
    Ok(Scope::Stack(stack))
}

fn apply(vault: &mut VaultData, scope: &Scope, key: &str, value: &str) {
    match scope {
        Scope::Admin => vault.set_admin(key, value),
        Scope::Stack(stack) => vault.set_stack_secret(stack, key, value),
    }
}

fn key_exists(vault: &VaultData, scope: &Scope, key: &str) -> bool {
    match scope {
        Scope::Admin => vault.admin_value(key).is_some(),
        Scope::Stack(stack) => vault
            .stack_values(stack)
            .is_some_and(|values| values.contains_key(key)),
    }
}

fn keys_for(vault: &VaultData, scope: &Scope) -> Vec<String> {
    match scope {
        Scope::Admin => vault.admin.keys().cloned().collect(),
        Scope::Stack(stack) => vault
            .stack_values(stack)
            .map(|values| values.keys().cloned().collect())
            .unwrap_or_default(),
    }
}

fn to_owned(options: &[&str]) -> Vec<String> {
    options.iter().map(|option| (*option).to_owned()).collect()
}
