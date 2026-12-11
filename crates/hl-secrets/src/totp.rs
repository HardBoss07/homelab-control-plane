use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard};

use hl_core::{PathLayout, atomic_write_secret};
use rand::RngCore;
use totp_rs::qrcodegen_image::qrcodegen::{QrCode, QrCodeEcc};
use totp_rs::{Algorithm, TOTP};
use zeroize::Zeroizing;

use crate::error::{SecretsError, SecretsResult};
use crate::vault::{VaultIdentity, decrypt_with_identity, encrypt_with_identity, secrets_io};

const TOTP_DIGITS: usize = 6;
const TOTP_SKEW: u8 = 1;
const TOTP_STEP_SECONDS: u64 = 30;
const TOTP_SEED_BYTES: usize = 20;

/// RFC 6238 seed material kept in zeroizing memory.
pub struct TotpSeed {
    secret: Zeroizing<Vec<u8>>,
}

impl TotpSeed {
    /// Generates a new 20-byte cryptographic seed from the operating system RNG.
    #[must_use]
    pub fn generate() -> Self {
        let mut secret = vec![0_u8; TOTP_SEED_BYTES];
        rand::rng().fill_bytes(&mut secret);
        Self {
            secret: Zeroizing::new(secret),
        }
    }

    /// Wraps existing seed bytes and validates the minimum length.
    pub fn from_bytes(secret: Vec<u8>) -> SecretsResult<Self> {
        if secret.len() < TOTP_SEED_BYTES {
            return Err(SecretsError::InvalidTotpSeed(format!(
                "seed must contain at least {TOTP_SEED_BYTES} bytes"
            )));
        }
        Ok(Self {
            secret: Zeroizing::new(secret),
        })
    }

    /// Returns the raw seed bytes.
    #[must_use]
    pub fn secret_bytes(&self) -> &[u8] {
        &self.secret
    }

    /// Builds an `otpauth://` URI for standard authenticator applications.
    pub fn uri(&self, issuer: &str, account: &str) -> SecretsResult<String> {
        Ok(self.totp(issuer, account)?.get_url())
    }

    /// Renders a scannable ASCII terminal QR code for the enrollment URI.
    pub fn qr_ascii(&self, issuer: &str, account: &str) -> SecretsResult<String> {
        let uri = self.uri(issuer, account)?;
        let code = QrCode::encode_text(&uri, QrCodeEcc::Medium)
            .map_err(|error| SecretsError::InvalidTotpSeed(error.to_string()))?;
        Ok(render_ascii_qr(&code))
    }

    /// Generates the code valid at the given Unix timestamp.
    pub fn generate_code(
        &self,
        issuer: &str,
        account: &str,
        unix_time: u64,
    ) -> SecretsResult<String> {
        Ok(self.totp(issuer, account)?.generate(unix_time))
    }

    /// Verifies a 6-digit code with one 30-second step of clock-skew tolerance.
    pub fn verify_code(
        &self,
        issuer: &str,
        account: &str,
        code: &str,
        unix_time: u64,
    ) -> SecretsResult<()> {
        if code.len() != TOTP_DIGITS || !code.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(SecretsError::InvalidTotpCode(
                "code must contain exactly 6 digits".to_owned(),
            ));
        }
        let totp = self.totp(issuer, account)?;
        let minimum_time = TOTP_STEP_SECONDS * u64::from(TOTP_SKEW);
        let checked_time = unix_time.max(minimum_time);
        if totp.check(code, checked_time) {
            Ok(())
        } else {
            Err(SecretsError::InvalidTotpCode(
                "code does not match the current time window".to_owned(),
            ))
        }
    }

    fn totp(&self, issuer: &str, account: &str) -> SecretsResult<TOTP> {
        TOTP::new(
            Algorithm::SHA1,
            TOTP_DIGITS,
            TOTP_SKEW,
            TOTP_STEP_SECONDS,
            self.secret.to_vec(),
            Some(issuer.to_owned()),
            account.to_owned(),
        )
        .map_err(|error| SecretsError::InvalidTotpSeed(error.to_string()))
    }
}

impl fmt::Debug for TotpSeed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TotpSeed")
            .field("bytes", &self.secret.len())
            .finish()
    }
}

/// Number of failed attempts before a temporary lockout.
pub const TOTP_MAX_ATTEMPTS: u32 = 5;
/// Lockout duration after repeated failures, in seconds.
pub const TOTP_LOCKOUT_SECONDS: u64 = 60;

#[derive(Debug, Default)]
struct GuardState {
    used: HashMap<String, u64>,
    failures: u32,
    locked_until: u64,
}

/// Tracks accepted codes and failed attempts to block replay and brute force.
#[derive(Debug, Default)]
pub struct TotpGuard {
    state: Mutex<GuardState>,
}

impl TotpGuard {
    /// Verifies a code once, rejecting replays and enforcing a failure lockout.
    pub fn verify(
        &self,
        seed: &TotpSeed,
        issuer: &str,
        account: &str,
        code: &str,
        unix_time: u64,
    ) -> SecretsResult<()> {
        {
            let state = self.lock();
            if unix_time < state.locked_until {
                return Err(SecretsError::InvalidTotpCode(format!(
                    "too many failed attempts; retry after {}",
                    state.locked_until
                )));
            }
        }
        let result = seed.verify_code(issuer, account, code, unix_time);
        let mut state = self.lock();
        match result {
            Ok(()) => {
                state
                    .used
                    .retain(|_, seen| unix_time.saturating_sub(*seen) < TOTP_LOCKOUT_SECONDS);
                if state.used.contains_key(code) {
                    return Err(SecretsError::InvalidTotpCode(
                        "code was already used".to_owned(),
                    ));
                }
                state.used.insert(code.to_owned(), unix_time);
                state.failures = 0;
                Ok(())
            }
            Err(error) => {
                state.failures = state.failures.saturating_add(1);
                if state.failures >= TOTP_MAX_ATTEMPTS {
                    state.failures = 0;
                    state.locked_until = unix_time.saturating_add(TOTP_LOCKOUT_SECONDS);
                }
                Err(error)
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, GuardState> {
        match self.state.lock() {
            Ok(state) => state,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

/// Encrypts and atomically stores the TOTP seed at `secrets/totp.age` with mode `0600`.
pub fn store_totp(
    layout: &PathLayout,
    identity: &VaultIdentity,
    seed: &TotpSeed,
) -> SecretsResult<()> {
    let ciphertext = encrypt_with_identity(identity, seed.secret_bytes())?;
    atomic_write_secret(&layout.totp_path(), &ciphertext).map_err(secrets_io)
}

/// Loads and decrypts the TOTP seed from `secrets/totp.age`.
pub fn load_totp(layout: &PathLayout, identity: &VaultIdentity) -> SecretsResult<TotpSeed> {
    let path = layout.totp_path();
    let ciphertext = std::fs::read(&path).map_err(|source| SecretsError::Io { path, source })?;
    let plaintext = decrypt_with_identity(identity, &ciphertext)?;
    TotpSeed::from_bytes(plaintext.to_vec())
}

fn render_ascii_qr(code: &QrCode) -> String {
    const BORDER: i32 = 2;
    let size = code.size();
    let mut rendered = String::new();
    for y in -BORDER..size + BORDER {
        for x in -BORDER..size + BORDER {
            let dark = (0..size).contains(&x) && (0..size).contains(&y) && code.get_module(x, y);
            rendered.push_str(if dark { "##" } else { "  " });
        }
        rendered.push('\n');
    }
    rendered
}
