use std::fmt;
use std::str::FromStr;

use age::secrecy::{ExposeSecret, SecretString};
use age::x25519;
use hl_core::{PathLayout, atomic_write_secret};
use totp_rs::qrcodegen_image::qrcodegen::{QrCode, QrCodeEcc};
use zeroize::Zeroizing;

use crate::error::{SecretsError, SecretsResult};
use crate::vault_model::VaultData;

/// Master age identity used to unlock the vault and TOTP seed.
pub struct VaultIdentity {
    identity: x25519::Identity,
}

impl VaultIdentity {
    /// Generates a new random x25519 identity using the operating system RNG.
    ///
    /// The classic x25519 scheme is kept because deployed vaults, the
    /// systemd credential identity, and recovery bundles all use it.
    /// age 0.13 deprecates generation in favor of post-quantum identities;
    /// migrating the vault scheme is a separate decision outside B-01.
    #[must_use]
    #[allow(deprecated)]
    pub fn generate() -> Self {
        Self {
            identity: x25519::Identity::generate(),
        }
    }

    /// Parses a Bech32 encoded age secret key.
    pub fn from_secret_key(encoded: &str) -> SecretsResult<Self> {
        let identity = x25519::Identity::from_str(encoded.trim())
            .map_err(|error| SecretsError::InvalidIdentity(error.to_string()))?;
        Ok(Self { identity })
    }

    /// Returns the public recipient string used for encryption.
    #[must_use]
    pub fn recipient_string(&self) -> String {
        self.identity.to_public().to_string()
    }

    /// Returns the secret key encoded as a zeroizing string.
    #[must_use]
    pub fn secret_key(&self) -> Zeroizing<String> {
        let secret = self.identity.to_string();
        Zeroizing::new(secret.expose_secret().to_owned())
    }

    /// Renders the secret key as a compact half-block terminal QR code for offline backup.
    pub fn qr_ascii(&self) -> SecretsResult<String> {
        let secret = self.secret_key();
        let code = QrCode::encode_text(&secret, QrCodeEcc::Medium)
            .map_err(|error| SecretsError::InvalidIdentity(error.to_string()))?;
        Ok(crate::totp::render_ascii_qr(&code))
    }

    /// Renders the public recipient as a compact half-block terminal QR code
    /// so operators can back it up without retyping the Bech32 string.
    pub fn recipient_qr_ascii(&self) -> SecretsResult<String> {
        let recipient = self.recipient_string();
        let code = QrCode::encode_text(&recipient, QrCodeEcc::Medium)
            .map_err(|error| SecretsError::InvalidIdentity(error.to_string()))?;
        Ok(crate::totp::render_ascii_qr(&code))
    }
}

impl fmt::Debug for VaultIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("VaultIdentity")
            .field("recipient", &self.recipient_string())
            .finish()
    }
}

/// Creates a new vault identity. This is the master key for a fresh node.
#[must_use]
pub fn vault_identity() -> VaultIdentity {
    VaultIdentity::generate()
}

/// Encrypts plaintext bytes to an x25519 recipient and returns an armored age document.
pub fn encrypt_with_identity(identity: &VaultIdentity, plaintext: &[u8]) -> SecretsResult<Vec<u8>> {
    let recipient = identity.identity.to_public();
    age::encrypt_and_armor(&recipient, plaintext)
        .map(String::into_bytes)
        .map_err(|error| SecretsError::Encryption(error.to_string()))
}

/// Decrypts an armored age document with an x25519 identity.
pub fn decrypt_with_identity(
    identity: &VaultIdentity,
    ciphertext: &[u8],
) -> SecretsResult<Zeroizing<Vec<u8>>> {
    let plaintext = age::decrypt(&identity.identity, ciphertext)
        .map_err(|error| SecretsError::Decryption(error.to_string()))?;
    Ok(Zeroizing::new(plaintext))
}

/// Encrypts plaintext bytes with a passphrase using age scrypt and ASCII armor.
pub fn encrypt_with_passphrase(
    passphrase: &Zeroizing<String>,
    plaintext: &[u8],
) -> SecretsResult<Vec<u8>> {
    let recipient = age::scrypt::Recipient::new(SecretString::from(passphrase.as_str().to_owned()));
    age::encrypt_and_armor(&recipient, plaintext)
        .map(String::into_bytes)
        .map_err(|error| SecretsError::Encryption(error.to_string()))
}

/// Decrypts an armored passphrase-protected age document.
pub fn decrypt_with_passphrase(
    passphrase: &Zeroizing<String>,
    ciphertext: &[u8],
) -> SecretsResult<Zeroizing<Vec<u8>>> {
    if passphrase.is_empty() {
        return Err(SecretsError::MissingKey(
            "recovery bundle passphrase is empty".to_owned(),
        ));
    }
    let identity = age::scrypt::Identity::new(SecretString::from(passphrase.as_str().to_owned()));
    let plaintext = age::decrypt(&identity, ciphertext)
        .map_err(|error| SecretsError::Decryption(error.to_string()))?;
    Ok(Zeroizing::new(plaintext))
}

/// Encrypts and atomically persists a vault to `secrets/vault.age` with mode `0600`.
pub fn save_vault(
    layout: &PathLayout,
    identity: &VaultIdentity,
    data: &VaultData,
) -> SecretsResult<()> {
    let plaintext = Zeroizing::new(data.to_toml_string()?);
    let ciphertext = encrypt_with_identity(identity, plaintext.as_bytes())?;
    atomic_write_secret(&layout.vault_path(), &ciphertext).map_err(secrets_io)
}

/// Loads and decrypts `secrets/vault.age`.
pub fn load_vault(layout: &PathLayout, identity: &VaultIdentity) -> SecretsResult<VaultData> {
    let path = layout.vault_path();
    let ciphertext = std::fs::read(&path).map_err(|source| SecretsError::Io { path, source })?;
    let plaintext = decrypt_with_identity(identity, &ciphertext)?;
    let text = std::str::from_utf8(&plaintext)
        .map_err(|error| SecretsError::Decryption(error.to_string()))?;
    VaultData::from_toml_str(text)
}

/// Loads `secrets/vault.age` when it exists, otherwise returns an empty vault.
pub fn load_vault_or_default(
    layout: &PathLayout,
    identity: &VaultIdentity,
) -> SecretsResult<VaultData> {
    if layout.vault_path().is_file() {
        load_vault(layout, identity)
    } else {
        Ok(VaultData::new())
    }
}

pub(crate) fn secrets_io(error: hl_core::CoreError) -> SecretsError {
    match error {
        hl_core::CoreError::Io { path, source } => SecretsError::Io { path, source },
        other => SecretsError::Io {
            path: std::path::PathBuf::new(),
            source: std::io::Error::other(other.to_string()),
        },
    }
}
