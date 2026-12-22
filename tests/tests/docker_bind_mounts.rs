//! Bind-mount source validation and pre-creation for rendered Compose files.
//!
//! Docker rejects `compose up` when a bind source directory does not exist on
//! the host. The gate extracts bind sources, refuses traversal and symlink
//! escapes out of the data directory, and creates the missing directories
//! before Compose starts. Sources outside the data directory are left to
//! Docker, which reports them itself.

use std::path::PathBuf;

use anyhow::Result;
use hl_core::PathLayout;
use hl_docker::{ComposeInvocation, bind_sources, ensure_bind_mount_dirs, host_path};
use homelab_tests::TestEnv;

#[path = "docker_bind_mounts/missing.rs"]
mod missing;

/// Writes a Compose file into the runtime stack directory and returns the
/// invocation that points at it, mirroring `invocation_for_stack`.
fn write_compose(layout: &PathLayout, stack: &str, yaml: &str) -> Result<ComposeInvocation> {
    let dir = layout.runtime_stack_dir(stack);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("compose.yml");
    std::fs::write(&path, yaml)?;
    Ok(ComposeInvocation {
        project: stack.to_owned(),
        files: vec![path],
        env_file: None,
        workdir: dir,
    })
}

/// Builds the absolute host path of a stack data subdirectory.
fn data_sub(layout: &PathLayout, stack: &str, subpath: &str) -> PathBuf {
    layout.stack_data_dir(stack).join(subpath)
}

#[test]
fn bind_sources_extracts_binds_and_skips_named_volumes() -> Result<()> {
    let short = r#"
services:
  web:
    image: nginx
    volumes:
      - /srv/homelab/data/nextcloud/var-www-html:/var/www/html
      - ./local-data:/app/data
      - ~/home-data:/home/data
      - named_volume:/data
"#;
    let sources = bind_sources(short)?;
    let collected: Vec<&str> = sources.iter().map(|s| s.source.as_str()).collect();
    assert_eq!(collected.len(), 3, "named volumes must be skipped");
    assert_eq!(collected[0], "/srv/homelab/data/nextcloud/var-www-html");
    assert_eq!(collected[1], "./local-data");
    assert_eq!(collected[2], "~/home-data");
    assert!(
        sources.iter().all(|s| s.service == "web"),
        "service captured"
    );

    let long = r#"
services:
  db:
    image: postgres
    volumes:
      - type: bind
        source: /srv/homelab/data/nextcloud/db
        target: /var/lib/postgresql/data
      - type: volume
        source: pg_data
        target: /wal
"#;
    let sources = bind_sources(long)?;
    assert_eq!(sources.len(), 1, "only the bind-type entry is extracted");
    assert_eq!(sources[0].source, "/srv/homelab/data/nextcloud/db");
    assert_eq!(sources[0].service, "db");
    Ok(())
}

#[test]
fn ensure_creates_missing_nextcloud_data_dirs() -> Result<()> {
    // Regression for the live failure: absent bind sources must be created
    // before `compose up`.
    let env = TestEnv::new()?;
    let layout = env.layout();
    let www = data_sub(layout, "nextcloud", "var-www-html");
    let db = data_sub(layout, "nextcloud", "db");
    assert!(!www.exists());
    assert!(!db.exists());

    let yaml = format!(
        "services:\n  nextcloud:\n    image: nextcloud\n    volumes:\n      - {}:/var/www/html\n      - {}:/db\n",
        host_path(&www),
        host_path(&db)
    );
    let invocation = write_compose(layout, "nextcloud", &yaml)?;
    let created = ensure_bind_mount_dirs(layout, &invocation)?;

    assert!(
        www.is_dir(),
        "var-www-html must be created before compose up"
    );
    assert!(db.is_dir(), "the db data directory must be created");
    assert_eq!(created.len(), 2, "both missing directories are reported");
    Ok(())
}

#[test]
fn ensure_skips_existing_sources_and_file_mounts() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let existing = data_sub(layout, "web_app", "cache");
    std::fs::create_dir_all(&existing)?;
    let file_mount = data_sub(layout, "web_app", "config.yml");
    std::fs::write(&file_mount, b"key: value\n")?;

    let yaml = format!(
        "services:\n  web:\n    image: nginx\n    volumes:\n      - {}:/cache\n      - {}:/config.yml\n",
        host_path(&existing),
        host_path(&file_mount)
    );
    let invocation = write_compose(layout, "web_app", &yaml)?;
    let created = ensure_bind_mount_dirs(layout, &invocation)?;

    assert!(
        created.is_empty(),
        "existing and file sources are not recreated"
    );
    assert!(existing.is_dir());
    assert!(file_mount.is_file(), "a file mount is never overwritten");
    Ok(())
}

#[test]
fn ensure_ignores_sources_outside_the_data_root() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    // Docker reports a missing socket or host file; the gate creates nothing
    // outside the data directory.
    let yaml = "services:\n  agent:\n    image: agent\n    volumes:\n      - /var/run/docker.sock:/var/run/docker.sock\n";
    let invocation = write_compose(layout, "agent", yaml)?;
    let created = ensure_bind_mount_dirs(layout, &invocation)?;

    assert!(
        created.is_empty(),
        "sources outside the data root go to Docker"
    );
    Ok(())
}

#[test]
fn ensure_rejects_parent_traversal_under_the_data_root() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    // A source under the data root that contains `..` escapes by traversal.
    let escaping = layout.data_dir().join("nextcloud/../escape-target");
    let yaml = format!(
        "services:\n  web:\n    image: nginx\n    volumes:\n      - {}:/data\n",
        host_path(&escaping)
    );
    let invocation = write_compose(layout, "web", &yaml)?;
    let result = ensure_bind_mount_dirs(layout, &invocation);

    assert!(
        result.is_err(),
        "a '..' source under the data root is rejected"
    );
    match result {
        Err(err) => assert!(
            err.to_string().contains("data directory"),
            "escape explained"
        ),
        Ok(_) => anyhow::bail!("traversal source must be rejected, not created"),
    }
    Ok(())
}

#[test]
fn ensure_rejects_symlink_escape_out_of_the_data_root() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    // A symlink inside the data directory pointing outside must not be
    // followed into directory creation.
    let outside = layout.root().join("outside-target");
    std::fs::create_dir_all(&outside)?;
    let nextcloud = layout.data_dir().join("nextcloud");
    std::fs::create_dir_all(&nextcloud)?;
    std::os::unix::fs::symlink(&outside, nextcloud.join("escape"))?;
    let escaping = nextcloud.join("escape").join("missing-subdir");

    let yaml = format!(
        "services:\n  web:\n    image: nginx\n    volumes:\n      - {}:/data\n",
        host_path(&escaping)
    );
    let invocation = write_compose(layout, "web", &yaml)?;
    let result = ensure_bind_mount_dirs(layout, &invocation);

    assert!(
        result.is_err(),
        "a symlink escaping the data root is rejected"
    );
    match result {
        Err(err) => assert!(err.to_string().contains("symlink"), "symlink named"),
        Ok(_) => anyhow::bail!("symlink escape must be rejected, not created"),
    }
    Ok(())
}

#[test]
fn ensure_rejects_dangling_symlink_under_the_data_root() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let nextcloud = layout.data_dir().join("nextcloud");
    std::fs::create_dir_all(&nextcloud)?;
    let missing_target = layout.root().join("does-not-exist");
    std::os::unix::fs::symlink(&missing_target, nextcloud.join("dangling"))?;
    let dangling = nextcloud.join("dangling");

    let yaml = format!(
        "services:\n  web:\n    image: nginx\n    volumes:\n      - {}:/data\n",
        host_path(&dangling)
    );
    let invocation = write_compose(layout, "web", &yaml)?;
    let result = ensure_bind_mount_dirs(layout, &invocation);

    assert!(
        result.is_err(),
        "a dangling symlink under the data root must be rejected"
    );
    match result {
        Err(err) => assert!(err.to_string().contains("symlink"), "symlink named"),
        Ok(_) => anyhow::bail!("dangling symlink must be rejected"),
    }
    Ok(())
}
