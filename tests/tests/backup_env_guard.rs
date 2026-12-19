//! F-04 regression coverage: backup bootstrap must unlink scoped `.env`
//! files when materialization or boot fails partway through the manifest.

#[path = "backup_env_guard/fixtures.rs"]
mod fixtures;
#[path = "backup_env_guard/materialize.rs"]
mod materialize;
#[path = "backup_env_guard/boot.rs"]
mod boot;
