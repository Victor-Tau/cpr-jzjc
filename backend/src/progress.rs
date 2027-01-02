use crate::host::now;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Mutex, RwLock},
};
use tokio::sync::Notify;

/// Read-only UI snapshots never wait for model execution or host storage.
pub struct Progress {
    state: RwLock<Snapshot>,
    cancelled: Mutex<BTreeSet<String>>,
    cancellation: Notify,
    queue_change: Notify,
}

#[derive(Default)]
struct Snapshot {
    ready: bool,
    epoch: String,
    revision: u64,
    floor: u64,
    modified: BTreeMap<String, u64>,
    jobs: Vec<Value>,
    reports: BTreeMap<String, Value>,
    phases: BTreeMap<String, Value>,
    banks: Value,
    next_due: Option<u64>,
    schedule_error: Option<String>,
    trigger: Value,
    schedule_states: Value,
}

impl Progress {
    pub fn new() -> Self {
        Self {
            state: RwLock::new(Snapshot {
                epoch: uuid::Uuid::new_v4().to_string(),
                ..Snapshot::default()
            }),
            cancelled: Mutex::new(BTreeSet::new()),
            cancellation: Notify::new(),
            queue_change: Notify::new(),
        }
    }

    pub fn publish(
        &self,
        jobs: Vec<Value>,
        banks: Value,
        next_due: Option<u64>,
        schedule_error: Option<String>,
        schedule_states: Value,
        reports: impl Iterator<Item = (String, Value)>,
    ) {
        let mut s = self.state.write().unwrap();
        // Only patch rows while order and membership stay identical. Additions,
        // removals and reorders invalidate old cursors and force a full list.
        let next = s.revision + 1;
        if s.jobs.len() != jobs.len() || jobs.iter().zip(&s.jobs).any(|(a, b)| a["id"] != b["id"]) {
            s.floor = next;
            s.modified.clear();
        } else {
            for (i, row) in jobs.iter().enumerate() {
                if s.jobs[i] != *row {
                    s.modified
                        .insert(row["id"].as_str().unwrap().to_owned(), next);
                }
            }
        }
        s.jobs = jobs;
        s.banks = banks;
        s.next_due = next_due;
        s.schedule_error = schedule_error;
        s.schedule_states = schedule_states;
        let ids: BTreeSet<_> = s
            .jobs
            .iter()
            .filter_map(|j| j["id"].as_str().map(str::to_owned))
            .collect();
        s.reports.retain(|id, _| ids.contains(id));
        s.phases.retain(|id, _| ids.contains(id));
        for (id, mut report) in reports {
            report.as_object_mut().unwrap().remove("samples");
            report.as_object_mut().unwrap().remove("challenges");
            report.as_object_mut().unwrap().remove("pendingOutcome");
            if !["queued", "running"].contains(&report["status"].as_str().unwrap_or("")) {
                s.phases.remove(&id);
                self.cancelled.lock().unwrap().remove(&id);
            }
            s.reports.insert(id, report);
        }
        s.ready = true;
        s.revision += 1;
    }

    /// Request-log trigger status; only bumps the revision when it changes.
    /// Capture in-flight work before a button click waits for the manager lock.
    pub fn busy_accounts(&self) -> BTreeSet<String> {
        self.state
            .read()
            .unwrap()
            .jobs
            .iter()
            .filter(|j| {
                matches!(j["status"].as_str(), Some("queued" | "running"))
                    || ["groupState", "disableState"]
                        .iter()
                        .any(|k| matches!(j[*k].as_str(), Some("pending" | "attempting")))
            })
            .filter_map(|j| j["accountId"].as_str().map(str::to_owned))
            .collect()
    }

    pub fn set_trigger(&self, trigger: Value) {
        let mut s = self.state.write().unwrap();
        if s.trigger != trigger {
            s.trigger = trigger;
            s.revision += 1;
        }
    }

    pub fn phase(&self, id: &str, stage: &str, detail: Value) {
        let mut s = self.state.write().unwrap();
        let started = s
            .phases
            .get(id)
            .filter(|p| p["stage"] == stage)
            .map(|p| p["stageStartedAt"].clone())
            .unwrap_or_else(|| json!(now()));
        s.phases.insert(
            id.to_owned(),
            json!({"stage":stage,"stageStartedAt":started,"updatedAt":now(),"detail":detail}),
        );
        s.revision += 1;
        let revision = s.revision;
        s.modified.insert(id.to_owned(), revision);
    }

    fn jobs(s: &Snapshot, after: Option<u64>) -> Vec<Value> {
        s.jobs
            .iter()
            .filter(|job| {
                after.is_none_or(|rev| {
                    job["id"]
                        .as_str()
                        .and_then(|id| s.modified.get(id))
                        .is_some_and(|n| *n > rev)
                })
            })
            .map(|job| {
                let mut job = job.clone();
                if let Some(p) = job["id"].as_str().and_then(|id| s.phases.get(id)) {
                    job["progress"] = p.clone();
                }
                job
            })
            .collect()
    }

    pub fn ready(&self) -> bool {
        self.state.read().unwrap().ready
    }

    pub fn read(&self, since: Option<&str>, lightweight: bool, delta: bool) -> Option<Value> {
        let s = self.state.read().unwrap();
        if !s.ready {
            return None;
        }
        let revision = format!("{}:{}", s.epoch, s.revision);
        let changed = since != Some(revision.as_str());
        let after = since
            .and_then(|r| r.split_once(':'))
            .filter(|(epoch, _)| delta && *epoch == s.epoch)
            .and_then(|(_, n)| n.parse::<u64>().ok())
            .filter(|n| *n >= s.floor && *n < s.revision);
        let mut v = json!({"revision":revision,"changed":changed,"jobs":if changed {Some(Self::jobs(&s,after))}else{None},"nextDue":s.next_due,"scheduleStates":s.schedule_states,"scheduleError":s.schedule_error,"errorTrigger":s.trigger});
        if after.is_some() {
            v["delta"] = json!(true);
        }
        if !lightweight {
            v["banks"] = s.banks.clone();
        }
        Some(v)
    }

    pub fn report(&self, id: &str) -> Option<Value> {
        let s = self.state.read().unwrap();
        let mut r = s.reports.get(id)?.clone();
        if let Some(p) = s.phases.get(id) {
            r["progress"] = p.clone();
        }
        Some(r)
    }

    pub fn cancel(
        &self,
        id: Option<&str>,
        source: Option<&str>,
    ) -> Result<(), gateway_plugin_sdk::PluginFault> {
        let ids = {
            let s = self.state.read().unwrap();
            if !s.ready {
                return Err(crate::host::fault("插件尚未完成初始化"));
            }
            s.jobs
                .iter()
                .filter(|j| {
                    id.is_none_or(|id| j["id"] == id)
                        && source.is_none_or(|source| j["source"] == source)
                        && ["queued", "running"].contains(&j["status"].as_str().unwrap_or(""))
                })
                .filter_map(|j| j["id"].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        };
        self.cancelled.lock().unwrap().extend(ids.iter().cloned());
        for id in ids {
            self.phase(&id, "cancelling", json!({}));
        }
        self.cancellation.notify_waiters();
        self.wake_queue();
        Ok(())
    }

    pub fn wake_queue(&self) {
        self.queue_change.notify_waiters();
    }

    pub async fn wait_for_queue_change(&self, delay: std::time::Duration) {
        let _ = tokio::time::timeout(delay, self.queue_change.notified()).await;
    }

    pub fn is_cancelled(&self, id: &str) -> bool {
        self.cancelled.lock().unwrap().contains(id)
    }

    pub async fn cancelled(&self, id: &str) {
        loop {
            let notified = self.cancellation.notified();
            if self.is_cancelled(id) {
                return;
            }
            notified.await;
        }
    }
}
