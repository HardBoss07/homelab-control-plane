use anyhow::Result;
use hl_cli::commands::add;
use hl_core::Manifest;

use crate::common::{Reply, ScriptedPrompt, initialized};

#[tokio::test]
async fn add_skips_apply_prompt_when_not_interactive() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let responses = vec![
        Reply::Select(1),
        Reply::Select(1),
        Reply::Text("media".into()),
        Reply::Multi(vec![0]),
        Reply::Select(0),
        Reply::Confirm(true),
        Reply::Select(2),
        Reply::Text("media".into()),
        Reply::Confirm(true),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Multi(vec![0]),
        Reply::Text(String::new()),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Confirm(false),
        Reply::Confirm(true),
    ];
    let mut prompt = ScriptedPrompt::new_non_interactive(responses);
    add::run(layout, &mut prompt).await?;

    assert!(
        prompt
            .messages()
            .contains("Non-interactive session: skipping the apply prompt")
    );
    assert!(
        !prompt
            .confirm_labels()
            .iter()
            .any(|label| label.contains("Apply changes"))
    );
    let manifest = Manifest::from_toml_str(&std::fs::read_to_string(layout.manifest_path())?)?;
    assert!(manifest.stacks.contains_key("media"));
    Ok(())
}
