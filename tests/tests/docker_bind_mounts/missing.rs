use anyhow::Result;
use hl_docker::{host_path, missing_bind_dirs};
use homelab_tests::TestEnv;

use super::data_sub;

#[test]
fn missing_dirs_reports_only_missing_data_root_sources() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let www = data_sub(layout, "nextcloud", "var-www-html");
    let db = data_sub(layout, "nextcloud", "db");
    std::fs::create_dir_all(&db)?; // db already exists, only www is missing

    let yaml = format!(
        "services:\n  nextcloud:\n    image: nextcloud\n    volumes:\n      - {}:/var/www/html\n      - {}:/db\n      - /var/run/docker.sock:/sock\n",
        host_path(&www),
        host_path(&db)
    );
    let base_dir = layout.runtime_stack_dir("nextcloud");
    std::fs::create_dir_all(&base_dir)?;

    let missing = missing_bind_dirs(layout, &yaml, &base_dir)?;
    assert_eq!(
        missing.len(),
        1,
        "only the missing www directory is reported"
    );
    assert_eq!(missing[0], www.display().to_string());
    Ok(())
}
