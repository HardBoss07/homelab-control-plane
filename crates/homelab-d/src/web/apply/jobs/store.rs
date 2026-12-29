//! Internal job storage, replay buffers, and bounded eviction.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tokio::sync::broadcast;

use super::{ActiveApply, ApplyJobEvent, JobSnapshot, JobStatus, StartedJob};

/// Upper bound on the per-job replay buffer used for Last-Event-ID replay.
const MAX_EVENTS_PER_JOB: usize = 256;
/// Live broadcast capacity for active SSE subscribers.
const BROADCAST_CAPACITY: usize = 64;

#[derive(Debug)]
struct JobEntry {
    status: JobStatus,
    updated_at: Instant,
    next_event_id: u64,
    events: VecDeque<ApplyJobEvent>,
    sender: broadcast::Sender<ApplyJobEvent>,
}

impl JobEntry {
    fn new(id: &str, detail: String) -> Self {
        let (sender, _) = broadcast::channel(BROADCAST_CAPACITY);
        let now = Instant::now();
        let mut entry = Self {
            status: JobStatus::Queued,
            updated_at: now,
            next_event_id: 0,
            events: VecDeque::new(),
            sender,
        };
        entry.push_event(
            JobStatus::Queued,
            json!({ "job_id": id, "status": "queued", "detail": detail }),
        );
        entry
    }

    fn push_event(&mut self, status: JobStatus, data: Value) {
        self.next_event_id = self.next_event_id.saturating_add(1);
        self.updated_at = Instant::now();
        let event = ApplyJobEvent {
            id: self.next_event_id,
            status,
            data,
        };
        if self.events.len() >= MAX_EVENTS_PER_JOB {
            self.events.pop_front();
        }
        self.events.push_back(event.clone());
        let _ = self.sender.send(event);
    }

    fn snapshot(&self) -> JobSnapshot {
        JobSnapshot {
            status: self.status,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct JobStore {
    jobs: HashMap<String, JobEntry>,
    order: VecDeque<String>,
    active: Option<String>,
    next_id: u64,
}

impl JobStore {
    pub(super) fn start(
        &mut self,
        capacity: usize,
        ttl: Duration,
        detail: String,
    ) -> Result<StartedJob, ActiveApply> {
        if let Some(active_id) = self.active.clone() {
            if let Some(job) = self.jobs.get(&active_id)
                && !job.status.is_terminal()
            {
                return Err(ActiveApply {
                    status: job.status,
                    job_id: active_id,
                });
            }
            self.active = None;
        }
        self.evict(capacity, ttl);
        self.next_id = self.next_id.saturating_add(1);
        let id = format!(
            "apply-{}-{:016x}-{}",
            unix_seconds(),
            rand::random::<u64>(),
            self.next_id
        );
        let job = JobEntry::new(&id, detail);
        self.jobs.insert(id.clone(), job);
        self.order.push_back(id.clone());
        self.active = Some(id.clone());
        Ok(StartedJob { id })
    }

    pub(super) fn mark_running(&mut self, job_id: &str, detail: String) {
        if let Some(job) = self.jobs.get_mut(job_id) {
            if job.status.is_terminal() {
                return;
            }
            job.status = JobStatus::Running;
            job.push_event(
                JobStatus::Running,
                json!({ "job_id": job_id, "status": "running", "detail": detail }),
            );
        }
    }

    pub(super) fn finish(
        &mut self,
        job_id: &str,
        status: JobStatus,
        detail: String,
        result: Value,
        error: Option<String>,
    ) {
        if let Some(job) = self.jobs.get_mut(job_id) {
            if job.status.is_terminal() {
                return;
            }
            job.status = status;
            let mut data = json!({
                "job_id": job_id,
                "status": status.as_str(),
                "detail": detail,
            });
            if let Some(error) = &error {
                data["error"] = json!(error);
            }
            if !result.is_null() {
                data["result"] = result;
            }
            job.push_event(status, data);
        }
        if self.active.as_deref() == Some(job_id) {
            self.active = None;
        }
    }

    pub(super) fn subscribe(
        &self,
        job_id: &str,
        last_event_id: Option<u64>,
    ) -> Option<(
        JobSnapshot,
        Vec<ApplyJobEvent>,
        broadcast::Receiver<ApplyJobEvent>,
    )> {
        let job = self.jobs.get(job_id)?;
        let snapshot = job.snapshot();
        let replay = job
            .events
            .iter()
            .filter(|event| last_event_id.is_none_or(|last| event.id > last))
            .cloned()
            .collect();
        let receiver = job.sender.subscribe();
        Some((snapshot, replay, receiver))
    }

    fn remove(&mut self, id: &str) {
        self.jobs.remove(id);
        self.order.retain(|existing| existing != id);
        if self.active.as_deref() == Some(id) {
            self.active = None;
        }
    }

    fn evict(&mut self, capacity: usize, ttl: Duration) {
        let now = Instant::now();
        let expired: Vec<String> = self
            .jobs
            .iter()
            .filter(|(_, job)| {
                job.status.is_terminal() && now.duration_since(job.updated_at) >= ttl
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            self.remove(&id);
        }
        while self.jobs.len() >= capacity {
            let candidate = self
                .order
                .iter()
                .find(|id| {
                    self.jobs
                        .get(*id)
                        .is_some_and(|job| job.status.is_terminal())
                })
                .cloned();
            match candidate {
                Some(id) => self.remove(&id),
                None => break,
            }
        }
    }
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}
