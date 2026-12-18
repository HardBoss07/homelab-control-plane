use anyhow::Result;
use hl_secrets::{SecretsError, TOTP_MAX_ATTEMPTS, TotpGuard, TotpSeed, load_totp, store_totp};
use homelab_tests::TestEnv;

use super::common::{NOW, mutate_code};

fn assert_half_block_qr(qr: &str) {
    assert!(qr.ends_with('\n'));
    let lines: Vec<&str> = qr.lines().collect();
    let width = lines.first().map_or(0, |line| line.chars().count());
    assert!(width > 10, "QR must be wide enough to contain a matrix");
    assert!(lines.iter().all(|line| line.chars().count() == width));
    assert_eq!(
        lines.len(),
        width.div_ceil(2),
        "half-block height must be half the module span rounded up"
    );
    assert!(
        qr.chars()
            .all(|character| matches!(character, ' ' | '▄' | '▀' | '█' | '\n')),
        "QR must use only half-block characters and newlines"
    );
    assert!(
        qr.contains(' ') && qr.contains('▄') && qr.contains('▀') && qr.contains('█'),
        "QR must render dark modules, light modules, and mixed pairs"
    );
    let border = "█".repeat(2);
    assert!(
        lines
            .iter()
            .all(|line| line.starts_with(&border) && line.ends_with(&border)),
        "left and right quiet zones must be light modules"
    );
    assert!(
        lines[0] == "█".repeat(width) && lines[lines.len() - 1] == "█".repeat(width),
        "top and bottom quiet zones must be light modules"
    );
}

#[test]
fn totp_seed_generates_uri_qr_and_verifies_time_window() -> Result<()> {
    let seed = TotpSeed::generate();
    assert_eq!(seed.secret_bytes().len(), 20);

    let uri = seed.uri("Homelab Control Plane", "admin")?;
    assert!(uri.starts_with("otpauth://totp/"), "unexpected uri: {uri}");
    assert!(uri.contains("issuer=Homelab%20Control%20Plane"));

    let qr = seed.qr_ascii("Homelab Control Plane", "admin")?;
    assert_half_block_qr(&qr);
    assert!(qr.lines().count() > 10);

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
fn canonical_totp_issuer_trims_and_falls_back_with_verification_parity() -> Result<()> {
    use hl_secrets::{TOTP_ACCOUNT, TOTP_ISSUER, canonical_totp_issuer};

    assert_eq!(canonical_totp_issuer(Some("  node-alpha  ")), "node-alpha");
    assert_eq!(canonical_totp_issuer(Some("")), TOTP_ISSUER);
    assert_eq!(canonical_totp_issuer(Some("   ")), TOTP_ISSUER);
    assert_eq!(canonical_totp_issuer(None), TOTP_ISSUER);

    let seed = TotpSeed::generate();
    let node_issuer = canonical_totp_issuer(Some(" node-alpha "));
    let fallback_issuer = canonical_totp_issuer(Some("  "));
    assert_eq!(fallback_issuer, TOTP_ISSUER);

    let node_code = seed.generate_code(node_issuer, TOTP_ACCOUNT, NOW)?;
    let fallback_code = seed.generate_code(fallback_issuer, TOTP_ACCOUNT, NOW)?;
    assert_eq!(
        node_code, fallback_code,
        "labels must not change RFC 6238 codes"
    );
    seed.verify_code(fallback_issuer, TOTP_ACCOUNT, &node_code, NOW)?;
    seed.verify_code(node_issuer, TOTP_ACCOUNT, &fallback_code, NOW)?;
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
fn totp_replay_state_is_scoped_to_seed_and_time_step() {
    let first = TotpSeed::generate();
    let second = TotpSeed::generate();

    let step_start = (NOW / 30) * 30;
    assert_eq!(
        TotpGuard::replay_key(&first, step_start),
        TotpGuard::replay_key(&first, step_start + 29)
    );
    assert_ne!(
        TotpGuard::replay_key(&first, step_start),
        TotpGuard::replay_key(&first, step_start + 30)
    );
    assert_ne!(
        TotpGuard::replay_key(&first, step_start),
        TotpGuard::replay_key(&second, step_start)
    );
}

#[test]
fn totp_lockout_survives_restart() -> Result<()> {
    let env = TestEnv::new()?;
    let seed = TotpSeed::generate();
    let issuer = "Homelab Control Plane";
    let wrong = mutate_code(&seed.generate_code(issuer, "admin", NOW)?);

    let guard = TotpGuard::load(env.layout());
    for _ in 0..TOTP_MAX_ATTEMPTS {
        assert!(guard.verify(&seed, issuer, "admin", &wrong, NOW).is_err());
    }
    drop(guard);
    assert!(env.layout().runtime_dir().join("totp_guard.toml").is_file());

    let reloaded = TotpGuard::load(env.layout());
    let valid = seed.generate_code(issuer, "admin", NOW + 1)?;
    assert!(
        reloaded
            .verify(&seed, issuer, "admin", &valid, NOW + 1)
            .is_err(),
        "a persisted lockout must reject a valid code after restart"
    );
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
