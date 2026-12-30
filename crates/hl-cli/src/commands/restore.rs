//! `hl-cli restore-bundle`: import one recovery bundle into a target root.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use hl_core::PathLayout;
use hl_secrets::VaultIdentity;
use zeroize::Zeroizing;

use crate::identity::save_identity;
use crate::prompts::{Prompt, validators};
use crate::util::now_unix;

/// Inputs for one bundle-only restore. Files keep secrets off the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreInputs {
    pub bundle: PathBuf,
    pub passphrase_file: Option<PathBuf>,
    pub totp_file: Option<PathBuf>,
    pub identity_file: Option<PathBuf>,
}

/// Imports the bundle, saves the identity, and verifies the restored modes.
///
/// This command does not start services, contact Docker, or run Restic. It is
/// the restore step of a drill and the first step of a manual bare-host restore.
pub fn run(layout: &PathLayout, prompt: &mut dyn Prompt, inputs: &RestoreInputs) -> Result<()> {
    if !inputs.bundle.is_file() {
        bail!("bundle {} does not exist", inputs.bundle.display());
    }
    let passphrase = read_secret(
        inputs.passphrase_file.as_deref(),
        "Recovery bundle passphrase (input hidden)",
        prompt,
    )?;
    let code = match inputs.totp_file.as_deref() {
        Some(path) => read_trimmed(path)?,
        None => prompt.text_input(
            "Current 6-digit TOTP code",
            None,
            Some("123456"),
            Some(validators::totp_code),
        )?,
    };
    let secret_key = read_secret(
        inputs.identity_file.as_deref(),
        "Age identity secret key (AGE-SECRET-KEY-1...) (input hidden)",
        prompt,
    )?;
    let identity = VaultIdentity::from_secret_key(secret_key.trim())
        .context("the supplied age identity secret key is invalid")?;

    layout.ensure_base_dirs()?;
    hl_secrets::import_recovery_bundle(
        layout,
        &identity,
        &inputs.bundle,
        &passphrase,
        code.trim(),
        now_unix(),
    )?;
    save_identity(layout, &identity)?;

    prompt.message(&format!(
        "Recovery bundle restored into {}.",
        layout.root().display()
    ))?;
    prompt.message(&format!(
        "Identity key saved to {}. Run `hl-cli doctor` before activation.",
        crate::identity::identity_path(layout).display()
    ))?;
    Ok(())
}

fn read_secret(
    path: Option<&Path>,
    label: &str,
    prompt: &mut dyn Prompt,
) -> Result<Zeroizing<String>> {
    match path {
        Some(path) => {
            let text = fs::read_to_string(path)
                .with_context(|| format!("failed to read {label} from {}", path.display()))?;
            Ok(Zeroizing::new(
                text.trim_end_matches(['\r', '\n']).to_owned(),
            ))
        }
        None => prompt.password(label),
    }
}

fn read_trimmed(path: &Path) -> Result<String> {
    let text =
        fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))?;
    Ok(text.trim().to_owned())
}
