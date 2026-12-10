use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;
use hl_core::PathLayout;
use hl_mcp::McpServer;

/// MCP JSON-RPC 2.0 server over stdin/stdout.
#[derive(Debug, Parser)]
#[command(
    name = "hl-mcp",
    about = "Model Context Protocol server for homelab diagnostics"
)]
struct Cli {
    /// Homelab root directory. Defaults to `/srv/homelab`.
    #[arg(long)]
    root: Option<PathBuf>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let layout = cli
        .root
        .clone()
        .map_or_else(PathLayout::system_default, PathLayout::new);
    let server = McpServer::from_layout(layout)?;

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut writer = stdout.lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(response) = server.handle_line(&line) {
            writeln!(writer, "{response}")?;
            writer.flush()?;
        }
    }
    Ok(())
}
