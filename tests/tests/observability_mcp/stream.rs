//! Streaming behavior for `hl-log` child processes.

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use hl_log::{LogFilter, Severity};

fn shell(script: &str) -> Command {
    let mut command = Command::new("sh");
    command.arg("-c").arg(script);
    command
}

#[test]
fn streams_stdout_before_child_exit() -> Result<()> {
    let output = Arc::new(Mutex::new(Vec::new()));
    let finished = Arc::new(AtomicBool::new(false));
    let sink = Arc::clone(&output);
    let done = Arc::clone(&finished);
    let filter = LogFilter::new(Severity::Trace);
    let handle = thread::spawn(move || {
        let mut command = shell("printf 'ready\\n'; sleep 1; printf 'done\\n'");
        let result = hl_log::stream_command(&mut command, "stack", &filter, false, true, &sink);
        done.store(true, Ordering::SeqCst);
        result
    });

    let deadline = Instant::now() + Duration::from_millis(700);
    let mut seen = false;
    while Instant::now() < deadline {
        let text = String::from_utf8_lossy(&output.lock().expect("lock output")).into_owned();
        if text.contains("ready") {
            seen = true;
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(seen, "the first line must flush before the child exits");
    assert!(
        !finished.load(Ordering::SeqCst),
        "the child must still be running when the first line is observed"
    );
    handle.join().expect("stream thread")?;
    let text = String::from_utf8_lossy(&output.lock().expect("lock output")).into_owned();
    assert!(text.contains("done"));
    Ok(())
}

#[test]
fn decodes_non_utf8_lines_lossily() -> Result<()> {
    let output = Mutex::new(Vec::new());
    let filter = LogFilter::new(Severity::Trace);
    let mut command = shell(r"printf 'bad \377 byte\n'");
    hl_log::stream_command(&mut command, "stack", &filter, false, false, &output)?;
    let text = String::from_utf8_lossy(&output.lock().expect("lock output")).into_owned();
    assert!(
        text.contains("bad"),
        "valid prefix must be preserved: {text}"
    );
    assert!(
        text.contains('\u{fffd}'),
        "invalid bytes must decode lossily: {text}"
    );
    Ok(())
}

#[test]
fn drains_large_stderr_while_writing_stdout() -> Result<()> {
    let output = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&output);
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let filter = LogFilter::new(Severity::Error);
        let mut command = shell(
            r#"i=0; while [ "$i" -lt 5000 ]; do printf 'err %s aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n' "$i" >&2; i=$((i+1)); done; printf 'stdout done\n'"#,
        );
        let result = hl_log::stream_command(&mut command, "stack", &filter, false, false, &sink);
        let _ = sender.send(result);
    });
    receiver
        .recv_timeout(Duration::from_secs(15))
        .expect("a noisy stderr child must not deadlock")?;
    Ok(())
}

#[test]
fn follow_interleaves_stacks_before_either_exits() -> Result<()> {
    let output = Mutex::new(Vec::new());
    let filter = LogFilter::new(Severity::Trace);
    let commands = vec![
        (
            "alpha".to_owned(),
            shell("printf 'alpha-one\\n'; sleep 1; printf 'alpha-two\\n'"),
        ),
        (
            "beta".to_owned(),
            shell("printf 'beta-one\\n'; sleep 1; printf 'beta-two\\n'"),
        ),
    ];
    hl_log::stream_follow(commands, &filter, false, &output)?;
    let text = String::from_utf8_lossy(&output.lock().expect("lock output")).into_owned();
    let beta_one = text
        .find("beta-one")
        .ok_or_else(|| anyhow!("missing beta-one in {text}"))?;
    let alpha_two = text
        .find("alpha-two")
        .ok_or_else(|| anyhow!("missing alpha-two in {text}"))?;
    assert!(
        beta_one < alpha_two,
        "both stacks must stream before either exits: {text}"
    );
    assert!(text.contains("alpha-one"));
    assert!(text.contains("beta-two"));
    Ok(())
}

#[test]
fn flushes_trailing_output_and_reports_error_path() -> Result<()> {
    let filter = LogFilter::new(Severity::Trace);

    let output = Mutex::new(Vec::new());
    let mut command = shell("printf 'tail-without-newline'");
    hl_log::stream_command(&mut command, "stack", &filter, false, false, &output)?;
    let text = String::from_utf8_lossy(&output.lock().expect("lock output")).into_owned();
    assert!(text.contains("tail-without-newline"));

    let output = Mutex::new(Vec::new());
    let mut command = shell("printf 'before-error\\n'; printf 'boom\\n' >&2; exit 3");
    let error = hl_log::stream_command(&mut command, "stack", &filter, false, false, &output)
        .expect_err("non-zero exit must fail");
    let text = String::from_utf8_lossy(&output.lock().expect("lock output")).into_owned();
    assert!(text.contains("before-error"));
    assert!(
        error.to_string().contains("boom"),
        "stderr must be reported: {error}"
    );
    Ok(())
}
