use clap::Parser;
use hl_cli::cli::Cli;
use hl_cli::prompts::TerminalPrompt;
use hl_core::PathLayout;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    if cli.root.is_some() && cli.command.requires_system_root() {
        anyhow::bail!(
            "--root is a test-only override; run this command against the system root /srv/homelab"
        );
    }
    let layout = cli
        .root
        .clone()
        .map_or_else(PathLayout::system_default, PathLayout::new);
    let mut prompt = TerminalPrompt;
    hl_cli::dispatch(cli, layout, &mut prompt).await
}
