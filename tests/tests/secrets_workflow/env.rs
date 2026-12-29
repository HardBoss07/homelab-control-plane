use anyhow::Result;
use hl_secrets::{
    SecretsError, VaultData, escape_env_value, materialize_cf_dns_token,
    materialize_cf_dns_token_for_key, render_env_file, unescape_env_value,
};
use homelab_tests::TestEnv;

use super::common::sample_vault;

#[test]
#[allow(deprecated)]
fn scoped_env_contains_only_selected_stack_keys() -> Result<()> {
    let env = TestEnv::new()?;
    let vault = sample_vault();
    let keys = vec!["DATABASE_URL".to_owned(), "JWT_SECRET".to_owned()];

    let path = hl_secrets::materialize_stack_env(env.layout(), "web_app", &vault, &keys)?;
    assert_eq!(
        path,
        env.layout().service_env_file("web_app", "web_app"),
        "the wrapper writes the per-service file for the inferred service"
    );
    let rendered = std::fs::read_to_string(&path)?;
    assert!(rendered.contains("DATABASE_URL=postgres://user:pass@db/app"));
    assert!(rendered.contains("JWT_SECRET=jwt-value"));
    assert!(!rendered.contains("admin-token"));
    assert!(!rendered.contains("other-value"));

    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(&path)?.permissions().mode() & 0o777;
    assert_eq!(
        mode, 0o600,
        "scoped .env must be readable only by the owner"
    );
    for dir in [
        env.layout().runtime_env_dir(),
        env.layout().stack_env_dir("web_app"),
    ] {
        let dir_mode = std::fs::metadata(&dir)?.permissions().mode() & 0o777;
        assert_eq!(
            dir_mode,
            0o700,
            "runtime .env directory {} must be owner-only",
            dir.display()
        );
    }

    let other = hl_secrets::materialize_stack_env(env.layout(), "other", &vault, &[])?;
    assert_ne!(path, other, "each stack materializes its own .env file");

    hl_secrets::remove_stack_env(env.layout(), "web_app")?;
    assert!(!path.exists(), "remove_stack_env must unlink the file");
    assert!(
        !env.layout().stack_env_dir("web_app").exists(),
        "remove_stack_env must remove the stack env directory"
    );
    hl_secrets::remove_stack_env(env.layout(), "web_app")?;

    let missing = vec!["MISSING_KEY".to_owned()];
    assert!(matches!(
        hl_secrets::materialize_stack_env(env.layout(), "web_app", &vault, &missing),
        Err(SecretsError::MissingKey(_))
    ));
    assert!(hl_secrets::materialize_stack_env(env.layout(), "ghost", &vault, &keys).is_err());
    Ok(())
}

#[test]
fn env_values_are_escaped_for_compose_parsing() -> Result<()> {
    assert_eq!(escape_env_value("plain"), "plain");
    assert_eq!(escape_env_value(""), "\"\"");
    assert_eq!(escape_env_value("hello world"), "'hello world'");
    assert_eq!(escape_env_value("cost is $5"), "'cost is $5'");
    assert_eq!(escape_env_value("line1\nline2"), "'line1\nline2'");
    assert_eq!(escape_env_value("isn't"), "\"isn't\"");
    assert_eq!(escape_env_value("a\\b\"c\n$d"), "'a\\b\"c\n$d'");
    assert_eq!(escape_env_value("a'b\"c\n$d"), "\"a'b\\\"c\\n\\$d\"");

    let entries = vec![
        ("APP_NAME".to_owned(), "my app".to_owned()),
        ("MULTILINE".to_owned(), "one\ntwo".to_owned()),
    ];
    let rendered = render_env_file(&entries)?;
    assert_eq!(rendered, "APP_NAME='my app'\nMULTILINE='one\ntwo'\n");

    assert!(render_env_file(&[("BAD-KEY".to_owned(), "x".to_owned())]).is_err());
    Ok(())
}

#[test]
fn escape_and_unescape_round_trip_compose_values() {
    // Mirrors the quote handling in the hl-backup snapshot env parser so the
    // writer and reader stay coupled through a single tested pair.
    fn round_trip(value: &str) -> String {
        let escaped = escape_env_value(value);
        if escaped.len() >= 2 && escaped.starts_with('\'') && escaped.ends_with('\'') {
            return escaped[1..escaped.len() - 1].to_owned();
        }
        if escaped.len() >= 2 && escaped.starts_with('"') && escaped.ends_with('"') {
            return unescape_env_value(&escaped[1..escaped.len() - 1]);
        }
        escaped
    }

    for value in [
        "plain",
        "",
        "hello world",
        "line1\nline2",
        "isn't",
        "tab\there'x",
        "a'b\"c\n$d",
        "dollar$and\\slash'",
        "back\\slash",
    ] {
        assert_eq!(
            round_trip(value),
            value,
            "round trip must preserve {value:?}"
        );
    }

    // Unknown escapes and a trailing backslash are preserved verbatim.
    assert_eq!(unescape_env_value("keep\\q"), "keep\\q");
    assert_eq!(unescape_env_value("trailing\\"), "trailing\\");
}

#[test]
fn cf_dns_token_lookup_is_case_tolerant_and_honors_manifest_key() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut vault = VaultData::new();
    vault.set_admin("cf_api_token", "legacy-token");
    assert!(materialize_cf_dns_token(layout, &vault)?);
    assert_eq!(
        std::fs::read_to_string(layout.cf_dns_token_path())?,
        "legacy-token"
    );

    let mut custom = VaultData::new();
    custom.set_admin("my_cf_token", "custom-token");
    assert!(materialize_cf_dns_token_for_key(
        layout,
        &custom,
        "MY_CF_TOKEN"
    )?);
    assert_eq!(
        std::fs::read_to_string(layout.cf_dns_token_path())?,
        "custom-token"
    );
    assert_eq!(
        custom.admin_value_case_tolerant("My_Cf_Token"),
        Some("custom-token"),
        "declared, uppercase, and lowercase spellings must resolve"
    );
    Ok(())
}
