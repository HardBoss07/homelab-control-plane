use hl_core::{
    DEFAULT_CF_TUNNEL_ID_KEY, Manifest, PathLayout, atomic_write_secret, atomic_write_str,
};
use hl_secrets::{
    TotpSeed, VaultData, VaultIdentity, encrypt_with_identity, load_vault_or_default,
};
use zeroize::Zeroizing;

use crate::data::{AddStackData, FlowData, NodeInitData, SecretValues};
use crate::error::{WizardError, WizardResult};
use crate::journal::delete_session_journal;
use crate::session::WizardSession;

mod images;
mod manifest;

/// Commits a completed session to `vault.age`, `totp.age`, and `homelab.toml`.
///
/// Every artifact is rendered, validated, and encrypted in memory first. The
/// journal is deleted only after all writes succeed.
pub fn commit_session(
    layout: &PathLayout,
    identity: &VaultIdentity,
    session: &WizardSession,
) -> WizardResult<()> {
    if !session.is_complete() {
        return Err(WizardError::IncompleteSession(session.next_step));
    }

    let mut vault = load_or_new_vault(layout, identity)?;
    let mut image_cache: Option<(String, std::collections::BTreeMap<String, String>)> = None;
    let (manifest, seed) = match &session.data {
        FlowData::InitNode(data) => {
            apply_admin_secrets(&mut vault, &data.admin_secrets);
            apply_admin_secrets(&mut vault, &data.cloudflare_credentials);
            if let Some(tunnel_id) = data.tunnel_id.as_deref() {
                vault.set_admin(DEFAULT_CF_TUNNEL_ID_KEY, tunnel_id);
            }
            if let Some(repository) = data.restic_repository.as_deref() {
                vault.set_admin("RESTIC_REPOSITORY", repository);
            }
            (manifest::build_init_manifest(data)?, Some(totp_seed(data)?))
        }
        FlowData::AddStack(data) => {
            apply_stack_secrets(&mut vault, data)?;
            let mut existing = load_manifest(layout)?;
            let mut stack = manifest::build_stack_config(data)?;
            let (resolved, warnings) = images::resolve_stack_images(layout, data, &mut stack)?;
            for warning in warnings {
                eprintln!("{warning}");
            }
            let name = stack_name(data)?.to_owned();
            image_cache = Some((name.clone(), resolved));
            existing.stacks.insert(name, stack);
            (existing, None)
        }
    };

    // Stage: validate the manifest round-trips and encrypt secrets before writing.
    let manifest_toml = manifest.to_toml_string()?;
    Manifest::from_toml_str(&manifest_toml)?;
    let vault_plaintext = Zeroizing::new(vault.to_toml_string()?);
    let vault_ciphertext = encrypt_with_identity(identity, vault_plaintext.as_bytes())?;
    let totp_ciphertext = match &seed {
        Some(seed) => Some(encrypt_with_identity(identity, seed.secret_bytes())?),
        None => None,
    };

    layout.ensure_base_dirs()?;
    if let Some((name, resolved)) = &image_cache {
        hl_inspect::pinning::write_resolved_images(layout, name, resolved)?;
    }
    if let FlowData::InitNode(data) = &session.data
        && let Some(credentials) = data.tunnel_credentials.as_deref()
    {
        atomic_write_secret(
            &layout.cloudflared_credentials_path(),
            credentials.as_bytes(),
        )?;
    }
    atomic_write_secret(&layout.vault_path(), &vault_ciphertext)?;
    if let Some(ciphertext) = totp_ciphertext {
        atomic_write_secret(&layout.totp_path(), &ciphertext)?;
    }
    atomic_write_str(&layout.manifest_path(), &manifest_toml)?;
    delete_session_journal(layout, session)?;
    Ok(())
}

fn load_or_new_vault(layout: &PathLayout, identity: &VaultIdentity) -> WizardResult<VaultData> {
    Ok(load_vault_or_default(layout, identity)?)
}

fn load_manifest(layout: &PathLayout) -> WizardResult<Manifest> {
    Ok(hl_core::load_manifest(layout)?)
}

fn totp_seed(data: &NodeInitData) -> WizardResult<TotpSeed> {
    let seed = data.totp_seed.as_ref().ok_or_else(|| {
        WizardError::MissingPrerequisite("TOTP enrollment has not been completed".into())
    })?;
    Ok(TotpSeed::from_bytes(seed.to_vec())?)
}

fn apply_admin_secrets(vault: &mut VaultData, secrets: &SecretValues) {
    for (key, value) in secrets {
        vault.set_admin(key.as_str(), value.as_str());
    }
}

fn apply_stack_secrets(vault: &mut VaultData, data: &AddStackData) -> WizardResult<()> {
    let name = stack_name(data)?;
    for (key, value) in &data.secrets {
        vault.set_stack_secret(name, key.as_str(), value.as_str());
    }
    for (key, value) in &data.cloudflare_credentials {
        vault.set_admin(key.as_str(), value.as_str());
    }
    Ok(())
}

fn stack_name(data: &AddStackData) -> WizardResult<&str> {
    data.stack_name
        .as_deref()
        .ok_or_else(|| WizardError::Validation("stack name is missing".into()))
}
