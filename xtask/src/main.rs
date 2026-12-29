mod arch_lint;
mod runner;

use std::path::Path;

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
    Deny {
        /// Run with Cargo networking disabled.
        #[arg(long)]
        offline: bool,
        /// Fail if cargo-deny is not installed instead of skipping.
        #[arg(long)]
        require: bool,
    },
    /// Format code and normalize repository line endings.
    Fmt {
        /// Check formatting without modifying files.
        #[arg(long)]
        check: bool,
    },
    /// Check shell script syntax under scripts/ with bash -n.
    Scripts,
    /// Run the centralized integration test suite (`homelab-tests`).
    Test {
        /// Optional test name filter passed to cargo test.
        filter: Option<String>,
    },
    /// Run all CI checks once: arch, deny, fmt, scripts, clippy, tests, release, and online.
    Ci {
        /// Fail if cargo-deny is not installed instead of skipping.
        #[arg(long)]
        require_deny: bool,
        /// Skip live registry tests (used when CI runs them in a separate job).
        #[arg(long)]
        skip_online: bool,
        /// Skip the workspace release build.
        #[arg(long)]
        skip_release: bool,
        /// Number of attempts for the online registry check.
        #[arg(long, default_value_t = 1)]
        retries: u64,
    },
    /// Run the offline CI gate with Cargo networking disabled.
    CiOffline,
    /// Run live read-only registry resolution tests against GHCR and Docker Hub.
    CiOnline {
        /// Number of attempts before failing.
        #[arg(long, default_value_t = 1)]
        retries: u64,
    },
    /// Run the live post-deploy verification suite.
    VerifyLive {
        /// Arguments passed through to scripts/verify-live.sh.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

struct CiOptions {
    offline: bool,
    require_deny: bool,
    include_release: bool,
    include_online: bool,
    online_retries: u64,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let root = runner::workspace_root()?;

    match cli.command {
        Task::Arch => arch_lint::verify_architecture(&root)?,
        Task::Deny { offline, require } => runner::check_dependencies(&root, offline, require)?,
        Task::Fmt { check } => {
            if check {
                runner::check_fmt(&root, false)?;
            } else {
                runner::format_workspace(&root)?;
            }
        }
        Task::Scripts => runner::check_scripts(&root)?,
        Task::Test { filter } => {
            let mut args = vec!["test", "-p", "homelab-tests"];
            if let Some(ref pat) = filter {
                args.push(pat);
            }
            runner::run_cmd(&root, "cargo", &args)?;
        }
        Task::Ci {
            require_deny,
            skip_online,
            skip_release,
            retries,
        } => run_ci(
            &root,
            CiOptions {
                offline: false,
                require_deny,
                include_release: !skip_release,
                include_online: !skip_online,
                online_retries: retries,
            },
        )?,
        Task::CiOffline => run_ci(
            &root,
            CiOptions {
                offline: true,
                require_deny: false,
                include_release: false,
                include_online: false,
                online_retries: 1,
            },
        )?,
        Task::CiOnline { retries } => runner::run_online_checks(&root, retries)?,
        Task::VerifyLive { args } => {
            runner::run_script(&root, "scripts/verify-live.sh", &args)?;
        }
    }

    Ok(())
}

fn run_ci(root: &Path, options: CiOptions) -> Result<()> {
    arch_lint::verify_architecture(root)?;
    runner::check_dependencies(root, options.offline, options.require_deny)?;
    runner::check_fmt(root, options.offline)?;
    runner::check_scripts(root)?;
    runner::run_clippy(root, options.offline)?;
    runner::run_workspace_tests(root, options.offline)?;
    if options.include_release {
        runner::run_release_build(root, options.offline)?;
    }
    if options.include_online {
        runner::run_online_checks(root, options.online_retries)?;
    }
    Ok(())
}
