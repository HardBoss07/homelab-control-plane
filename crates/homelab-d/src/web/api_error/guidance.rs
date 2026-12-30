//! Title and remediation guidance for the structured error schema.

use axum::http::StatusCode;

/// Short human label and exact fix for every stable error code. Domain
/// codes match first; anything else falls back to the status class.
pub(super) fn guidance(code: &str, status: StatusCode) -> (&'static str, &'static str) {
    match code {
        "validation_failed" => ("Invalid request", "Correct the named field, then retry."),
        "unknown_stack" => (
            "Unknown stack",
            "Run `hl-cli add <stack>` or pick a configured stack.",
        ),
        "invalid_signature" => (
            "Invalid signature",
            "Check the webhook secret on GitHub and on the daemon, then retry.",
        ),
        "missing_credential" => (
            "Missing credential",
            "Store the credential in the vault with `hl-cli secret set`, then retry.",
        ),
        "key_exists" => (
            "Secret key already exists",
            "The value was not overwritten; use rotate for daemon-generated secrets.",
        ),
        "key_not_found" => (
            "Secret key not found",
            "Store the secret with set before rotating it.",
        ),
        "wizard_session_active" => (
            "Wizard session active",
            "Finish or abort the active wizard session, then retry.",
        ),
        "backup_not_configured" => (
            "Backup not configured",
            "Set a backup pre-hook for this stack, then retry.",
        ),
        "backup_disabled" => (
            "Backup disabled",
            "Enable backups for this stack, then retry.",
        ),
        "missing_backup_credentials" => (
            "Missing backup credentials",
            "Store the backup credentials in the vault, then retry.",
        ),
        "invalid_regex" => (
            "Invalid regular expression",
            "Fix the pattern syntax, or use mode=substring for a literal search, then retry.",
        ),
        _ => match status.as_u16() {
            400 => (
                "Invalid request",
                "Fix the reported field or query parameter, then retry.",
            ),
            401 => (
                "Unauthorized",
                "Authenticate with a valid bearer token or session cookie.",
            ),
            403 => (
                "Forbidden",
                "Check the access policy for this endpoint, then retry.",
            ),
            404 => (
                "Not found",
                "Verify the requested resource exists, then retry.",
            ),
            405 => (
                "Method not allowed",
                "Use the documented HTTP method for this endpoint.",
            ),
            409 => ("Conflict", "Resolve the conflicting state, then retry."),
            413 => (
                "Payload too large",
                "Send a smaller request body, then retry.",
            ),
            415 => (
                "Unsupported media type",
                "Send a JSON body with Content-Type: application/json.",
            ),
            429 => (
                "Rate limited",
                "Wait for the cooldown to expire, then retry.",
            ),
            code if code >= 500 => ("Internal error", "Inspect the homelab-d logs, then retry."),
            _ => ("Request failed", "Read the detail message, then retry."),
        },
    }
}
