mod arch_lint;
mod ci;
mod deny;
mod error;
mod js;
mod runner;
mod tiers;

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
    /// Run the full dependency advisory, license, and source check.
    Deny {
        /// Run with Cargo networking disabled.
        #[arg(long)]
        offline: bool,
        /// Fail if cargo-deny is not installed instead of skipping.
        #[arg(long)]
        require: bool,
    },
    /// Run bans, licenses, and sources checks strictly offline.
    DenyPolicy,
    /// Run only the network-dependent RustSec advisory check.
    DenyAdvisories,
    /// Format code and normalize repository line endings.
    Fmt {
        /// Check formatting without modifying files.
        #[arg(long)]
        check: bool,
    },
    /// Check shell script syntax under scripts/ with bash -n.
    Scripts,
    /// Run node --check on every .js and .mjs file.
    JsCheck,
    /// Run node --test on tests/js/*.test.mjs.
    JsTest,
    /// Run JS syntax checks followed by JS tests.
    Js,
    /// Run Clippy across all workspace targets with warnings denied.
    Clippy,
    /// Build all workspace targets in release mode.
    Release,
    /// Run the centralized integration test suite (homelab-tests).
    Test {
        /// Optional test name filter passed to cargo test.
        filter: Option<String>,
    },
    /// Run one integration test tier: fast, workflow, or all.
    TestTier {
        /// Tier name: fast, workflow, or all.
        tier: String,
    },
    /// Run all CI checks once, offline gates before network gates.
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
        /// Run every requested gate and print a pass/fail summary.
        #[arg(long)]
        continue_on_error: bool,
    },
    /// Run the offline CI gate with Cargo networking disabled.
    CiOffline {
        /// Skip JS syntax and test checks (used by parallel static-js jobs).
        #[arg(long)]
        skip_js: bool,
        /// Fail if cargo-deny is not installed instead of skipping.
        #[arg(long)]
        require_deny: bool,
    },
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

fn main() -> Result<()> {
    let cli = Cli::parse();
    let root = runner::workspace_root()?;

    match cli.command {
        Task::Arch => arch_lint::verify_architecture(&root)?,
        Task::Deny { offline, require } => runner::check_dependencies(&root, offline, require)?,
        Task::DenyPolicy => deny::check_policy(&root, true)?,
        Task::DenyAdvisories => deny::check_advisories(&root, true)?,
        Task::Fmt { check } => {
            if check {
                runner::check_fmt(&root, false)?;
            } else {
                runner::format_workspace(&root)?;
            }
        }
        Task::Scripts => runner::check_scripts(&root)?,
        Task::JsCheck => js::check_js(&root)?,
        Task::JsTest => js::test_js(&root)?,
        Task::Js => js::run_js(&root)?,
        Task::Clippy => runner::run_clippy(&root, false)?,
        Task::Release => runner::run_release_build(&root, false)?,
        Task::Test { filter } => {
            let mut args = vec!["test", "-p", "homelab-tests"];
            if let Some(ref pat) = filter {
                args.push(pat);
            }
            runner::run_cmd(&root, "cargo", &args)?;
        }
        Task::TestTier { tier } => tiers::test_tier(&root, &tier)?,
        Task::Ci {
            require_deny,
            skip_online,
            skip_release,
            retries,
            continue_on_error,
        } => ci::run_ci(
            &root,
            ci::CiOptions {
                require_deny,
                include_release: !skip_release,
                include_online: !skip_online,
                online_retries: retries,
                continue_on_error,
            },
        )?,
        Task::CiOffline {
            skip_js,
            require_deny,
        } => ci::run_ci_offline(&root, skip_js, require_deny)?,
        Task::CiOnline { retries } => runner::run_online_checks(&root, retries)?,
        Task::VerifyLive { args } => {
            runner::run_script(&root, "scripts/verify-live.sh", &args)?;
        }
    }

    Ok(())
}
