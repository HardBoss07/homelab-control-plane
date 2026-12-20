//! Bounded output draining for the operating-system backup command runner.

use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Result, anyhow};
use hl_backup::{CommandRunner, CommandSpec, OUTPUT_TAIL_LIMIT_BYTES, SystemRunner};

#[test]
fn system_runner_bounds_large_output_without_deadlock() -> Result<()> {
    let script = concat!(
        "(head -c 10485760 /dev/zero; printf 'STDERR-TAIL-MARK') >&2 & ",
        "(head -c 200000 /dev/zero; printf 'STDOUT-TAIL-MARK') & ",
        "wait; exit 7"
    );
    let command = CommandSpec::new("sh").args(["-c", script]);
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        let _ = sender.send(SystemRunner.run_bounded(&command));
    });
    let received = receiver
        .recv_timeout(Duration::from_secs(30))
        .map_err(|_| anyhow!("bounded runner timed out with large output"));
    handle
        .join()
        .map_err(|_| anyhow!("bounded runner thread panicked"))?;
    let output = received?.map_err(|error| anyhow!("bounded runner failed: {error}"))?;
    assert_eq!(output.status, 7);
    assert!(output.stderr.len() <= OUTPUT_TAIL_LIMIT_BYTES);
    assert_eq!(output.stdout.len(), OUTPUT_TAIL_LIMIT_BYTES);
    assert!(output.stderr.ends_with(b"STDERR-TAIL-MARK"));
    assert!(output.stdout.ends_with(b"STDOUT-TAIL-MARK"));
    Ok(())
}
