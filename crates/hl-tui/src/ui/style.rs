//! Ratatui style helpers for semantic roles and exposure badges.

use hl_core::terminal_config::Role;
use ratatui::style::{Color, Modifier, Style};

/// Builds a ratatui style for a semantic role, honoring the color policy.
pub(super) fn role_style(role: Role, color: bool) -> Style {
    if !color {
        return Style::default();
    }
    Style::default().fg(match role.ansi_color() {
        31 => Color::Red,
        32 => Color::Green,
        33 => Color::Yellow,
        35 => Color::Magenta,
        36 => Color::Cyan,
        _ => Color::DarkGray,
    })
}

/// Builds a bold exposure badge style, keeping the badge text intact.
pub(super) fn exposure_style(exposure: &str, color: bool) -> Style {
    if !color {
        return Style::default().add_modifier(Modifier::BOLD);
    }
    let name = match exposure {
        "[PUBLIC]" => Color::LightRed,
        "[ZERO-TRUST]" => Color::LightYellow,
        "[TAILSCALE]" => Color::LightCyan,
        _ => Color::DarkGray,
    };
    Style::default().fg(name).add_modifier(Modifier::BOLD)
}
