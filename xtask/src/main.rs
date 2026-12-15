mod arch_lint;
mod runner;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "xtask", about = "Workspace automation and verification tasks")]
struct Cli {
    #[command(subcommand)]
    command: Task,
}

#[derive(Debug, Subcommand)]
enum Task {
    /// Enforce architectural modularity and centralized testing rules.
    Arch,
    /// Run the dependency advisory, license, and source policy check.
    Deny,
    /// Format code and normalize repository line endings.
    Fmt,
    /// Run the centralized integration test suite (`homelab-tests`).
    Test {
        /// Optional test name filter passed to cargo test.
        filter: Option<String>,
    },
    /// Run all CI checks: arch lint, fmt check, clippy, and tests.
    Ci,
    /// Run the live post-deploy verification suite.
    VerifyLive {
        /// Arguments passed through to scripts/verify-live.sh.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let root = runner::workspace_root()?;

    match cli.command {
        Task::Arch => arch_lint::verify_architecture(&root)?,
        Task::Deny => runner::check_dependencies(&root)?,
        Task::Fmt => runner::format_workspace(&root)?,
        Task::Test { filter } => {
            let mut args = vec!["test", "-p", "homelab-tests"];
            if let Some(ref pat) = filter {
                args.push(pat);
            }
            runner::run_cmd(&root, "cargo", &args)?;
        }
        Task::Ci => {
            arch_lint::verify_architecture(&root)?;
            runner::check_dependencies(&root)?;
            runner::run_cmd(&root, "cargo", &["fmt", "--all", "--", "--check"])?;
            runner::run_cmd(
                &root,
                "cargo",
                &[
                    "clippy",
                    "--workspace",
                    "--all-targets",
                    "--",
                    "-D",
                    "warnings",
                ],
            )?;
            runner::run_cmd(&root, "cargo", &["test", "--workspace"])?;
        }
        Task::VerifyLive { args } => {
            runner::run_script(&root, "scripts/verify-live.sh", &args)?;
        }
    }

    Ok(())
}
