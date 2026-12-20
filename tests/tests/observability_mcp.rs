//! Phase 9 observability and MCP coverage: log filtering, TUI rendering, redaction, TOTP.

#[path = "observability_mcp/common.rs"]
mod common;
#[path = "observability_mcp/logs.rs"]
mod logs;
#[path = "observability_mcp/protocol.rs"]
mod protocol;
#[path = "observability_mcp/redaction.rs"]
mod redaction;
#[path = "observability_mcp/stream.rs"]
mod stream;
#[path = "observability_mcp/totp.rs"]
mod totp;
#[path = "observability_mcp/totp_guard.rs"]
mod totp_guard;
#[path = "observability_mcp/tui.rs"]
mod tui;
