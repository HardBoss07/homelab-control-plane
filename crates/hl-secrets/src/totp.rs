use std::fmt;

use hl_core::{PathLayout, atomic_write_secret};
use rand::RngCore;
use totp_rs::qrcodegen_image::qrcodegen::{QrCode, QrCodeEcc};
use totp_rs::{Algorithm, TOTP};
use zeroize::Zeroizing;

use crate::error::{SecretsError, SecretsResult};
use crate::vault::{VaultIdentity, decrypt_with_identity, encrypt_with_identity, secrets_io};

pub const TOTP_DIGITS: usize = 6;
/// Default TOTP issuer label shown in authenticator applications.
pub const TOTP_ISSUER: &str = "Homelab Control Plane";
/// Default TOTP account label shown in authenticator applications.
pub const TOTP_ACCOUNT: &str = "admin";
const TOTP_SKEW: u8 = 1;
pub(crate) const TOTP_STEP_SECONDS: u64 = 30;
const TOTP_SEED_BYTES: usize = 20;

/// TOTP issuer policy: trimmed manifest node name when non-empty, else [`TOTP_ISSUER`].
///
/// RFC 6238 codes derive from the seed and time counter alone, so unifying labels
/// preserves verification of existing enrollments. Manifest-less callers keep `TOTP_ISSUER`.
#[must_use]
pub fn canonical_totp_issuer(node_name: Option<&str>) -> &str {
    match node_name.map(str::trim) {
        Some(name) if !name.is_empty() => name,
        _ => TOTP_ISSUER,
    }
}

mod guard;

pub use guard::{TOTP_LOCKOUT_SECONDS, TOTP_MAX_ATTEMPTS, TotpGuard};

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

    /// Wraps existing seed bytes without an intermediate plaintext buffer.
    pub fn from_slice(secret: &[u8]) -> SecretsResult<Self> {
        if secret.len() < TOTP_SEED_BYTES {
            return Err(SecretsError::InvalidTotpSeed(format!(
                "seed must contain at least {TOTP_SEED_BYTES} bytes"
            )));
        }
        Ok(Self {
            secret: Zeroizing::new(secret.to_vec()),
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

    /// Renders a compact half-block terminal QR code for the enrollment URI.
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
        self.verify_code_step(issuer, account, code, unix_time)
            .map(|_| ())
    }

    /// Verifies a code and returns the 30-second step it matched.
    pub fn verify_code_step(
        &self,
        issuer: &str,
        account: &str,
        code: &str,
        unix_time: u64,
    ) -> SecretsResult<u64> {
        if code.len() != TOTP_DIGITS || !code.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(SecretsError::InvalidTotpCode(format!(
                "code must contain exactly {TOTP_DIGITS} digits"
            )));
        }
        let totp = self.totp(issuer, account)?;
        let current = unix_time / TOTP_STEP_SECONDS;
        let skew = u64::from(TOTP_SKEW);
        for step in current.saturating_sub(skew)..=current.saturating_add(skew) {
            if totp.check(code, step * TOTP_STEP_SECONDS) {
                return Ok(step);
            }
        }
        Err(SecretsError::InvalidTotpCode(
            "code does not match the current time window".to_owned(),
        ))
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

/// Renders a QR code as dark-on-light half-block terminal output.
///
/// The quiet zone extends `BORDER` modules around every side. Each character
/// packs two vertical modules, so the output spans `size + 2 * BORDER`
/// columns and `(size + 2 * BORDER).div_ceil(2)` rows.
pub(crate) fn render_ascii_qr(code: &QrCode) -> String {
    // Quiet-zone width in QR modules on every side. The QR specification
    // requires 4; it stays at 2 for compact terminal output until an
    // authenticator phone scan confirms readability.
    const BORDER: i32 = 2;
    let size = code.size();
    let span = size + 2 * BORDER;
    let mut rendered = String::new();
    let mut row = 0;
    while row < span {
        let top_y = row - BORDER;
        let bottom_y = row + 1 - BORDER;
        for column in 0..span {
            let x = column - BORDER;
            let top_dark = is_dark_module(code, x, top_y);
            let bottom_dark = is_dark_module(code, x, bottom_y);
            rendered.push(match (top_dark, bottom_dark) {
                (true, true) => ' ',
                (true, false) => '▄',
                (false, true) => '▀',
                (false, false) => '█',
            });
        }
        rendered.push('\n');
        row += 2;
    }
    rendered
}

fn is_dark_module(code: &QrCode, x: i32, y: i32) -> bool {
    let size = code.size();
    (0..size).contains(&x) && (0..size).contains(&y) && code.get_module(x, y)
}
