//! Fixtures and process helpers for the offline live-verification tests.

use super::stubs;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Returns the workspace root directory.
pub fn repo_root() -> Result<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("tests crate must live directly under the workspace root")?;
    Ok(root.to_path_buf())
}

/// Returns the path to the live verification script.
pub fn script_path() -> Result<PathBuf> {
    Ok(repo_root()?.join("scripts/verify-live.sh"))
}

/// Returns the path to the Python report helper.
pub fn helper_path() -> Result<PathBuf> {
    Ok(repo_root()?.join("scripts/verify-live-report.py"))
}

/// Returns true when a bash interpreter can be started.
pub fn bash_available() -> bool {
    Command::new("bash")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Finds a Python interpreter that provides `tomllib`.
pub fn python_program() -> Option<String> {
    for name in ["python3", "python"] {
        let works = Command::new(name)
            .args(["-c", "import tomllib"])
            .output()
            .is_ok_and(|output| output.status.success());
        if works {
            return Some(name.to_owned());
        }
    }
    None
}

struct Fixture {
    root: PathBuf,
    env_dir: PathBuf,
    logs: PathBuf,
    stubs: PathBuf,
}

fn setup_fixture(temp: &Path) -> Result<Fixture> {
    let root = temp.join("root");
    let env_dir = temp.join("run/env");
    let logs = temp.join("logs");
    let stubs = temp.join("stubs");
    std::fs::create_dir_all(root.join("config"))?;
    std::fs::create_dir_all(&env_dir)?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&env_dir, std::fs::Permissions::from_mode(0o700))?;
    std::fs::create_dir_all(&logs)?;
    std::fs::create_dir_all(&stubs)?;
    std::fs::write(root.join("config/homelab.toml"), stubs::MANIFEST)?;
    stubs::write_stubs(&stubs)?;
    Ok(Fixture {
        root,
        env_dir,
        logs,
        stubs,
    })
}

fn run_native(fixture: &Fixture) -> Result<Output> {
    let existing_path = std::env::var_os("PATH").unwrap_or_default();
    let mut entries = vec![fixture.stubs.clone()];
    entries.extend(std::env::split_paths(&existing_path));
    let combined_path = std::env::join_paths(entries)?;

    let mut command = Command::new("bash");
    command
        .arg(script_path()?)
        .args(["--log-dir"])
        .arg(&fixture.logs)
        .args(["--json", "--continue"])
        .env("HOMELAB_ROOT", &fixture.root)
        .env("HOMELAB_RUNTIME_ENV_DIR", &fixture.env_dir)
        .env("PATH", combined_path);
    if let Some(python) = python_program() {
        command.env("HOMELAB_VERIFY_PYTHON", python);
    }
    command.output().context("run verify-live.sh")
}

/// Runs the script after a test callback prepares the runtime env directory.
/// Returns the exit status and the captured log, stdout, and stderr text.
pub fn run_live_fixture_with_env(
    temp: &Path,
    prepare: impl FnOnce(&Path) -> Result<()>,
) -> Result<(std::process::ExitStatus, String)> {
    let fixture = setup_fixture(temp)?;
    prepare(&fixture.env_dir)?;
    let output = run_native(&fixture)?;
    let log = find_one(&fixture.logs, "log")
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default();
    let combined = format!(
        "{log}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok((output.status, combined))
}

fn find_one(directory: &Path, extension: &str) -> Result<PathBuf> {
    for entry in std::fs::read_dir(directory)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("");
        if name == "latest.log" {
            continue;
        }
        if path.extension().and_then(|value| value.to_str()) == Some(extension) {
            return Ok(path);
        }
    }
    bail!("no .{extension} artifact in {}", directory.display())
}

/// Runs the full script against stubbed host commands and returns the log and JSON text.
pub fn run_live_fixture(temp: &Path) -> Result<(String, String)> {
    let fixture = setup_fixture(temp)?;
    let output = run_native(&fixture)?;
    if !output.status.success() {
        bail!(
            "verify-live.sh failed with {}\nstdout:\n{}\nstderr:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let log_path = find_one(&fixture.logs, "log")?;
    let json_path = find_one(&fixture.logs, "json")?;
    Ok((
        std::fs::read_to_string(log_path)?,
        std::fs::read_to_string(json_path)?,
    ))
}
