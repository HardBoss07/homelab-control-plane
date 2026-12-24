//! The guided init flow walks the operator through master key confirmation,
//! TOTP enrollment, and admin credentials, so it must refuse scripted
//! non-interactive sessions instead of half-committing state. It must also
//! check root access before showing any interrupted-session prompt.

use std::os::unix::fs::PermissionsExt;

use anyhow::Result;
use hl_cli::commands::init;
use hl_wizard::WizardSession;
use homelab_tests::TestEnv;

use super::common::ScriptedPrompt;

#[tokio::test]
async fn init_refuses_non_interactive_sessions() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut prompt = ScriptedPrompt::new_non_interactive(Vec::new());
    let error = init::run(layout, &mut prompt)
        .await
        .expect_err("non-interactive init must be refused");
    assert!(error.to_string().contains("must run in a terminal"));
    assert!(
        !layout.manifest_path().exists(),
        "refused init must not create any state"
    );
    Ok(())
}

#[tokio::test]
async fn init_checks_root_access_before_interrupted_session_prompt() -> Result<()> {
    if hl_core::process_is_root() {
        return Ok(());
    }
    let env = TestEnv::new()?;
    let layout = env.layout();
    let session = WizardSession::start_init("preflight-01", 1_700_000_000);
    hl_wizard::save_session(layout, &session)?;
    std::fs::set_permissions(layout.root(), std::fs::Permissions::from_mode(0o555))?;

    let mut prompt = ScriptedPrompt::new(Vec::new());
    let error = init::run(layout, &mut prompt)
        .await
        .expect_err("unwritable root must fail before prompting");
    std::fs::set_permissions(layout.root(), std::fs::Permissions::from_mode(0o755))?;

    let detail = error.to_string();
    assert!(
        detail.contains(&layout.root().display().to_string()),
        "{detail}"
    );
    assert!(detail.contains("Permission denied"), "{detail}");
    assert!(detail.contains("sudo hl-cli init"), "{detail}");
    assert!(
        detail.contains("as user '") || detail.contains("user '"),
        "{detail}"
    );
    assert!(!prompt.messages().contains("Found an interrupted"));
    Ok(())
}
