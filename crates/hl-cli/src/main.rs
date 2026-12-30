use std::process::ExitCode;

use clap::Parser;
use hl_cli::cli::Cli;
use hl_cli::error::CliError;
use hl_cli::prompts::TerminalPrompt;
use hl_core::PathLayout;
use hl_core::terminal_config::{CROSS, Role, paint, stderr_color_enabled};

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let text = format!("Error: {error:?}");
            if stderr_color_enabled(false) {
                eprintln!("{}", paint(Role::Fail, &format!("{CROSS} {text}"), true));
            } else {
                eprintln!("{text}");
            }
            ExitCode::from(exit_code(&error))
        }
    }
}

async fn run() -> anyhow::Result<()> {
    let cli = Cli::parse();
    if cli.root.is_some() && cli.command.requires_system_root() {
        anyhow::bail!(
            "--root is a test-only override; run this command against the configured homelab root"
        );
    }
    let layout = cli
        .root
        .clone()
        .map_or_else(PathLayout::system_default, PathLayout::new);
    let mut prompt = TerminalPrompt;
    hl_cli::dispatch(cli, layout, &mut prompt).await
}

fn exit_code(error: &anyhow::Error) -> u8 {
    error
        .downcast_ref::<CliError>()
        .map_or(1, CliError::exit_code)
}
