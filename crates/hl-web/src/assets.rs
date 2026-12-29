//! Embedded operator web console assets. No build step or external dependencies.

use crate::headers::{ETAG_LEN, etag_bytes};

/// Embedded console document. It has no build step and no external
/// dependencies.
pub const INDEX_HTML: &str = include_str!("ui/index.html");
/// Console base stylesheet: page skeleton, headings, and form controls.
pub const STYLES_CSS: &str = include_str!("ui/styles.css");
/// Console component stylesheet: tables, toasts, modal, cards, and badges.
pub const STYLES_COMPONENTS_CSS: &str = include_str!("ui/styles-components.css");
/// Wizard field controls: inline password actions and volume row editor.
pub const STYLES_WIZARD_CSS: &str = include_str!("ui/styles-wizard.css");
/// Console design token stylesheet: the strict dark palette plus the
/// typography, motion, and geometry tokens. Loads before the base layer.
pub const STYLES_TOKENS_CSS: &str = include_str!("ui/styles-tokens.css");
/// Console state stylesheet: hover, pressed, and data-state hooks mapped
/// to the tokens, plus the functional status dot component. Loads after
/// the component layer so state rules win.
pub const STYLES_STATES_CSS: &str = include_str!("ui/styles-states.css");
/// Console responsive layer: the tablet and phone breakpoints for the
/// bento layout, the 44px touch-target floor, and the breakpoint type
/// scale. Loads after the state layer so breakpoints win.
pub const STYLES_RESPONSIVE_CSS: &str = include_str!("ui/styles-responsive.css");
/// Core transport half: the session-cookie fetch wrapper and TOTP checks.
pub const CORE_API_JS: &str = include_str!("ui/core-api.js");
/// Core DOM builders: the element factory, display text formatter, data
/// table builder, and pretty JSON printer. Loads before CORE_DOM_JS.
pub const CORE_DOM_BUILDERS_JS: &str = include_str!("ui/core-dom-builders.js");
/// Core DOM half: toasts, error banners, confirmation dialog, and navigation.
pub const CORE_DOM_JS: &str = include_str!("ui/core-dom.js");
/// Functional status dot builder: one dot per health indicator, colored
/// through the data-state hook in the state layer stylesheet.
pub const STATUS_DOT_JS: &str = include_str!("ui/status-dot.js");
/// Static wizard step data shared by the wizard panel.
pub const WIZARD_DATA_JS: &str = include_str!("ui/wizard-data.js");
/// Per-step field specifications: labels, required markers, and hints.
pub const WIZARD_DATA_FIELDS_JS: &str = include_str!("ui/wizard-data-fields.js");
/// Stack lifecycle action buttons: start, stop, restart, update, and remove.
/// Built by the stacks panel factory. Loads before STACKS_JS.
pub const STACKS_ACTIONS_JS: &str = include_str!("ui/stacks-actions.js");
/// Stack inventory, presets, and the strong password generator.
pub const STACKS_JS: &str = include_str!("ui/stacks.js");
/// Secret key listing, write-only entry, and TOTP-gated rotation.
pub const SECRETS_JS: &str = include_str!("ui/secrets.js");
/// Doctor, plan, apply, and backup panels with formatted output.
pub const PANELS_JS: &str = include_str!("ui/panels.js");
/// Shared console helpers: time formatting, stack dropdowns, quick ranges.
pub const HELPERS_JS: &str = include_str!("ui/helpers.js");
/// Shared action helpers: busy-guarded actions, stack selection, backup summary.
pub const UI_HELPERS_JS: &str = include_str!("ui/ui-helpers.js");
/// Apply job event stream: native EventSource follower for async apply
/// jobs, with bounded reconnects and sign-out cleanup.
pub const APPLY_STREAM_JS: &str = include_str!("ui/apply-stream.js");
/// Shared console constants: the environment key pattern mirrored from the
/// server-side validation rules. Loads before the secrets panel and the
/// wizard validator so both reference one pattern.
pub const CONSTANTS_JS: &str = include_str!("ui/constants.js");
/// Maintenance and OS status summary cards with quick actions.
pub const STATUS_JS: &str = include_str!("ui/status.js");
/// Maintenance, runtime, and OS update card rendering for the status view.
pub const STATUS_CARDS_JS: &str = include_str!("ui/status-cards.js");
/// Readable route table with a collapsed raw config panel.
pub const ROUTES_JS: &str = include_str!("ui/routes.js");
/// Log snapshots and SSE streaming with time-window pickers.
pub const LOGS_JS: &str = include_str!("ui/logs.js");
/// Log explorer auto refresh: the poll timer, quiet snapshot wiring, and
/// the sign-out stop hook. Loads before LOGS_PANEL_JS.
pub const LOGS_PANEL_AUTO_JS: &str = include_str!("ui/logs-panel-auto.js");
/// Log explorer controls: snapshot render, service dropdown, search
/// presets, and clipboard copy.
pub const LOGS_PANEL_JS: &str = include_str!("ui/logs-panel.js");
/// Audit journal query with time-window pickers and stack dropdown.
pub const JOURNAL_JS: &str = include_str!("ui/journal.js");
/// Snapshot listing and TOTP-gated restore with confirmation.
pub const RESTORE_JS: &str = include_str!("ui/restore.js");
/// TOTP-gated rollback with confirmation dialog.
pub const ROLLBACK_JS: &str = include_str!("ui/rollback.js");
/// Rolling session activity and expiry timers. Loads before AUTH_JS.
pub const AUTH_ACTIVITY_JS: &str = include_str!("ui/auth-activity.js");
/// Sign-out DOM scrub helper. Loads before AUTH_JS.
pub const AUTH_SCRUB_JS: &str = include_str!("ui/auth-scrub.js");
/// Session cookie auth flow: sign in, session restore, sign out, and the
/// plain-HTTP notice. Loaded after the core modules and before app.js.
pub const AUTH_JS: &str = include_str!("ui/auth.js");
/// Console entry point that wires the panel modules together.
pub const APP_JS: &str = include_str!("ui/app.js");
/// Client-side preset password generator for the onboarding wizard: the
/// same safe alphabet and length bounds as the server, drawn from
/// crypto.getRandomValues(). Loads before WIZARD_FORM_JS.
pub const WIZARD_PASSWORD_JS: &str = include_str!("ui/wizard-password.js");
/// Inline password Show/Hide and Copy controls. Loads before WIZARD_FORM_JS.
pub const WIZARD_FIELD_CONTROLS_JS: &str = include_str!("ui/wizard-field-controls.js");
/// Structured volume mapping row editor and serializer.
pub const WIZARD_VOLUMES_JS: &str = include_str!("ui/wizard-volumes.js");
/// Guided wizard step fields, special-case blocks, and the tunnel selector.
pub const WIZARD_FORM_JS: &str = include_str!("ui/wizard-form.js");
/// Special-case step renderers for TOTP, master key, and admin credentials.
pub const WIZARD_SPECIAL_JS: &str = include_str!("ui/wizard-special.js");
/// Source-selection preset dropdown, label swap, and build-mode sync.
pub const WIZARD_SOURCE_JS: &str = include_str!("ui/wizard-source.js");
/// Interrupted-session list with Resume and confirmed Discard actions.
pub const WIZARD_PENDING_JS: &str = include_str!("ui/wizard-pending.js");
/// Client-side mirror of the server-side wizard validation rules.
pub const WIZARD_VALIDATE_JS: &str = include_str!("ui/wizard-validate.js");
/// Guided wizard payload collection with per-step confirmation gates.
pub const WIZARD_COLLECT_JS: &str = include_str!("ui/wizard-collect.js");
/// Guided wizard session control and interrupted-session recovery.
pub const WIZARD_SESSION_JS: &str = include_str!("ui/wizard-session.js");

/// Placeholder replaced with a per-response CSP nonce.
pub(crate) const NONCE_PLACEHOLDER: &str = "__CSP_NONCE__";

const CSS: &str = "text/css; charset=utf-8";
const JS: &str = "text/javascript; charset=utf-8";

pub(crate) struct StaticAsset {
    pub(crate) path: &'static str,
    pub(crate) content_type: &'static str,
    pub(crate) body: &'static str,
    pub(crate) etag: [u8; ETAG_LEN],
}

const fn entry(path: &'static str, content_type: &'static str, body: &'static str) -> StaticAsset {
    StaticAsset {
        path,
        content_type,
        body,
        etag: etag_bytes(body.as_bytes()),
    }
}

pub(crate) const ASSETS: &[StaticAsset] = &[
    entry("/styles-tokens.css", CSS, STYLES_TOKENS_CSS),
    entry("/styles.css", CSS, STYLES_CSS),
    entry("/styles-components.css", CSS, STYLES_COMPONENTS_CSS),
    entry("/styles-wizard.css", CSS, STYLES_WIZARD_CSS),
    entry("/styles-states.css", CSS, STYLES_STATES_CSS),
    entry("/styles-responsive.css", CSS, STYLES_RESPONSIVE_CSS),
    entry("/core-api.js", JS, CORE_API_JS),
    entry("/core-dom-builders.js", JS, CORE_DOM_BUILDERS_JS),
    entry("/core-dom.js", JS, CORE_DOM_JS),
    entry("/status-dot.js", JS, STATUS_DOT_JS),
    entry("/wizard-data.js", JS, WIZARD_DATA_JS),
    entry("/wizard-data-fields.js", JS, WIZARD_DATA_FIELDS_JS),
    entry("/stacks-actions.js", JS, STACKS_ACTIONS_JS),
    entry("/stacks.js", JS, STACKS_JS),
    entry("/secrets.js", JS, SECRETS_JS),
    entry("/panels.js", JS, PANELS_JS),
    entry("/helpers.js", JS, HELPERS_JS),
    entry("/ui-helpers.js", JS, UI_HELPERS_JS),
    entry("/apply-stream.js", JS, APPLY_STREAM_JS),
    entry("/constants.js", JS, CONSTANTS_JS),
    entry("/status.js", JS, STATUS_JS),
    entry("/status-cards.js", JS, STATUS_CARDS_JS),
    entry("/routes.js", JS, ROUTES_JS),
    entry("/logs-panel-auto.js", JS, LOGS_PANEL_AUTO_JS),
    entry("/logs.js", JS, LOGS_JS),
    entry("/logs-panel.js", JS, LOGS_PANEL_JS),
    entry("/journal.js", JS, JOURNAL_JS),
    entry("/restore.js", JS, RESTORE_JS),
    entry("/rollback.js", JS, ROLLBACK_JS),
    entry("/auth-activity.js", JS, AUTH_ACTIVITY_JS),
    entry("/auth-scrub.js", JS, AUTH_SCRUB_JS),
    entry("/auth.js", JS, AUTH_JS),
    entry("/app.js", JS, APP_JS),
    entry("/wizard-password.js", JS, WIZARD_PASSWORD_JS),
    entry("/wizard-field-controls.js", JS, WIZARD_FIELD_CONTROLS_JS),
    entry("/wizard-volumes.js", JS, WIZARD_VOLUMES_JS),
    entry("/wizard-form.js", JS, WIZARD_FORM_JS),
    entry("/wizard-special.js", JS, WIZARD_SPECIAL_JS),
    entry("/wizard-source.js", JS, WIZARD_SOURCE_JS),
    entry("/wizard-validate.js", JS, WIZARD_VALIDATE_JS),
    entry("/wizard-collect.js", JS, WIZARD_COLLECT_JS),
    entry("/wizard-session.js", JS, WIZARD_SESSION_JS),
    entry("/wizard-pending.js", JS, WIZARD_PENDING_JS),
];

const _: () = assert!(
    contains_bytes(INDEX_HTML.as_bytes(), NONCE_PLACEHOLDER.as_bytes()),
    "INDEX_HTML must contain NONCE_PLACEHOLDER so CSP nonces are injected"
);

const fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return needle.is_empty();
    }
    let mut i = 0;
    while i <= haystack.len() - needle.len() {
        let mut j = 0;
        while j < needle.len() && haystack[i + j] == needle[j] {
            j += 1;
        }
        if j == needle.len() {
            return true;
        }
        i += 1;
    }
    false
}
