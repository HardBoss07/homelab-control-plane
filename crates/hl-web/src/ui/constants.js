// Shared console constants attached to window before every consumer
// script. The environment key pattern mirrors the server-side allowlist
// in hl_core::validation::is_valid_env_key. The secrets panel and the
// wizard validator reference it, so the pattern has one source in the
// console UI.

window.ENV_KEY_PATTERN = /^[A-Za-z_][A-Za-z0-9_]*$/;
