use anyhow::Result;
use hl_inspect::{DEFAULT_SECRET_BYTES, generate_secret, scan_compose_secrets};

#[test]
fn compose_scanner_finds_unique_variable_references_and_generates_secrets() -> Result<()> {
    let compose = r#"
services:
  app:
    environment:
      DATABASE_URL: ${DATABASE_URL:-postgres://app@db/app}
      JWT_SECRET: ${JWT_SECRET:?required}
      EXISTING: ${DATABASE_URL}
      ESCAPED: ${NOT_A_REF:-}
      INVALID: ${9BAD}
"#;
    let references = scan_compose_secrets(compose);
    assert_eq!(
        references
            .iter()
            .map(|reference| reference.key.as_str())
            .collect::<Vec<_>>(),
        vec!["DATABASE_URL", "JWT_SECRET", "NOT_A_REF"]
    );
    assert_eq!(
        references[0].default.as_deref(),
        Some("postgres://app@db/app")
    );
    assert_eq!(references[1].default, None);

    let first = generate_secret(16);
    let second = generate_secret(16);
    assert_eq!(first.len(), 32);
    assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(first, second);
    assert_eq!(DEFAULT_SECRET_BYTES, 32);
    Ok(())
}
