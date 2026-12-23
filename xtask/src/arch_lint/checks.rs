//! Architecture lint rule implementations, one module per responsibility.

mod common;
mod dashes;
mod gating;
mod roots;
mod ui;

pub use dashes::check_markdown_style;
pub use dashes::check_source_dashes;
pub use gating::check_platform_gating;
pub use roots::check_hardcoded_roots;
pub use ui::check_ui_assets;
