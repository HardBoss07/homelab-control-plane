//! The guided init flow walks the operator through master key confirmation,
//! TOTP enrollment, and admin credentials, so it must refuse scripted
//! non-interactive sessions instead of half-committing state.

use anyhow::Result;
use hl_cli::commands::init;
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
