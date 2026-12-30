//! Ghost-text prompt state machine and shared input validators.

use hl_cli::prompts::ghost::{CsiAction, EnterAction, GhostState, classify_csi, utf8_lead_width};
use hl_cli::prompts::validators;

#[test]
fn default_ghost_renders_dim_italic_and_accepts_on_enter() {
    let mut state = GhostState::new("Stack name", Some("nextcloud"), true);
    assert!(state.ghost_visible());
    let styled = state.render(true);
    assert!(styled.contains("? Stack name "));
    assert!(styled.contains("\u{1b}[2;3mnextcloud\u{1b}[0m"));
    assert!(!styled.contains("(nextcloud)"));
    assert_eq!(state.enter(), EnterAction::Accepted);
    assert_eq!(state.buffer(), "nextcloud");
    assert!(!state.ghost_visible());
    assert!(!state.render(true).contains("\u{1b}[2;3m"));
    state.insert_char('2');
    assert_eq!(state.buffer(), "nextcloud2");
    assert_eq!(state.enter(), EnterAction::Submit("nextcloud2".to_owned()));
}

#[test]
fn typing_and_clearing_hides_ghost_so_empty_submission_omits() {
    let mut state = GhostState::new("UID", Some("33"), true);
    state.insert_char('4');
    assert!(!state.ghost_visible());
    assert!(!state.render(true).contains("\u{1b}[2;3m"));
    state.backspace();
    assert!(state.buffer().is_empty());
    assert!(!state.ghost_visible());
    assert_eq!(state.enter(), EnterAction::Submit(String::new()));
}

#[test]
fn hint_ghost_is_not_accepted_as_a_value() {
    let state = GhostState::new("Node name", Some("node-01"), false);
    assert!(state.ghost_visible());
    assert_eq!(state.hint(), Some("node-01"));
    assert_eq!(state.default_value(), None);
    let mut state = state;
    assert_eq!(state.enter(), EnterAction::Submit(String::new()));
}

#[test]
fn utf8_lead_width_classifies_valid_and_invalid_bytes() {
    assert_eq!(utf8_lead_width(b'A'), Some(1));
    assert_eq!(utf8_lead_width(0xC3), Some(2));
    assert_eq!(utf8_lead_width(0xE2), Some(3));
    assert_eq!(utf8_lead_width(0xF0), Some(4));
    assert_eq!(utf8_lead_width(0x80), None);
    assert_eq!(utf8_lead_width(0xBF), None);
    assert_eq!(utf8_lead_width(0xF8), None);
    assert_eq!(utf8_lead_width(0xFF), None);
    assert_eq!(utf8_lead_width(0xC0), None);
    assert_eq!(utf8_lead_width(0xC1), None);
    assert_eq!(utf8_lead_width(0xF5), None);
    assert_eq!(utf8_lead_width(0xF7), None);
    assert_eq!(utf8_lead_width(0xC2), Some(2));
    assert_eq!(utf8_lead_width(0xDF), Some(2));
    assert_eq!(utf8_lead_width(0xF4), Some(4));
}

#[test]
fn dismiss_ghost_clears_visibility_without_touching_buffer() {
    let mut state = GhostState::new("Stack name", Some("nextcloud"), true);
    state.insert_char('a');
    state.dismiss_ghost();
    assert!(!state.ghost_visible());
    assert_eq!(state.buffer(), "a");
    let mut state = GhostState::new("UID", Some("33"), true);
    assert!(state.ghost_visible());
    state.dismiss_ghost();
    assert!(!state.ghost_visible());
    assert!(state.buffer().is_empty());
    assert_eq!(state.enter(), EnterAction::Submit(String::new()));
}

#[test]
fn csi_classification_detects_delete_and_ignores_navigation() {
    assert_eq!(classify_csi(b"3~"), CsiAction::Delete);
    assert_eq!(classify_csi(b"A"), CsiAction::Ignore);
    assert_eq!(classify_csi(b"B"), CsiAction::Ignore);
    assert_eq!(classify_csi(b"H"), CsiAction::Ignore);
    assert_eq!(classify_csi(b"4~"), CsiAction::Ignore);
}

#[test]
fn plain_rendering_never_emits_ansi_escapes() {
    let state = GhostState::new("Node name", Some("node-01"), true);
    let rendered = state.render(false);
    assert_eq!(rendered, "? Node name [default: node-01]");
    assert!(!rendered.contains('\u{1b}'));
    let hint = GhostState::new("Node name", Some("node-01"), false);
    assert_eq!(hint.render(false), "? Node name [hint: node-01]");
}

fn strip_ansi(text: &str) -> String {
    let mut result = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            result.push(ch);
        }
    }
    result
}

#[test]
fn ghost_columns_measure_from_ghost_start_to_line_end() {
    let default = GhostState::new("Stack name", Some("nextcloud"), true);
    let visible = strip_ansi(&default.render(true));
    let start = visible.find("nextcloud").expect("ghost in render");
    let prefix_width = visible[..start].chars().count();
    assert_eq!(
        default.ghost_columns(),
        visible.chars().count() - prefix_width,
        "default ghost columns mismatch for {visible:?}"
    );
    assert_eq!(
        default.ghost_columns(),
        "nextcloud".chars().count() + 1 + "[default]".chars().count()
    );

    let hint = GhostState::new("Node name", Some("node-01"), false);
    let visible = strip_ansi(&hint.render(true));
    let start = visible.find("node-01").expect("hint in render");
    let prefix_width = visible[..start].chars().count();
    assert_eq!(
        hint.ghost_columns(),
        visible.chars().count() - prefix_width,
        "hint ghost columns mismatch for {visible:?}"
    );
    assert_eq!(
        hint.ghost_columns(),
        "node-01".chars().count() + 1 + "[hint]".chars().count()
    );
}

#[test]
fn empty_buffer_ansi_prompt_keeps_cursor_after_label_space() {
    let no_ghost = GhostState::new("Stack name", None, true);
    assert_eq!(no_ghost.render(true), "? Stack name ");
    assert_eq!(no_ghost.render(false), "? Stack name");
    let ghost = GhostState::new("Stack name", Some("nextcloud"), true);
    assert_eq!(
        strip_ansi(&ghost.render(true)),
        "? Stack name nextcloud [default]"
    );
    assert_eq!(ghost.render(false), "? Stack name [default: nextcloud]");
}

#[test]
fn rendered_tags_distinguish_default_from_hint() {
    let default = GhostState::new("Stack name", Some("nextcloud"), true).render(true);
    assert!(default.contains("[default]"));
    assert!(!default.contains("[hint]"));
    let hint = GhostState::new("Node name", Some("node-01"), false).render(true);
    assert!(hint.contains("[hint]"));
    assert!(!hint.contains("[default]"));
}

#[test]
fn submitted_lines_collapse_to_check_and_value() {
    let state = GhostState::new("Stack name", Some("nextcloud"), true);
    assert_eq!(
        state.submitted("nextcloud", false),
        "\u{2713} Stack name \u{00B7} nextcloud"
    );
    assert_eq!(
        state.submitted("", false),
        "\u{2713} Stack name \u{00B7} (empty)"
    );
    assert!(!state.submitted("nextcloud", false).contains('\u{1b}'));
}

#[test]
fn shared_validators_accept_valid_and_reject_invalid_inputs() {
    assert!(validators::node_name("node-01").is_ok());
    assert!(validators::node_name("bad node").is_err());
    assert!(validators::root_domain("example.com").is_ok());
    assert!(validators::root_domain("localhost").is_err());
    assert!(validators::tailscale_ip("100.64.0.10").is_ok());
    assert!(validators::tailscale_ip(" 100.64.0.10 ").is_ok());
    assert!(validators::tailscale_ip("192.168.1.5").is_err());
    assert!(validators::stack_name("next_cloud-1").is_ok());
    assert!(validators::stack_name("Bad/Name").is_err());
    assert!(validators::git_https_url("https://github.com/acme/app").is_ok());
    assert!(validators::git_https_url(" https://github.com/acme/app ").is_ok());
    assert!(validators::git_https_url("http://github.com/acme/app").is_err());
    assert!(validators::subdomain("media").is_ok());
    assert!(validators::subdomain("media.example").is_ok());
    assert!(validators::subdomain("bad host").is_err());
    assert!(validators::port("8080").is_ok());
    assert!(validators::port("0").is_err());
    assert!(validators::optional_u32("").is_ok());
    assert!(validators::optional_u32("1000").is_ok());
    assert!(validators::optional_u32("-1").is_err());
    assert!(validators::totp_code("123456").is_ok());
    assert!(validators::totp_code("12345").is_err());
    assert!(validators::secret_key("API_KEY").is_ok());
    assert!(validators::secret_key("BAD-KEY").is_err());
    assert!(validators::optional_secret_key("").is_ok());
    assert!(validators::optional_secret_key("1BAD").is_err());
    assert!(validators::nonempty("value").is_ok());
    assert!(validators::nonempty("  ").is_err());
}
