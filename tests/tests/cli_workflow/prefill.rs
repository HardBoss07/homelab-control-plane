use anyhow::Result;
use hl_cli::commands::add;
use hl_core::{Manifest, SourceType};

use super::common::{Reply, ScriptedPrompt, initialized};

#[tokio::test]
async fn preset_volume_prefills_uid_and_gid_defaults() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(1),
        Reply::Text("cloud".into()),
        Reply::Select(0),
        Reply::Multi(vec![0]),
        Reply::Select(0),
        Reply::Select(2),
        Reply::Text("cloud".into()),
        Reply::Select(0),
        Reply::Confirm(true),
        Reply::Select(0),
        Reply::Confirm(true),
        Reply::Select(0),
        Reply::Confirm(true),
        Reply::Confirm(false),
        Reply::Multi(vec![0]),
        Reply::Text("33".into()),
        Reply::Text("33".into()),
        Reply::Text(String::new()),
        Reply::Confirm(false),
        Reply::Confirm(false),
    ]);
    add::run(layout, &mut prompt).await?;

    assert_eq!(
        prompt.default_for(
            "Optional UID for nextcloud:/var/www/html (Enter to keep default, clear to omit)"
        ),
        Some("33".to_owned())
    );
    assert_eq!(
        prompt.default_for(
            "Optional GID for nextcloud:/var/www/html (Enter to keep default, clear to omit)"
        ),
        Some("33".to_owned())
    );

    let manifest = Manifest::from_toml_str(&std::fs::read_to_string(layout.manifest_path())?)?;
    let stack = manifest.stacks.get("cloud").expect("cloud stack");
    assert_eq!(stack.source_type, SourceType::Preset);
    assert_eq!(stack.volumes[0].uid, Some(33));
    assert_eq!(stack.volumes[0].gid, Some(33));
    Ok(())
}

#[tokio::test]
async fn multi_service_preset_prefills_uid_and_gid_per_service() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(1),
        Reply::Text("cloud".into()),
        Reply::Select(0),
        Reply::Multi(vec![0, 1]),
        Reply::Select(0),
        Reply::Select(2),
        Reply::Text("cloud".into()),
        Reply::Select(0),
        Reply::Confirm(true),
        Reply::Select(0),
        Reply::Confirm(true),
        Reply::Select(0),
        Reply::Confirm(true),
        Reply::Confirm(false),
        Reply::Multi(vec![0, 1]),
        Reply::Text("33".into()),
        Reply::Text("33".into()),
        Reply::Text("999".into()),
        Reply::Text("999".into()),
        Reply::Text(String::new()),
        Reply::Confirm(false),
        Reply::Confirm(false),
    ]);
    add::run(layout, &mut prompt).await?;

    assert_eq!(
        prompt.default_for(
            "Optional UID for nextcloud_db:/var/lib/mysql (Enter to keep default, clear to omit)"
        ),
        Some("999".to_owned())
    );
    assert_eq!(
        prompt.default_for(
            "Optional GID for nextcloud_db:/var/lib/mysql (Enter to keep default, clear to omit)"
        ),
        Some("999".to_owned())
    );

    let manifest = Manifest::from_toml_str(&std::fs::read_to_string(layout.manifest_path())?)?;
    let stack = manifest.stacks.get("cloud").expect("cloud stack");
    let web = stack
        .volumes
        .iter()
        .find(|volume| volume.container_service == "nextcloud")
        .expect("nextcloud volume");
    assert_eq!((web.uid, web.gid), (Some(33), Some(33)));
    let db = stack
        .volumes
        .iter()
        .find(|volume| volume.container_service == "nextcloud_db")
        .expect("nextcloud_db volume");
    assert_eq!((db.uid, db.gid), (Some(999), Some(999)));
    Ok(())
}

#[tokio::test]
async fn local_dockerfile_user_prefills_uid_and_gid_defaults() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let source_dir = layout.stack_source_dir("local");
    std::fs::create_dir_all(&source_dir)?;
    std::fs::write(
        source_dir.join("Dockerfile"),
        "FROM alpine\nUSER 1000:1000\nEXPOSE 8080\nVOLUME [\"/data\"]\n",
    )?;

    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(0),
        Reply::Text("local".into()),
        Reply::Text("https://example.com/local.git".into()),
        Reply::Select(1),
        Reply::Multi(vec![0]),
        Reply::Select(0),
        Reply::Select(2),
        Reply::Text("local".into()),
        Reply::Confirm(false),
        Reply::Multi(vec![0]),
        Reply::Text("1000".into()),
        Reply::Text("1000".into()),
        Reply::Text(String::new()),
        Reply::Text(String::new()),
        Reply::Confirm(false),
        Reply::Confirm(false),
    ]);
    add::run(layout, &mut prompt).await?;

    assert_eq!(
        prompt.default_for("Optional UID for app:/data (Enter to keep default, clear to omit)"),
        Some("1000".to_owned())
    );
    assert_eq!(
        prompt.default_for("Optional GID for app:/data (Enter to keep default, clear to omit)"),
        Some("1000".to_owned())
    );

    let manifest = Manifest::from_toml_str(&std::fs::read_to_string(layout.manifest_path())?)?;
    let stack = manifest.stacks.get("local").expect("local stack");
    assert_eq!(stack.volumes[0].uid, Some(1000));
    assert_eq!(stack.volumes[0].gid, Some(1000));
    Ok(())
}
