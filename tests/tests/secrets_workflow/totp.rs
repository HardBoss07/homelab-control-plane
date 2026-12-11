use anyhow::Result;
use hl_secrets::{SecretsError, TOTP_MAX_ATTEMPTS, TotpGuard, TotpSeed, load_totp, store_totp};
use homelab_tests::TestEnv;

use super::common::{NOW, mutate_code};

#[test]
fn totp_seed_generates_uri_qr_and_verifies_time_window() -> Result<()> {
    let seed = TotpSeed::generate();
    assert_eq!(seed.secret_bytes().len(), 20);

    let uri = seed.uri("Homelab Control Plane", "admin")?;
    assert!(uri.starts_with("otpauth://totp/"), "unexpected uri: {uri}");
    assert!(uri.contains("issuer=Homelab%20Control%20Plane"));

    let qr = seed.qr_ascii("Homelab Control Plane", "admin")?;
    assert!(qr.contains("##"));
    assert!(qr.lines().count() > 20);

    let code = seed.generate_code("Homelab Control Plane", "admin", NOW)?;
    assert_eq!(code.len(), 6);
    assert!(code.chars().all(|character| character.is_ascii_digit()));
    seed.verify_code("Homelab Control Plane", "admin", &code, NOW)?;
    seed.verify_code("Homelab Control Plane", "admin", &code, NOW + 30)?;

    let wrong = mutate_code(&code);
    assert!(matches!(
        seed.verify_code("Homelab Control Plane", "admin", &wrong, NOW),
        Err(SecretsError::InvalidTotpCode(_))
    ));
    assert!(
        seed.verify_code("Homelab Control Plane", "admin", "12ab56", NOW)
            .is_err()
    );
    assert!(
        seed.verify_code("Homelab Control Plane", "admin", &code, NOW + 300)
            .is_err()
    );
    assert!(TotpSeed::from_bytes(vec![0_u8; 8]).is_err());
    Ok(())
}

#[test]
fn totp_guard_rejects_replays_and_locks_out_after_failures() -> Result<()> {
    let seed = TotpSeed::generate();
    let guard = TotpGuard::default();
    let issuer = "Homelab Control Plane";

    let code = seed.generate_code(issuer, "admin", NOW)?;
    guard.verify(&seed, issuer, "admin", &code, NOW)?;
    assert!(
        matches!(
            guard.verify(&seed, issuer, "admin", &code, NOW),
            Err(SecretsError::InvalidTotpCode(_))
        ),
        "a used code must not authorize a second action"
    );

    let next = seed.generate_code(issuer, "admin", NOW + 30)?;
    guard.verify(&seed, issuer, "admin", &next, NOW + 30)?;

    let wrong = mutate_code(&next);
    let mut failed = 0;
    for _ in 0..TOTP_MAX_ATTEMPTS {
        if guard
            .verify(&seed, issuer, "admin", &wrong, NOW + 60)
            .is_err()
        {
            failed += 1;
        }
    }
    assert_eq!(failed, TOTP_MAX_ATTEMPTS);
    let valid = seed.generate_code(issuer, "admin", NOW + 60)?;
    assert!(
        guard
            .verify(&seed, issuer, "admin", &valid, NOW + 60)
            .is_err(),
        "lockout must reject even a valid code"
    );
    let fresh = seed.generate_code(issuer, "admin", NOW + 121)?;
    guard.verify(&seed, issuer, "admin", &fresh, NOW + 121)?;
    Ok(())
}

#[test]
fn totp_seed_is_encrypted_at_rest() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = hl_secrets::VaultIdentity::generate();
    let seed = TotpSeed::generate();

    store_totp(env.layout(), &identity, &seed)?;
    let raw = std::fs::read(env.layout().totp_path())?;
    assert!(String::from_utf8_lossy(&raw).contains("BEGIN AGE ENCRYPTED FILE"));

    let loaded = load_totp(env.layout(), &identity)?;
    assert_eq!(loaded.secret_bytes(), seed.secret_bytes());

    let other = hl_secrets::VaultIdentity::generate();
    assert!(load_totp(env.layout(), &other).is_err());
    Ok(())
}
