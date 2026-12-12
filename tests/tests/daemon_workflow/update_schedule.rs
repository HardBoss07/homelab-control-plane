//! Scheduled update pass: policy gating, cron slots, and per-minute dedupe.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use hl_core::{UpdateMode, UpdatePolicy};
use homelab_d::clock::Clock;
use homelab_d::{DaemonContext, update_pass};
use homelab_tests::TestEnv;

use crate::common::{RecordingDeployer, test_manifest};

/// Monday 1970-01-05 02:00 UTC, matching `0 2 * * 1`.
const MONDAY_TWO_AM: u64 = 352_800;

#[derive(Debug, Default)]
struct TestClock {
    now: AtomicU64,
}

impl TestClock {
    fn new(now: u64) -> Self {
        Self {
            now: AtomicU64::new(now),
        }
    }

    fn set(&self, now: u64) {
        self.now.store(now, Ordering::SeqCst);
    }
}

#[async_trait]
impl Clock for TestClock {
    async fn sleep(&self, duration: Duration) {
        self.now.fetch_add(duration.as_secs(), Ordering::SeqCst);
    }

    fn now_unix(&self) -> u64 {
        self.now.load(Ordering::SeqCst)
    }
}

fn context(
    env: &TestEnv,
    deployer: Arc<RecordingDeployer>,
    mode: UpdateMode,
    schedule: Option<&str>,
    now: u64,
) -> Result<DaemonContext> {
    let mut manifest = test_manifest(false);
    if let Some(stack) = manifest.stacks.get_mut("web_app") {
        stack.update = UpdatePolicy {
            mode,
            schedule: schedule.map(str::to_owned),
            pre_update_backup: false,
            health_timeout_secs: 10,
        };
    }
    Ok(
        DaemonContext::new(env.layout().clone(), manifest, deployer)?
            .with_clock(Arc::new(TestClock::new(now))),
    )
}

#[tokio::test]
async fn update_pass_skips_ineligible_stacks() -> Result<()> {
    let cases = [
        (UpdateMode::Manual, Some("* * * * *")),
        (UpdateMode::Floating, Some("* * * * *")),
        (UpdateMode::PinnedDigest, None),
    ];
    for (mode, schedule) in cases {
        let env = TestEnv::new()?;
        let deployer = Arc::new(RecordingDeployer::default());
        let context = context(&env, Arc::clone(&deployer), mode, schedule, MONDAY_TWO_AM)?;

        assert!(update_pass(&context).await?.is_empty());
        assert_eq!(deployer.calls.load(Ordering::SeqCst), 0);
    }
    Ok(())
}

#[tokio::test]
async fn update_pass_runs_a_due_stack_once_per_minute() -> Result<()> {
    let env = TestEnv::new()?;
    let deployer = Arc::new(RecordingDeployer::default());
    let context = context(
        &env,
        Arc::clone(&deployer),
        UpdateMode::PinnedDigest,
        Some("* * * * *"),
        0,
    )?;

    assert_eq!(update_pass(&context).await?.len(), 1);
    assert!(update_pass(&context).await?.is_empty());
    assert_eq!(deployer.calls.load(Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test]
async fn update_pass_honors_cron_fields() -> Result<()> {
    let env = TestEnv::new()?;
    let deployer = Arc::new(RecordingDeployer::default());
    let ticker = Arc::new(TestClock::new(MONDAY_TWO_AM + 60));
    let mut manifest = test_manifest(false);
    if let Some(stack) = manifest.stacks.get_mut("web_app") {
        stack.update = UpdatePolicy {
            mode: UpdateMode::PinnedDigest,
            schedule: Some("0 2 * * 1".to_owned()),
            pre_update_backup: false,
            health_timeout_secs: 10,
        };
    }
    let ticker_clone = Arc::clone(&ticker);
    let context =
        DaemonContext::new(env.layout().clone(), manifest, deployer)?.with_clock(ticker_clone);

    assert!(update_pass(&context).await?.is_empty());

    ticker.set(MONDAY_TWO_AM);
    assert_eq!(update_pass(&context).await?.len(), 1);
    Ok(())
}
