use anyhow::Result;
use hl_core::PathLayout;
use hl_secrets::{VaultIdentity, load_vault, save_vault};
use homelab_tests::TestEnv;

use super::common::sample_vault;

#[test]
fn path_layout_root_is_used_for_all_artifacts() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = PathLayout::new(env.layout().root());
    let identity = VaultIdentity::generate();
    save_vault(&layout, &identity, &sample_vault())?;

    assert!(layout.vault_path().starts_with(env.layout().root()));
    let rendered = load_vault(&layout, &identity)?.to_toml_string()?;
    assert!(rendered.contains("web_app"));
    Ok(())
}
