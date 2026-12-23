//! Master key backup material delivered per step from the identity file.
//!
//! The secret key and public recipient are shown once for the operator to
//! store, mirroring `hl-cli`. They are never written to the wizard
//! transaction journal or any log.

use hl_core::PathLayout;
use serde_json::{Value, json};

use crate::error::DaemonError;
use crate::web::ApiError;

/// Builds the sanitized MasterKeyBackup step details from the age identity.
pub(super) fn describe_backup_details(layout: &PathLayout) -> Result<Value, ApiError> {
    let identity = hl_secrets::load_identity(layout)
        .map_err(|error| ApiError::from(DaemonError::Secrets(error)))?;
    Ok(json!({
        "secret_key": identity.secret_key().to_string(),
        "recipient_string": identity.recipient_string(),
        "qr_ascii": identity.qr_ascii().map_err(secret_request_error)?,
        "recipient_qr_ascii": identity.recipient_qr_ascii().map_err(secret_request_error)?,
    }))
}

fn secret_request_error(error: hl_secrets::SecretsError) -> ApiError {
    ApiError::bad_request(error.to_string())
}
