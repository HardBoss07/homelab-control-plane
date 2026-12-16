//! Built-in companion preset images exposed through inspection.

use anyhow::Result;
use hl_inspect::builtin_presets;

#[test]
fn immich_preset_exposes_companion_images() -> Result<()> {
    let builtins = builtin_presets();
    let immich = builtins
        .iter()
        .find(|preset| preset.name == "immich")
        .expect("immich preset");
    let inspected = immich.to_inspected_source();
    let database = inspected
        .services
        .iter()
        .find(|service| service.name == "database")
        .expect("immich database service");
    assert_eq!(database.image.as_deref(), Some("postgres:16-alpine"));
    let redis = inspected
        .services
        .iter()
        .find(|service| service.name == "redis")
        .expect("immich redis service");
    assert_eq!(redis.image.as_deref(), Some("redis:7-alpine"));
    Ok(())
}
