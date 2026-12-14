//! `hl-cli restore-bundle` recovery drill path against a target root.

use std::path::Path;

use anyhow::Result;
use hl_cli::commands::restore::{RestoreInputs, run};
use hl_secrets::{TotpSeed, export_recovery_bundle};
use homelab_tests::TestEnv;
use zeroize::Zeroizing;

use crate::common::{ScriptedPrompt, initialized};

fn export_drill_bundle(
    source: &TestEnv,
    identity: &hl_secrets::VaultIdentity,
) -> Result<PathBufSet> {
    let workspace = tempfile::TempDir::new()?;
    let bundle = workspace.path().join("homelab-recovery.age");
    let passphrase = Zeroizing::new("drill-passphrase".to_owned());
    let now = hl_cli::util::now_unix();
    let seed = TotpSeed::from_slice(&[7_u8; 20])?;
    let code = seed.generate_code(hl_wizard::TOTP_ISSUER, hl_wizard::TOTP_ACCOUNT, now)?;
    export_recovery_bundle(source.layout(), identity, &passphrase, &code, now, &bundle)?;

    let passphrase_file = workspace.path().join("passphrase");
    let totp_file = workspace.path().join("totp");
    let identity_file = workspace.path().join("identity.key");
    std::fs::write(&passphrase_file, "drill-passphrase\n")?;
    std::fs::write(&totp_file, format!("{code}\n"))?;
    std::fs::write(&identity_file, identity.secret_key().as_bytes())?;
    let _keep = workspace.keep();
    Ok(PathBufSet {
        bundle,
        passphrase_file,
        totp_file,
        identity_file,
    })
}

struct PathBufSet {
    bundle: std::path::PathBuf,
    passphrase_file: std::path::PathBuf,
    totp_file: std::path::PathBuf,
    identity_file: std::path::PathBuf,
}

impl PathBufSet {
    fn inputs(&self) -> RestoreInputs {
        RestoreInputs {
            bundle: self.bundle.clone(),
            passphrase_file: Some(self.passphrase_file.clone()),
            totp_file: Some(self.totp_file.clone()),
            identity_file: Some(self.identity_file.clone()),
        }
    }
}

#[test]
fn restore_bundle_imports_vault_and_identity_with_secret_modes() -> Result<()> {
    let (source, identity) = initialized()?;
    let files = export_drill_bundle(&source, &identity)?;
    let target = TestEnv::new()?;
    let mut prompt = ScriptedPrompt::new(vec![]);

    run(target.layout(), &mut prompt, &files.inputs())?;

    assert!(target.layout().manifest_path().is_file());
    let restored = hl_cli::identity::load_identity(target.layout())?;
    assert!(hl_secrets::load_vault(target.layout(), &restored).is_ok());
    assert!(prompt.messages().contains("restored"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for (path, expected) in [
            (target.layout().secrets_dir(), 0o700),
            (hl_cli::identity::identity_path(target.layout()), 0o600),
            (target.layout().vault_path(), 0o600),
            (target.layout().totp_path(), 0o600),
        ] {
            let mode = std::fs::metadata(&path)?.permissions().mode() & 0o777;
            assert_eq!(mode, expected, "{} has mode {mode:04o}", path.display());
        }
    }
    Ok(())
}

#[test]
fn restore_bundle_rejects_a_wrong_totp_code() -> Result<()> {
    let (source, identity) = initialized()?;
    let files = export_drill_bundle(&source, &identity)?;
    let mut inputs = files.inputs();
    let wrong_totp = files.totp_file.with_file_name("wrong-totp");
    std::fs::write(&wrong_totp, "000000\n")?;
    inputs.totp_file = Some(wrong_totp);
    let target = TestEnv::new()?;
    let mut prompt = ScriptedPrompt::new(vec![]);

    let error = run(target.layout(), &mut prompt, &inputs)
        .expect_err("a wrong TOTP code must fail the restore");
    assert!(error.to_string().contains("code"), "{error}");
    assert!(!target.layout().manifest_path().is_file());
    Ok(())
}

#[test]
fn restore_bundle_requires_an_existing_bundle() -> Result<()> {
    let target = TestEnv::new()?;
    let mut prompt = ScriptedPrompt::new(vec![]);
    let inputs = RestoreInputs {
        bundle: Path::new("missing.age").to_path_buf(),
        passphrase_file: None,
        totp_file: None,
        identity_file: None,
    };
    let error = run(target.layout(), &mut prompt, &inputs)
        .expect_err("a missing bundle must fail before any prompt");
    assert!(error.to_string().contains("does not exist"), "{error}");
    Ok(())
}
