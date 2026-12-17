//! Webhook providers, their signature headers, delivery ids, and secret keys.

use hl_core::GITHUB_WEBHOOK_SECRET_KEY;

/// Supported inbound webhook providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    GitHub,
    Forgejo,
    Registry,
    Generic,
}

impl Provider {
    /// Resolves a provider from the `/webhooks/<name>` path segment.
    #[must_use]
    pub fn from_path(name: &str) -> Option<Self> {
        match name {
            "github" => Some(Self::GitHub),
            "forgejo" => Some(Self::Forgejo),
            "registry" => Some(Self::Registry),
            "generic" => Some(Self::Generic),
            _ => None,
        }
    }

    /// Header carrying the HMAC signature.
    #[must_use]
    pub fn signature_header(self) -> &'static str {
        match self {
            Self::GitHub => "x-hub-signature-256",
            Self::Forgejo => "x-forgejo-signature",
            Self::Registry => "x-registry-signature",
            Self::Generic => "x-webhook-signature",
        }
    }

    /// Headers that may carry a unique delivery id, tried in order.
    #[must_use]
    pub fn delivery_headers(self) -> &'static [&'static str] {
        match self {
            Self::GitHub => &["x-github-delivery"],
            Self::Forgejo => &["x-forgejo-delivery", "x-gitea-delivery"],
            Self::Registry => &["x-registry-delivery", "x-request-id"],
            Self::Generic => &["x-webhook-delivery"],
        }
    }

    /// Header naming the event kind.
    #[must_use]
    pub fn event_header(self) -> &'static str {
        match self {
            Self::GitHub => "x-github-event",
            Self::Forgejo => "x-forgejo-event",
            Self::Registry => "x-registry-event",
            Self::Generic => "x-webhook-event",
        }
    }

    /// Vault admin keys holding the provider secret, tried in order.
    #[must_use]
    pub fn secret_keys(self) -> &'static [&'static str] {
        match self {
            Self::GitHub => &[GITHUB_WEBHOOK_SECRET_KEY],
            Self::Forgejo => &["FORGEJO_WEBHOOK_SECRET", "GITEA_WEBHOOK_SECRET"],
            Self::Registry => &["REGISTRY_WEBHOOK_SECRET"],
            Self::Generic => &["GENERIC_WEBHOOK_SECRET"],
        }
    }

    /// Whether signatures carry a `sha256=` prefix.
    #[must_use]
    pub fn signature_has_prefix(self) -> bool {
        !matches!(self, Self::Forgejo)
    }
}
