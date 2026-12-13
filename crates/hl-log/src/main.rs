use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::Parser;
use hl_core::{DEFAULT_LOG_LINES, Manifest, PathLayout};
use hl_log::{LogFilter, SearchMode, Severity, format_entry, parse_log_line, validate_since};

/// Multiplex color-coded container logs across homelab stacks.
#[derive(Debug, Parser)]
#[command(
    name = "hl-log",
    about = "Tail and filter container logs across stacks"
)]
struct Cli {
    /// Homelab root directory. Defaults to `/srv/homelab`.
    #[arg(long)]
    root: Option<PathBuf>,
    /// Restrict output to a stack. Repeat for multiple stacks.
    #[arg(long = "stack")]
    stacks: Vec<String>,
    /// Minimum severity: trace, debug, info, warn, or error.
    #[arg(long, default_value = "info")]
    level: String,
    /// Restrict output to a container or service name.
    #[arg(long)]
    container: Option<String>,
    /// Case-sensitive regular expression matched against messages.
    #[arg(long)]
    grep: Option<String>,
    /// How `--grep` matches: substring or regex.
    #[arg(long, default_value = "regex")]
    grep_mode: String,
    /// Docker time window such as 15m, 2h, or 7d.
    #[arg(long)]
    since: Option<String>,
    /// Number of historical lines per stack.
    #[arg(long, default_value_t = DEFAULT_LOG_LINES)]
    lines: usize,
    /// Stream new lines until interrupted.
    #[arg(long)]
    follow: bool,
    /// Disable ANSI colors.
    #[arg(long)]
    no_color: bool,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let layout = cli
        .root
        .clone()
        .map_or_else(PathLayout::system_default, PathLayout::new);
    let manifest = load_manifest(&layout)?;

    let severity = Severity::parse(&cli.level)
        .with_context(|| format!("unknown log level '{}'", cli.level))?;
    let mut filter = LogFilter::new(severity);
    if let Some(container) = cli.container.as_deref() {
        filter = filter.with_container(container);
    }
    if let Some(pattern) = cli.grep.as_deref() {
        let mode = SearchMode::parse(&cli.grep_mode)
            .with_context(|| format!("unknown grep mode '{}'", cli.grep_mode))?;
        filter = filter.with_search(pattern, mode)?;
    }
    filter.set_stacks(cli.stacks.clone());

    if let Some(since) = cli.since.as_deref() {
        validate_since(since)?;
    }

    let selected: Vec<String> = if cli.stacks.is_empty() {
        manifest.stacks.keys().cloned().collect()
    } else {
        for stack in &cli.stacks {
            if !manifest.stacks.contains_key(stack) {
                bail!("manifest does not define stack '{stack}'");
            }
        }
        cli.stacks.clone()
    };

    let color = !cli.no_color && std::env::var_os("NO_COLOR").is_none();
    for stack in selected {
        run_stack(&layout, &stack, &cli, &filter, color)?;
    }
    Ok(())
}

fn load_manifest(layout: &PathLayout) -> Result<Manifest> {
    let path = layout.manifest_path();
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("failed to read manifest at {}", path.display()))?;
    Manifest::from_toml_str(&text).context("failed to parse homelab.toml")
}

fn run_stack(
    layout: &PathLayout,
    stack: &str,
    cli: &Cli,
    filter: &LogFilter,
    color: bool,
) -> Result<()> {
    let output = build_command(layout, stack, cli)
        .output()
        .with_context(|| format!("failed to run docker compose logs for stack '{stack}'"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "docker compose logs for '{stack}' failed: {}",
            stderr.trim()
        );
    }

    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let entry = parse_log_line(stack, line);
        if filter.matches(&entry) {
            println!("{}", format_entry(&entry, color));
        }
    }
    if !output.stderr.is_empty() {
        let text = String::from_utf8_lossy(&output.stderr);
        for line in text.lines() {
            let entry = parse_log_line(stack, line);
            if filter.matches(&entry) {
                println!("{}", format_entry(&entry, color));
            }
        }
    }
    Ok(())
}

fn build_command(layout: &PathLayout, stack: &str, cli: &Cli) -> Command {
    let directory = layout.runtime_stack_dir(stack);
    let mut command = Command::new("docker");
    command.arg("compose").arg("--project-name").arg(stack);
    if let Some(env_file) = hl_log::existing_runtime_env(layout, stack) {
        command.arg("--env-file").arg(env_file);
    }

    if let Some(compose) = compose_file(&directory) {
        command.arg("-f").arg(compose);
    }

    command
        .arg("logs")
        .arg("--no-color")
        .arg("--tail")
        .arg(cli.lines.to_string());
    if cli.follow {
        command.arg("--follow");
    }
    if let Some(since) = cli.since.as_deref() {
        command.arg("--since").arg(since);
    }
    command
}

fn compose_file(directory: &Path) -> Option<PathBuf> {
    let standalone = directory.join("compose.yml");
    if standalone.is_file() {
        return Some(standalone);
    }
    let overlay = directory.join("compose.override.yml");
    overlay.is_file().then_some(overlay)
}
