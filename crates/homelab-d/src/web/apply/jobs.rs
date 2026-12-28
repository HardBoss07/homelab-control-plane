//! Bounded in-memory async apply job manager with event replay.

use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tokio::sync::{RwLock, broadcast};

mod store;

use store::JobStore;

/// Maximum retained apply jobs before evicting the oldest terminal job.
pub(crate) const MAX_JOBS: usize = 32;
/// Terminal jobs older than this are evicted when a new job starts.
pub(crate) const JOB_TTL: Duration = Duration::from_secs(3600);

/// Lifecycle state of one async apply job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum JobStatus {
    Queued,
    Running,
    Completed,
    Failed,
}

impl JobStatus {
    /// Stable lowercase status label used in JSON and SSE payloads.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }

    /// Returns true when no further events can arrive for the job.
    pub(crate) fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed)
    }
}

/// One numbered job event retained for Last-Event-ID replay.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ApplyJobEvent {
    pub id: u64,
    pub status: JobStatus,
    pub data: Value,
}

/// Conflict metadata returned when another apply is already active.
#[derive(Debug, Clone)]
pub(crate) struct ActiveApply {
    pub(crate) job_id: String,
    pub(crate) status: JobStatus,
}

/// Handle returned when a new apply job has been queued.
#[derive(Debug, Clone)]
pub(crate) struct StartedJob {
    pub(crate) id: String,
}

/// Point-in-time view of one job used when opening an event stream.
#[derive(Debug, Clone)]
pub(crate) struct JobSnapshot {
    pub status: JobStatus,
}

/// In-memory apply job registry with single-flight admission and SSE replay.
#[derive(Debug)]
pub(crate) struct ApplyJobManager {
    store: RwLock<JobStore>,
    capacity: usize,
    ttl: Duration,
}

impl Default for ApplyJobManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ApplyJobManager {
    /// Creates a manager with the default bounded capacity and TTL.
    pub(crate) fn new() -> Self {
        Self::with_limits(MAX_JOBS, JOB_TTL)
    }

    /// Creates a manager with explicit bounds, mostly for tests.
    pub(crate) fn with_limits(capacity: usize, ttl: Duration) -> Self {
        Self {
            store: RwLock::new(JobStore::default()),
            capacity: capacity.max(2),
            ttl,
        }
    }

    /// Queues a new job unless another apply is still active.
    pub(crate) async fn start(&self, detail: String) -> Result<StartedJob, ActiveApply> {
        let mut store = self.store.write().await;
        store.start(self.capacity, self.ttl, detail)
    }

    /// Transitions a queued job to running and emits its running event.
    pub(crate) async fn mark_running(&self, job_id: &str, detail: String) {
        let mut store = self.store.write().await;
        store.mark_running(job_id, detail);
    }

    /// Marks a job as completed with its result payload.
    pub(crate) async fn complete(&self, job_id: &str, result: Value, detail: String) {
        let mut store = self.store.write().await;
        store.finish(job_id, JobStatus::Completed, detail, result, None);
    }

    /// Marks a job as failed with an error message and optional partial result.
    pub(crate) async fn fail(
        &self,
        job_id: &str,
        error: String,
        detail: String,
        result: Option<Value>,
    ) {
        let mut store = self.store.write().await;
        store.finish(
            job_id,
            JobStatus::Failed,
            detail,
            result.unwrap_or(Value::Null),
            Some(error),
        );
    }

    /// Subscribes to one job and returns replay events newer than `last_id`.
    pub(crate) async fn subscribe(
        &self,
        job_id: &str,
        last_event_id: Option<u64>,
    ) -> Option<(
        JobSnapshot,
        Vec<ApplyJobEvent>,
        broadcast::Receiver<ApplyJobEvent>,
    )> {
        let store = self.store.read().await;
        store.subscribe(job_id, last_event_id)
    }
}
