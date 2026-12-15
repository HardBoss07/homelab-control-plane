//! Fixtures and process helpers for the offline live-verification tests.

use super::stubs;
use super::stubs::FIXTURE_SECRET;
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

/// Returns true when the active bash binary is a WSL interpreter with /mnt access.
pub fn wsl_bash() -> bool {
    Command::new("bash")
        .args(["-lc", "grep -qi microsoft /proc/version"])
        .status()
        .is_ok_and(|status| status.success())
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

/// Converts a Windows path into the equivalent WSL mount path.
pub fn to_bash_path(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    if cfg!(windows) && text.len() > 2 {
        let bytes = text.as_bytes();
        if bytes[1] == b':' && bytes[2] == b'/' {
            return format!("/mnt/{}/{}", text[..1].to_lowercase(), &text[3..]);
        }
    }
    text
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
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
    std::fs::create_dir_all(&logs)?;
    std::fs::create_dir_all(&stubs)?;
    std::fs::write(root.join("config/homelab.toml"), stubs::MANIFEST)?;
    let env_file = env_dir.join("web_app.env");
    std::fs::write(
        &env_file,
        format!("POSTGRES_PASSWORD={FIXTURE_SECRET}\nJWT_SECRET={FIXTURE_SECRET}\n"),
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&env_file, std::fs::Permissions::from_mode(0o600))?;
    }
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

fn run_wsl(fixture: &Fixture) -> Result<Output> {
    let script = shell_quote(&to_bash_path(&script_path()?));
    let root = shell_quote(&to_bash_path(&fixture.root));
    let env_dir = shell_quote(&to_bash_path(&fixture.env_dir));
    let logs = shell_quote(&to_bash_path(&fixture.logs));
    let stubs = shell_quote(&to_bash_path(&fixture.stubs));
    let command = format!(
        "chmod +x {stubs}/* 2>/dev/null || true; export HOMELAB_ROOT={root}; export HOMELAB_RUNTIME_ENV_DIR={env_dir}; export PATH={stubs}:/usr/local/bin:/usr/bin:/bin; exec bash {script} --log-dir {logs} --json --continue"
    );
    Command::new("bash")
        .arg("-lc")
        .arg(command)
        .output()
        .context("run verify-live.sh through WSL bash")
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
    let output = if cfg!(windows) && wsl_bash() {
        run_wsl(&fixture)?
    } else {
        run_native(&fixture)?
    };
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
