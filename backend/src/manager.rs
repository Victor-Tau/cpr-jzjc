mod origins;
mod schedules;
mod storage;
use crate::progress::Progress;
use crate::{
    banks::{self, Bank, Update},
    domain::*,
    engine::Engine,
    host::{self, ExecutionError, ExecutionResult, TriggerOrigin, fault, now},
};
use gateway_plugin_sdk::{PluginFault, client::HostClient};
use origins::Origins;
use schedules::ScheduleState;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{sync::MutexGuard, task::JoinSet};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    Normal,
    Degraded,
    Original,
    Pending,
}

enum Trigger<'a> {
    Manual(&'a BTreeSet<String>),
    Schedule(&'a Plan),
    Passive,
    Log,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Control {
    pub config: Config,
    pub config_revision: u64,
    pub job_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    inserting: Vec<Job>,
    pub banks: Vec<Bank>,
    pub active_bank: String,
    pub previous_bank: Option<String>,
    pub pending_bank: Option<Bank>,
    pub update: Update,
    #[serde(default)]
    pub schedule_states: BTreeMap<String, ScheduleState>,
    pub next_due: Option<u64>,
    pub schedule_error: Option<String>,
    pub last_schedule_at: Option<u64>,
    pub pending_schedule: Option<String>,
    /// Request-log records already considered by the automatic trigger.
    #[serde(default)]
    pub error_trigger_seen: Vec<String>,
    /// Poll window and last outcome of the request-log trigger.
    #[serde(default)]
    pub error_trigger: TriggerStatus,
}

/// Request-log trigger state shown on the accounts page. `since` is the
/// watermark of the last successful poll; the next poll re-reads a short
/// overlap because CPR may persist failures after their timestamps.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TriggerStatus {
    pub since: Option<u64>,
    pub checked_at: Option<u64>,
    pub error: Option<String>,
    pub matched_at: Option<u64>,
    pub matched_account: Option<String>,
    pub matched_code: Option<TriggerCode>,
    pub matched_total: u64,
}

/// Re-read window for late-persisted log entries.
const TRIGGER_OVERLAP_MS: u64 = 5 * 60 * 1000;
/// First poll after enabling, and the maximum catch-up after downtime.
const TRIGGER_LOOKBACK_MS: u64 = 15 * 60 * 1000;
const TRIGGER_MAX_LOOKBACK_MS: u64 = 60 * 60 * 1000;
const TRIGGER_SEEN_LIMIT: usize = 1024;
/// Account group memberships are unordered.
fn group_set(ids: &[String]) -> BTreeSet<&str> {
    ids.iter().map(String::as_str).collect()
}
fn all_exist(ids: &[String], groups: &[Group]) -> bool {
    ids.iter().all(|id| groups.iter().any(|g| &g.id == id))
}
impl Default for Control {
    fn default() -> Self {
        let b = banks::builtin();
        Self {
            config: Config::default(),
            config_revision: 0,
            job_ids: vec![],
            inserting: vec![],
            active_bank: b.hash.clone(),
            banks: vec![b],
            previous_bank: None,
            pending_bank: None,
            update: Update::default(),
            schedule_states: BTreeMap::new(),
            next_due: None,
            schedule_error: None,
            last_schedule_at: None,
            pending_schedule: None,
            error_trigger_seen: vec![],
            error_trigger: TriggerStatus::default(),
        }
    }
}
pub struct Manager {
    pub control: Control,
    pub passive: Arc<crate::passive::Monitor>,
    version: Option<u64>,
    observed_writer: Option<u64>,
    pub jobs: Vec<(Job, Option<u64>)>,
    pub loaded: bool,
    reload_required: Arc<AtomicBool>,
    // A cancelled RPC drops the last owner along with its JoinSet. A settings
    // reload during a live wave must not mark its pending probes interrupted.
    live_wave: std::sync::Weak<()>,
    pub engine: Engine,
    dispatch: crate::dispatch::Dispatch,
    pub progress: Arc<Progress>,
    deadline: Option<tokio::time::Instant>,
    request_window: std::time::Duration,
    last_job_source: Option<String>,
    /// Host instance ID, used to ignore this plugin's own probe failures.
    pub instance_id: String,
}
impl Manager {
    pub fn new(progress: Arc<Progress>) -> Self {
        Self {
            control: Control::default(),
            passive: Arc::default(),
            version: None,
            observed_writer: None,
            jobs: vec![],
            loaded: false,
            reload_required: Arc::new(AtomicBool::new(false)),
            live_wave: Default::default(),
            engine: Engine::new(),
            dispatch: Default::default(),
            progress,
            deadline: None,
            request_window: std::time::Duration::ZERO,
            last_job_source: None,
            instance_id: String::new(),
        }
    }
    /// Shared with the RPC layer so an interrupted maintenance callback can
    /// force a clean reload on the next management or maintenance call.
    pub fn reload_flag(&self) -> Arc<AtomicBool> {
        self.reload_required.clone()
    }
    pub async fn save(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        self.write_control(host).await?;
        self.passive
            .configure(self.control.config.passive_settings());
        self.publish(None);
        Ok(())
    }
    async fn write_control(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        match host::state_put(host, "control", "main", &self.control, self.version).await {
            Ok(version) => self.version = Some(version),
            Err(error) => {
                self.loaded = false;
                return Err(error);
            }
        }
        Ok(())
    }
    fn publish(&self, index: Option<usize>) {
        let reports = self
            .jobs
            .iter()
            .enumerate()
            .filter(|(i, _)| index.is_none_or(|index| *i == index))
            .map(|(_, (j, _))| (j.id.clone(), serde_json::to_value(j).unwrap()));
        self.progress.publish(
            self.summaries(),
            self.bank_status(),
            self.control.next_due,
            self.control.schedule_error.clone(),
            json!(self.control.schedule_states),
            reports,
        );
        self.progress.set_trigger(self.trigger_status());
    }
    async fn save_job(&mut self, host: &HostClient, i: usize) -> Result<(), PluginFault> {
        let (j, v) = &mut self.jobs[i];
        match host::state_put(host, "jobs", &j.id, j, *v).await {
            Ok(version) => *v = Some(version),
            Err(error) => {
                self.loaded = false;
                return Err(error);
            }
        }
        self.publish(Some(i));
        Ok(())
    }
    async fn save_probe_job(&mut self, host: &HostClient, i: usize) -> Result<(), PluginFault> {
        let deadline = self.deadline.ok_or_else(|| fault("维护预算不可用"))?;
        match tokio::time::timeout_at(deadline, self.save_job(host, i)).await {
            Ok(result) => result,
            Err(_) => {
                // 写入可能已提交，必须重新读取 CAS 版本，不能重用内存中的未确认状态。
                self.loaded = false;
                Err(fault("结果保存超过维护预算，下次调度将重新读取已保存状态"))
            }
        }
    }
    async fn read_control(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        if let Some(mut r) = host::state_get(host, "control", "main").await? {
            if let Some(config) = r.value.get_mut("config") {
                Config::strip_legacy_mode(config);
            }
            let had_settings = r.value["config"].get("passive").is_some();
            self.control =
                serde_json::from_value(r.value).map_err(|_| fault("插件状态格式错误"))?;
            self.control.config.migrate_passive(had_settings);
            self.version = Some(r.version);
        } else {
            self.control = Control::default();
            self.version = None;
        }
        Ok(())
    }

    // A peer's in-flight probe is not a crash. Only the queue writer may
    // recover it. Read-only requests must not migrate or persist anything.
    pub async fn observe(
        &mut self,
        host: &HostClient,
        writer: Option<u64>,
    ) -> Result<(), PluginFault> {
        let previous = self.version;
        self.read_control(host).await?;
        let changed = !self.loaded || previous != self.version;
        self.loaded = false;
        self.load_schedules();
        let mut cached: BTreeMap<_, _> = std::mem::take(&mut self.jobs)
            .into_iter()
            .map(|row| (row.0.id.clone(), row))
            .collect();
        let mut dirty = changed;
        for id in &self.control.job_ids {
            let old = cached.remove(id);
            let old_version = old.as_ref().and_then(|x| x.1);
            if let Some((j, version)) = old
                && !j.active()
                && !j.actions_pending()
                && j.disable_state != "failed"
                && j.group_state != "failed"
                // A deletion can stop before the writer updates the index.
                && self.observed_writer == writer
                && !changed
            {
                self.jobs.push((j, version));
                continue;
            }
            let Some(row) = host::state_get(host, "jobs", id).await? else {
                dirty |= old_version.is_some();
                continue;
            };
            dirty |= old_version != Some(row.version);
            let job = Job::from_stored(row.value, now()).map_err(|_| fault("历史任务格式错误"))?;
            self.jobs.push((job, Some(row.version)));
        }
        if dirty {
            self.publish(None);
        }
        self.observed_writer = writer;
        self.loaded = true;
        Ok(())
    }

    pub fn needs_repair(&self) -> bool {
        self.jobs.len() != self.control.job_ids.len()
            || !self.control.inserting.is_empty()
            || self.control.pending_bank.is_some()
    }

    pub async fn load(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        // A cancelled RPC future drops the tick without running its error path.
        // The RPC layer raises this flag so the next call re-reads persisted
        // state instead of trusting in-memory mutations that never reached the
        // host.
        if !self.reload_required.swap(false, Ordering::SeqCst) && self.loaded {
            return Ok(());
        }
        self.loaded = false;
        self.jobs.clear();
        self.passive.load(host).await?;
        self.read_control(host).await?;
        self.passive
            .configure(self.control.config.passive_settings());
        // retentionDays 已废弃（1.15 起按账户保留最近 N 条），仅归一化旧字段。
        self.control.config.retention_days = HISTORY_RETENTION_DAYS;
        for id in self.control.job_ids.clone() {
            if let Some(r) = host::state_get(host, "jobs", &id).await? {
                let mut job =
                    Job::from_stored(r.value, now()).map_err(|_| fault("历史任务格式错误"))?;
                if job.active()
                    && job.pending_probe
                    && job.pending_outcome.is_none()
                    && self.live_wave.upgrade().is_none()
                {
                    job.finish(
                        "interrupted",
                        "inconclusive",
                        "上一次探针执行被中断，结果不确定；请重新检测",
                        now(),
                    );
                }
                if job.disable_state == "attempting" {
                    job.disable_state = "failed".into();
                    job.disable_error = Some("操作时插件中断，请检查宿主状态或重试".into());
                    job.action_message();
                }
                if job.group_state == "attempting" {
                    job.group_state = "failed".into();
                    job.group_error = Some("操作时插件中断，请检查宿主状态或重试".into());
                    job.action_message();
                }
                self.jobs.push((job, Some(r.version)));
            }
        }
        for i in 0..self.jobs.len() {
            if self.jobs[i].0.status == "interrupted"
                || self.jobs[i].0.disable_state == "cancelled"
                || self.jobs[i].0.group_state == "cancelled"
                || self.jobs[i].0.disable_state == "failed"
                || self.jobs[i].0.group_state == "failed"
            {
                self.save_job(host, i).await?;
            }
        }
        self.control.job_ids = self.jobs.iter().map(|(j, _)| j.id.clone()).collect();
        self.finish_batch(host).await?;
        self.migrate_banks(host).await?;
        if let Some(p) = self.control.pending_bank.take()
            && !self.control.banks.iter().any(|b| b.hash == p.hash)
        {
            banks::remove(host, &p).await?;
        }
        self.load_schedules();
        self.control.pending_schedule = None;
        self.gc_banks(host).await?;
        self.loaded = true;
        Ok(())
    }
    /// Drops fingerprint banks of the former ModelTrace engine: they cannot be scored by lm-detector. Active jobs that
    /// still reference one are ended, and model names that no longer exist are removed from the configuration.
    async fn migrate_banks(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        let builtin = banks::builtin();
        let stale: Vec<Bank> = self
            .control
            .banks
            .iter()
            .filter(|b| b.format != banks::FORMAT)
            .cloned()
            .collect();
        let missing_builtin = !self.control.banks.iter().any(|b| b.hash == builtin.hash);
        if stale.is_empty() && !missing_builtin {
            return Ok(());
        }
        for b in &stale {
            banks::remove(host, b).await?;
        }
        self.control.banks.retain(|b| b.format == banks::FORMAT);
        if missing_builtin {
            self.control.banks.insert(0, builtin.clone());
        }
        let known = |hash: &str, banks: &[Bank]| banks.iter().any(|b| b.hash == hash);
        if !known(&self.control.active_bank, &self.control.banks) {
            self.control.active_bank = builtin.hash.clone();
        }
        if self
            .control
            .previous_bank
            .as_ref()
            .is_some_and(|h| !known(h, &self.control.banks))
        {
            self.control.previous_bank = None;
        }
        if self
            .control
            .update
            .available
            .as_ref()
            .is_some_and(|b| b.format != banks::FORMAT)
        {
            self.control.update = Update::default();
        }
        // A data refresh within lmfpd-v1 must never rewrite rules or
        // advance the administrator's config revision.
        if stale.is_empty() {
            return Ok(());
        }
        let ids: Vec<String> = self
            .active_bank()
            .models
            .iter()
            .map(|m| m.id.clone())
            .collect();
        let cfg = &mut self.control.config;
        cfg.degraded_models.retain(|m| ids.contains(m));
        if cfg.degraded_models.is_empty() {
            cfg.degraded_models = DetectionConfig::default()
                .degraded_models
                .into_iter()
                .filter(|m| ids.contains(m))
                .collect();
        }
        cfg.aliases.retain(|_, v| ids.contains(v));
        self.control.config_revision += 1;
        for i in 0..self.jobs.len() {
            let j = &mut self.jobs[i].0;
            if j.active()
                && j.bank_hash
                    .as_ref()
                    .is_some_and(|h| !known(h, &self.control.banks))
            {
                j.finish(
                    "interrupted",
                    "inconclusive",
                    "评分内核已升级为 lm-detector，请重新检测",
                    now(),
                );
                self.save_job(host, i).await?;
            }
        }
        Ok(())
    }
    /// Clears execution boundaries left behind by an RPC cancellation. A probe
    /// whose outcome was never collected is marked interrupted instead of
    /// remaining pending and being skipped forever; idempotent account actions
    /// return to pending so the next callback can verify and retry them.
    async fn recover_interrupted(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        let mut changed = vec![];
        for i in 0..self.jobs.len() {
            let j = &mut self.jobs[i].0;
            let mut dirty = false;
            if j.pending_probe && j.pending_outcome.is_none() {
                j.finish(
                    "interrupted",
                    "inconclusive",
                    "上一次探针执行被中断，结果不确定；请重新检测",
                    now(),
                );
                dirty = true;
            }
            if j.disable_state == "attempting" {
                j.disable_state = "pending".into();
                j.disable_error = None;
                dirty = true;
            }
            if j.group_state == "attempting" {
                j.group_state = "pending".into();
                j.group_error = None;
                dirty = true;
            }
            if dirty {
                j.action_message();
                changed.push(i);
            }
        }
        for i in changed {
            self.save_job(host, i).await?;
        }
        Ok(())
    }
    pub fn bank(&self, hash: &str) -> Result<Bank, PluginFault> {
        self.control
            .banks
            .iter()
            .find(|b| b.hash == hash)
            .cloned()
            .ok_or_else(|| fault("任务引用的指纹库不存在"))
    }
    pub fn active_bank(&self) -> Bank {
        self.control
            .banks
            .iter()
            .find(|b| b.hash == self.control.active_bank)
            .unwrap()
            .clone()
    }
    pub fn bank_status(&self) -> Value {
        json!({"capacityBytes":banks::BANK_BUDGET,"active":self.active_bank(),"previous":self.control.previous_bank.as_ref().and_then(|h|self.control.banks.iter().find(|b|&b.hash==h)),"builtin":banks::builtin(),"update":self.control.update,"engineCommit":banks::engine_commit()})
    }
    pub fn summaries(&self) -> Vec<Value> {
        self.jobs.iter().rev().map(|(j,_)| {
            let failure = j.attempts.last().and_then(|a| a.diagnostics.as_ref())
                .and_then(|d| d.failure.as_ref()).filter(|_| j.status == "failed" || j.waiting_for_retry());
            let score = j.rounds.last().and_then(|r|r.score.as_ref());
            json!({"id":j.id,"detectionMethod":j.config.methods()[0],"detectionMethods":j.config.methods(),"accountId":j.account_id,"accountName":j.account_name,"source":j.source,"plan":j.plan.as_ref().map(|p|json!({"id":p.id,"name":p.name})),"status":j.status,"verdict":j.verdict,"message":j.message,"createdAt":j.created_at,"finishedAt":j.finished_at,"roundCount":j.rounds.len(),"sampleCount":j.samples.len(),"consecutive":j.consecutive,"roundAttempts":j.round_attempts,"attemptLimit":j.config.failure_retries.saturating_add(1),"attemptCount":j.attempts.len(),"nextAt":j.next_at,"prediction":score.map(|s|&s.prediction),"probability":score.and_then(|s|s.probability),"bankHash":j.bank_hash,"disableState":j.disable_state,"groupState":j.group_state,"triggerGroupVerified":j.trigger_group_verified,"triggerCode":j.trigger.as_ref().map(|t|&t.code),"failure":failure})
        }).collect()
    }
    /// Decodes the job's bank into the in-process scoring cache (once per bank).
    async fn prepare_score(
        &mut self,
        host: &HostClient,
        i: usize,
    ) -> Result<Arc<crate::lmfpd::Detector>, PluginFault> {
        let bank = self.bank(self.jobs[i].0.bank_hash.as_ref().unwrap())?;
        if let Some(detector) = self.engine.cached(&bank.hash) {
            return Ok(detector);
        }
        let bytes = banks::read(host, &bank).await?;
        self.engine.load(&bank.hash, &bytes)
    }
    pub async fn set_config(
        mut state: MutexGuard<'_, Self>,
        host: &HostClient,
        mut config: Config,
        revision: u64,
    ) -> Result<Value, PluginFault> {
        if revision != state.control.config_revision {
            return Err(fault("配置已由其他页面更新，请刷新后重试"));
        }
        config.retention_days = HISTORY_RETENTION_DAYS;
        // Even when explicitly sent as null, persist the current config format.
        config.passive.get_or_insert_default();
        config.migrate_schedule();
        config.normalize_normal_groups();
        let bank = state.active_bank();
        config
            .validate(&bank.models.iter().map(|m| m.id.clone()).collect::<Vec<_>>())
            .map_err(fault)?;
        // Directory I/O must not delay the queue owner persisting a probe.
        let manager = MutexGuard::mutex(&state);
        drop(state);
        if !config.key_id.is_empty()
            && !host::keys(host)
                .await?
                .iter()
                .any(|k| k.id == config.key_id)
        {
            return Err(fault("所选Key不存在或已停用"));
        }
        Self::validate_target_group(host, &config, true).await?;
        state = manager.lock().await;
        state.load(host).await?;
        if revision != state.control.config_revision {
            return Err(fault("配置已由其他页面更新，请刷新后重试"));
        }
        // Switching banks can change the accepted model IDs without a config edit.
        if bank.hash != state.control.active_bank {
            return Err(fault("指纹库已切换，请刷新后重试"));
        }
        // A stale revision or validation error is read-only. Once mutation
        // starts, any error (including pruning) requires a durable reload.
        state.loaded = false;
        state.reconcile_schedules(&config);
        // Re-enabling starts from a fresh short window instead of replaying
        // errors logged while the trigger was off; disabling clears stale errors.
        match (
            state.control.config.trigger_error_codes.is_empty(),
            config.trigger_error_codes.is_empty(),
        ) {
            (true, false) => state.control.error_trigger.since = None,
            (false, true) => state.control.error_trigger.error = None,
            _ => {}
        }
        if state.control.config.trigger_paused && !config.trigger_paused {
            state.control.error_trigger.since = Some(now() + TRIGGER_OVERLAP_MS);
        }
        if state.control.config.adaptive_concurrency != config.adaptive_concurrency
            || state.control.config.key_id != config.key_id
        {
            state.dispatch = Default::default();
        }
        state.control.config = config;
        state.refresh_schedule_summary();
        if serde_json::to_vec(&state.control).unwrap().len() > host::STATE_LIMIT {
            return Err(fault(
                "配置与运行状态合计超过宿主单条存储预算，请减少固定账户或计划数量",
            ));
        }
        state.control.config_revision += 1;
        state.save(host).await?;
        // Deleting history requires multiple host calls per record. A live
        // probe needs this lock to persist its reply before the RPC expires.
        // The next submission or maintenance pass also enforces retention.
        if state.live_wave.upgrade().is_none() {
            state.prune(host).await?;
        }
        state.loaded = true;
        let reply = json!({"revision":state.control.config_revision,"config":state.control.config});
        let monitor = state.passive.clone();
        drop(state);
        monitor.refresh_scope(host).await;
        Ok(reply)
    }
    fn account_busy(&self, id: &str) -> bool {
        self.jobs
            .iter()
            .any(|(j, _)| j.account_id == id && (j.active() || j.actions_pending()))
    }
    pub async fn submit(
        &mut self,
        host: &HostClient,
        ids: Vec<String>,
        request: &str,
        busy_on_arrival: &BTreeSet<String>,
    ) -> Result<Vec<String>, PluginFault> {
        let rows = host::accounts(host).await?;
        self.submit_from(host, ids, request, Trigger::Manual(busy_on_arrival), &rows)
            .await
    }
    async fn submit_from(
        &mut self,
        host: &HostClient,
        ids: Vec<String>,
        request: &str,
        trigger: Trigger<'_>,
        rows: &[Account],
    ) -> Result<Vec<String>, PluginFault> {
        let (source, plan) = match trigger {
            Trigger::Manual(_) => ("manual", None),
            Trigger::Schedule(p) => ("schedule", Some(p)),
            Trigger::Passive => ("passive", None),
            Trigger::Log => ("error_code", None),
        };
        if request.is_empty() || request.len() > 128 || ids.is_empty() || ids.len() > 500 {
            return Err(fault("提交ID无效，或账户数量不在1至500之间"));
        }
        let mut unique = BTreeSet::new();
        if ids.iter().any(|id| id.len() > 128 || !unique.insert(id)) {
            return Err(fault("账户ID重复或过长"));
        }
        // All four sources share the same detection and group policy.
        let global = &self.control.config;
        let mut cfg = Config {
            detection: global.detection.clone(),
            retention_per_account: global.retention_per_account,
            passive: None,
            ..Config::default()
        };
        // Auto-isolation also needs to recognize legacy accounts in the test group.
        if !cfg.move_before_detection && !cfg.auto_move_group {
            cfg.pending_group_id.clear();
        }
        // Older readers reject the multi-group field. Only restoration jobs
        // need to persist it in their snapshot.
        cfg.restore_original &= cfg.auto_restore;
        if cfg.restore_original {
            cfg.normal_group_id.clear();
        }
        if !cfg.auto_restore || cfg.restore_original {
            cfg.normal_group_ids.clear();
        }
        if !cfg.uses_fingerprint() {
            cfg.request_model = ASTRA_MODEL.into();
        }
        cfg.validate(
            &self
                .active_bank()
                .models
                .iter()
                .map(|m| m.id.clone())
                .collect::<Vec<_>>(),
        )
        .map_err(fault)?;
        if cfg.key_id.is_empty() {
            return Err(fault("请先在参数配置页选择计量Key"));
        }
        Self::validate_target_group(host, &cfg, false).await?;
        let by_id =
            (ids.len() > 1).then(|| rows.iter().map(|a| (&a.id, a)).collect::<BTreeMap<_, _>>());
        let mut selected = vec![];
        for id in &ids {
            let legacy = format!(
                "j-{}",
                &banks::hash(format!("{request}:{id}").as_bytes())[..32]
            );
            // Preserve replay IDs from older releases while separating new
            // requests by source, even if a manual request uses a schedule ID.
            let existing = if self
                .jobs
                .iter()
                .any(|(j, _)| j.id == legacy && j.source == source)
            {
                legacy
            } else {
                format!(
                    "j-{}",
                    &banks::hash(format!("{source}:{request}:{id}").as_bytes())[..32]
                )
            };
            if self.control.job_ids.contains(&existing) {
                selected.push((existing, None));
                continue;
            }
            if self.account_busy(id)
                || matches!(trigger, Trigger::Manual(busy) if busy.contains(id))
            {
                continue;
            }
            let a = match &by_id {
                Some(index) => index.get(id).copied(),
                None => rows.iter().find(|a| a.id == *id),
            }
            .ok_or_else(|| fault(format!("账户已不存在：{id}")))?;
            if a.schedule_blocked() {
                continue;
            }
            if !a.supported || !a.enabled {
                return Err(fault(format!("账户未启用或不支持检测：{}", a.name)));
            }
            selected.push((existing, Some(a.clone())));
        }
        let mut incoming = Vec::new();
        let mut submitted = vec![];
        for (id, account) in selected {
            submitted.push(id.clone());
            let Some(a) = account else {
                continue;
            };
            let job = Job {
                id: id.clone(),
                active_top_p: cfg.uses_top_p(),
                account_id: a.id,
                account_name: a.email.filter(|s| !s.trim().is_empty()).unwrap_or(a.name),
                source: source.into(),
                plan: plan.map(|p| PlanSnapshot {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    legacy_auto_restore: false,
                    original_groups: a.groups.iter().map(|g| g.id.clone()).collect(),
                }),
                status: "queued".into(),
                verdict: String::new(),
                message: "等待检测".into(),
                created_at: now(),
                finished_at: None,
                next_at: 0,
                config: cfg.clone(),
                bank_hash: None,
                bank_commit: None,
                engine_commit: banks::engine_commit(),
                identity: None,
                rounds: vec![],
                method_results: vec![],
                samples: vec![],
                challenges: vec![],
                attempts: vec![],
                round_attempts: 0,
                consecutive: 0,
                low_retries_used: 0,
                pending_probe: false,
                pending_outcome: None,
                disable_state: "none".into(),
                disable_error: None,
                group_state: "none".into(),
                group_error: None,
                trigger_group_verified: false,
                original_group_ids: None,
                trigger: None,
            };
            incoming.push(job);
        }
        self.insert_jobs(host, incoming, &submitted).await?;
        Ok(submitted)
    }
    pub async fn cancel(
        &mut self,
        host: &HostClient,
        id: Option<&str>,
        source: Option<&str>,
    ) -> Result<(), PluginFault> {
        for i in 0..self.jobs.len() {
            if self.jobs[i].0.active()
                && id.is_none_or(|id| id == self.jobs[i].0.id)
                && source.is_none_or(|source| source == self.jobs[i].0.source)
            {
                self.jobs[i]
                    .0
                    .finish("cancelled", "inconclusive", "管理员取消检测", now());
                self.save_job(host, i).await?;
            }
        }
        Ok(())
    }
    pub async fn delete_job(&mut self, host: &HostClient, id: &str) -> Result<(), PluginFault> {
        let i = self
            .jobs
            .iter()
            .position(|(j, _)| j.id == id)
            .ok_or_else(|| fault("任务不存在"))?;
        if self.jobs[i].0.active() || self.jobs[i].0.actions_pending() {
            return Err(fault("请先取消活动检测，或等待调度与移组操作结束"));
        }
        self.remove_jobs(host, &BTreeSet::from([id.to_owned()]))
            .await
    }
    pub async fn delete_jobs(
        &mut self,
        host: &HostClient,
        ids: &[String],
    ) -> Result<Value, PluginFault> {
        let wanted: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
        let mut deleted = BTreeSet::new();
        let mut skipped = 0;
        for (j, _) in &self.jobs {
            if wanted.contains(j.id.as_str()) {
                if j.active() || j.actions_pending() {
                    skipped += 1;
                } else {
                    deleted.insert(j.id.clone());
                }
            }
        }
        self.remove_jobs(host, &deleted).await?;
        Ok(json!({"deleted":deleted.len(),"skipped":skipped}))
    }
    async fn gc_banks(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        let builtin = banks::builtin().hash;
        let mut keep = BTreeSet::from([builtin, self.control.active_bank.clone()]);
        if let Some(p) = &self.control.previous_bank {
            keep.insert(p.clone());
        }
        for (j, _) in &self.jobs {
            if j.active()
                && let Some(h) = &j.bank_hash
            {
                keep.insert(h.clone());
            }
        }
        // Delete data before metadata: cleanup is safe to retry while holding the controller lock.
        let obsolete: Vec<_> = self
            .control
            .banks
            .iter()
            .filter(|b| !keep.contains(&b.hash))
            .cloned()
            .collect();
        for b in obsolete {
            banks::remove(host, &b).await?;
            self.control.banks.retain(|v| v.hash != b.hash);
        }
        self.save(host).await
    }
    pub async fn check_update(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        self.control.update.last_attempt_at = Some(now());
        self.save(host).await?;
        let mirror = self.control.config.mirror_prefix.clone();
        let result = tokio::time::timeout(std::time::Duration::from_secs(24), async {
            let data = banks::download(host, &mirror, None).await?;
            let mut bank = banks::validate(&mut self.engine, &data)?;
            bank.stored_bytes = banks::stored_size(&banks::encode(&data)?);
            Ok(bank)
        })
        .await
        .unwrap_or_else(|_| Err(fault("更新检查超过24秒，当前指纹库保持可用")));
        match result {
            Ok(bank) => {
                let current = self.active_bank();
                self.control.update.added = bank
                    .models
                    .iter()
                    .filter(|m| !current.models.iter().any(|n| n.id == m.id))
                    .map(|m| m.id.clone())
                    .collect();
                self.control.update.removed = current
                    .models
                    .iter()
                    .filter(|m| !bank.models.iter().any(|n| n.id == m.id))
                    .map(|m| m.id.clone())
                    .collect();
                self.control.update.available = if bank.hash != current.hash {
                    Some(bank)
                } else {
                    None
                };
                self.control.update.checked_at = Some(now());
                self.control.update.error = None;
            }
            Err(e) => {
                self.control.update.error = Some(e.message);
                self.control.update.available = None;
            }
        }
        self.save(host).await
    }
    pub async fn apply_update(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        let candidate = self
            .control
            .update
            .available
            .clone()
            .ok_or_else(|| fault("请先检查更新，没有待应用版本"))?;
        if candidate.hash == self.control.active_bank {
            self.control.update.available = None;
            return self.save(host).await;
        }
        self.gc_banks(host).await?;
        let new_bank = !self.control.banks.iter().any(|b| b.hash == candidate.hash);
        let mirror = self.control.config.mirror_prefix.clone();
        let data = tokio::time::timeout(
            std::time::Duration::from_secs(24),
            banks::download(host, &mirror, Some(&candidate.commit)),
        )
        .await
        .map_err(|_| fault("指纹库下载超时"))??;
        if banks::hash(&data) != candidate.hash {
            return Err(fault("下载内容与检查时摘要不一致，请重新检查"));
        }
        let mut bank = banks::validate(&mut self.engine, &data)?;
        self.control
            .config
            .validate(&bank.models.iter().map(|m| m.id.clone()).collect::<Vec<_>>())
            .map_err(fault)?;
        if new_bank {
            let chunks = banks::encode(&data)?;
            bank.slot = (0..banks::SLOTS.len())
                .find(|&slot| {
                    !self
                        .control
                        .banks
                        .iter()
                        .any(|b| b.chunks > 0 && b.slot == slot)
                })
                .ok_or_else(|| fault("旧任务仍引用指纹库，待任务完成后再应用更新"))?;
            bank.stored_bytes = banks::stored_size(&chunks);
            bank.chunks = chunks.len();
            self.control.pending_bank = Some(bank.clone());
            self.save(host).await?;
            banks::persist(host, &bank, &chunks).await?;
            // read() verifies the full packed digest before publishing the pointer.
            banks::read(host, &bank).await?;
            self.control.banks.push(bank.clone());
        } else {
            // An already-cached rollback version must still be readable.
            banks::read(host, &self.bank(&bank.hash)?).await?;
        }
        self.control.previous_bank = Some(self.control.active_bank.clone());
        self.control.active_bank = bank.hash;
        self.control.pending_bank = None;
        self.control.update.available = None;
        self.control.update.error = None;
        self.save(host).await?;
        self.gc_banks(host).await
    }
    /// Explicit downgrade preparation. Never delete an active or pinned copy.
    pub async fn prepare_downgrade(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        if self
            .jobs
            .iter()
            .any(|(j, _)| j.active() || j.actions_pending())
        {
            return Err(fault("请等待所有任务和账户操作完成"));
        }
        let legacy = banks::legacy();
        let mut compatible = self.control.config.clone();
        compatible.schedules.clear();
        compatible.review_schedule_actions = false;
        compatible.review_test_group = false;
        compatible.move_before_detection = false;
        compatible.auto_restore = false;
        compatible.restore_original = false;
        compatible.pending_group_id.clear();
        compatible.schedule = Schedule::default();
        compatible.skip_detect_confirm = false;
        compatible.manual_restore_original = false;
        if compatible.trigger_paused {
            compatible.trigger_error_codes.clear();
        }
        compatible.trigger_paused = false;
        compatible.passive = None;
        compatible.keep_first_normal_group();
        compatible.keep_legacy_method();
        compatible
            .validate(
                &legacy
                    .models
                    .iter()
                    .map(|m| m.id.clone())
                    .collect::<Vec<_>>(),
            )
            .map_err(fault)?;
        // History records carry their own configuration snapshots.
        for i in 0..self.jobs.len() {
            let job = &mut self.jobs[i].0;
            let mut changed = job.config.keep_legacy_method();
            changed |= job.config.move_before_detection || !job.config.pending_group_id.is_empty();
            job.config.move_before_detection = false;
            job.config.auto_restore = false;
            changed |= std::mem::take(&mut job.config.restore_original);
            changed |= job.original_group_ids.take().is_some();
            job.config.pending_group_id.clear();
            job.active_top_p = false;
            changed |= job.config.passive.take().is_some();
            // Older audio enums cannot deserialize the NONE signal.
            for audio in job.rounds.iter_mut().map(|r| &mut r.audio).chain(
                job.attempts
                    .iter_mut()
                    .filter_map(|a| a.diagnostics.as_mut())
                    .map(|d| &mut d.audio),
            ) {
                if *audio == Some(AudioSignal::NotDetected) {
                    *audio = None;
                    changed = true;
                }
            }
            if changed || !job.config.normal_group_ids.is_empty() {
                job.config.keep_first_normal_group();
                self.save_job(host, i).await?;
            }
        }
        if !self.control.banks.iter().any(|b| b.hash == legacy.hash) {
            self.control.banks.push(legacy.clone());
        }
        self.control.active_bank = legacy.hash;
        self.control.previous_bank = None;
        self.control.update = Update::default();
        self.control.config = compatible;
        self.control.schedule_states.clear();
        self.control.last_schedule_at = None;
        self.control.next_due = None;
        self.control.schedule_error = None;
        self.control.config_revision += 1;
        self.save(host).await?;
        self.gc_banks(host).await?;
        self.control
            .banks
            .retain(|b| b.hash == self.control.active_bank);
        self.save(host).await
    }
    pub async fn switch_bank(
        &mut self,
        host: &HostClient,
        builtin: bool,
    ) -> Result<(), PluginFault> {
        let target = if builtin {
            banks::builtin().hash
        } else {
            self.control
                .previous_bank
                .clone()
                .ok_or_else(|| fault("没有可回退的指纹库"))?
        };
        let bank = self.bank(&target)?;
        self.control
            .config
            .validate(&bank.models.iter().map(|m| m.id.clone()).collect::<Vec<_>>())
            .map_err(fault)?;
        let data = banks::read(host, &bank).await?;
        banks::validate(&mut self.engine, &data)?;
        if target != self.control.active_bank {
            self.control.previous_bank = Some(self.control.active_bank.clone());
            self.control.active_bank = target;
            self.save(host).await?;
        }
        Ok(())
    }
    async fn check_identity(&self, host: &HostClient, i: usize) -> Result<Identity, PluginFault> {
        let j = &self.jobs[i].0;
        let a = host::runtime(host, &j.account_id).await?;
        if a.account_id != j.account_id || a.provider_id != "openai" || !a.enabled {
            return Err(fault("账户不存在、已停用或提供方已变化"));
        }
        let ident = host::identity(&a);
        if let Some(expected) = &j.identity
            && serde_json::to_value(expected).unwrap() != serde_json::to_value(&ident).unwrap()
        {
            return Err(fault("账户身份已变化，本次检测已终止"));
        }
        Ok(ident)
    }
    async fn validate_target_group(
        host: &HostClient,
        config: &Config,
        include_pending: bool,
    ) -> Result<(), PluginFault> {
        let check_pending = include_pending && config.move_before_detection;
        if !check_pending && config.target_group_id.is_empty() && config.normal_groups().is_empty()
        {
            return Ok(());
        }
        let groups = host::groups(host).await?;
        Self::check_groups(config, include_pending, &groups)
    }
    fn check_groups(
        config: &Config,
        include_pending: bool,
        groups: &[Group],
    ) -> Result<(), PluginFault> {
        let check_pending = include_pending && config.move_before_detection;
        if check_pending && !groups.iter().any(|g| g.id == config.pending_group_id) {
            return Err(fault("待测试分组不存在，请重新选择"));
        }
        if !config.target_group_id.is_empty()
            && !groups.iter().any(|g| g.id == config.target_group_id)
        {
            return Err(fault("降智目标分组不存在，请重新选择"));
        }
        if !all_exist(config.normal_groups(), groups) {
            return Err(fault("正常分组不存在，请重新选择"));
        }
        Ok(())
    }
    pub async fn account_page(
        host: &HostClient,
        rows: &[Account],
    ) -> Result<Vec<Value>, PluginFault> {
        let origins = Origins::load(host, rows.iter().map(|a| a.id.as_str())).await?;
        Ok(rows
            .iter()
            .map(|a| {
                let mut row = json!(a);
                if a.supported
                    && let [g] = a.groups.as_slice()
                    && let Some(original) = origins.get(&a.id, std::slice::from_ref(&g.id))
                    && original != [g.id.as_str()]
                {
                    row["originalGroupIds"] = json!(original);
                }
                row
            })
            .collect())
    }

    fn manual_groups(&self, destination: Destination) -> Result<&[String], PluginFault> {
        let config = &self.control.config;
        match destination {
            Destination::Normal if config.manual_restore_original => {
                Err(fault("手动移回目标已改为原分组，请刷新页面后重新确认"))
            }
            Destination::Normal if !config.normal_groups().is_empty() => Ok(config.normal_groups()),
            Destination::Normal => Err(fault("请先在参数配置中选择正常分组")),
            Destination::Degraded if !config.target_group_id.is_empty() => {
                Ok(std::slice::from_ref(&config.target_group_id))
            }
            Destination::Degraded => Err(fault("请先在参数配置中选择降智目标分组")),
            _ => Err(fault("请确认账户原分组后再移回")),
        }
    }

    /// Each batch has one destination. For original groups, verify every
    /// account against its own saved memberships before sending the batch.
    pub async fn move_accounts(
        &self,
        host: &HostClient,
        ids: &[String],
        destination: Destination,
        expected_groups: &[String],
    ) -> Result<Vec<String>, PluginFault> {
        let groups = if destination == Destination::Original {
            expected_groups
        } else {
            self.manual_groups(destination)?
        };
        let target = group_set(groups);
        if target != group_set(expected_groups) || target.len() != expected_groups.len() {
            return Err(fault("目标分组已改变，请刷新页面后重新确认"));
        }
        let selected: BTreeSet<_> = ids.iter().map(String::as_str).collect();
        if !(1..=1000).contains(&ids.len())
            || selected.len() != ids.len()
            || ids.iter().any(|id| id.is_empty() || id.len() > 128)
        {
            return Err(fault("每批须提供 1 至 1000 个不重复的有效账户 ID"));
        }
        let processing: BTreeSet<_> = self
            .jobs
            .iter()
            .filter(|(j, _)| j.active() || j.actions_pending())
            .map(|(j, _)| j.account_id.as_str())
            .collect();
        let eligible: Vec<_> = host::accounts(host)
            .await?
            .into_iter()
            .filter(|a| {
                selected.contains(a.id.as_str())
                    && a.supported
                    && !processing.contains(a.id.as_str())
                    && (destination == Destination::Original
                        || a.groups
                            .iter()
                            .map(|g| g.id.as_str())
                            .collect::<BTreeSet<_>>()
                            != target)
            })
            .map(|a| (a.id, a.groups.into_iter().map(|g| g.id).collect()))
            .collect();
        if eligible.is_empty() {
            return Ok(vec![]);
        }
        Self::write_groups(
            host,
            &self.control.config,
            eligible,
            groups,
            destination,
            true,
        )
        .await
    }

    pub async fn move_account_group(
        &self,
        host: &HostClient,
        account_id: &str,
        destination: Destination,
    ) -> Result<bool, PluginFault> {
        let groups = self.manual_groups(destination)?;
        if self.account_busy(account_id) {
            return Err(fault("该账户正在检测或处理中，请稍后再移组"));
        }
        let a = host::runtime(host, account_id).await?;
        if a.account_id != account_id || a.provider_id != "openai" {
            return Err(fault("账户不存在或提供方不受支持"));
        }
        let current = host::account_groups(host, account_id).await?;
        if group_set(&current) == group_set(groups) {
            return Ok(false);
        }
        Self::write_groups(
            host,
            &self.control.config,
            vec![(account_id.to_owned(), current)],
            groups,
            destination,
            false,
        )
        .await?;
        Ok(true)
    }

    async fn write_groups(
        host: &HostClient,
        config: &DetectionConfig,
        rows: Vec<(String, Vec<String>)>,
        groups: &[String],
        destination: Destination,
        batch: bool,
    ) -> Result<Vec<String>, PluginFault> {
        let label = match destination {
            Destination::Original => "原分组",
            Destination::Normal => "正常分组",
            Destination::Degraded => "降智目标分组",
            Destination::Pending => "待测试分组",
        };
        if !all_exist(groups, &host::groups(host).await?) {
            return Err(fault(format!("{label}不存在，已停止移组，请核对分组")));
        }
        let returning = matches!(destination, Destination::Normal | Destination::Original);
        let mut origins = Origins::load(host, rows.iter().map(|(id, _)| id.as_str())).await?;
        let target = group_set(groups);
        let mut ids = Vec::with_capacity(rows.len());
        for (id, current) in rows {
            if destination == Destination::Original {
                let saved = origins
                    .get(&id, &current)
                    .ok_or_else(|| fault("无历史原分组信息，请刷新并核对账户分组"))?;
                if group_set(saved) != target {
                    return Err(fault("原分组已变化，请刷新账户后核对"));
                }
                if group_set(&current) == target {
                    continue;
                }
            } else if !returning {
                origins.capture(&id, current, &groups[0], config);
            }
            ids.push(id);
        }
        if ids.is_empty() {
            return Ok(ids);
        }
        // A lost reply must never leave an isolated account without its snapshot.
        origins.save(host).await?;
        host::admin(
            host,
            "POST",
            "/api/admin/accounts/batch-update",
            Some(json!({"accountIds":ids,"groupIds":groups})),
        )
        .await?;
        if !batch && group_set(&host::account_groups(host, &ids[0]).await?) != target {
            return Err(fault(format!("移入{label}后校验未通过")));
        }
        if batch {
            // A batch may succeed for only some accounts. Keep the previous
            // location until each move between isolation groups is verified.
            let verified: BTreeSet<_> = host::accounts(host)
                .await?
                .into_iter()
                .filter(|a| {
                    a.groups
                        .iter()
                        .map(|g| g.id.as_str())
                        .collect::<BTreeSet<_>>()
                        == target
                })
                .map(|a| a.id)
                .collect();
            for id in ids.iter().filter(|id| verified.contains(*id)) {
                origins.finish(id, returning);
            }
        } else {
            for id in &ids {
                origins.finish(id, returning);
            }
        }
        origins.save(host).await?;
        Ok(ids)
    }
    // Disabled accounts remain eligible for moving: both actions can be enabled.
    async fn action_account(host: &HostClient, job: &Job) -> Result<bool, PluginFault> {
        let a = host::runtime(host, &job.account_id).await?;
        if a.account_id != job.account_id
            || a.provider_id != "openai"
            || job.identity.as_ref().is_none_or(|id| {
                serde_json::to_value(id).unwrap()
                    != serde_json::to_value(host::identity(&a)).unwrap()
            })
        {
            return Err(fault("账户身份已变化，调度操作已终止"));
        }
        Ok(a.enabled)
    }
    pub async fn disable(&mut self, host: &HostClient, i: usize) -> Result<(), PluginFault> {
        self.disable_before(host, i, None).await
    }
    async fn disable_before(
        &mut self,
        host: &HostClient,
        i: usize,
        deadline: Option<tokio::time::Instant>,
    ) -> Result<(), PluginFault> {
        if !self.jobs[i].0.can_disable() {
            return Err(fault("任务未满足已配置的关闭调度条件"));
        }
        self.jobs[i].0.disable_state = "attempting".into();
        self.jobs[i].0.disable_error = None;
        self.jobs[i].0.action_message();
        self.save_job(host, i).await?;
        let action = async {
            let j = &self.jobs[i].0;
            if Self::action_account(host, j).await? {
                host::admin(
                    host,
                    "POST",
                    "/api/admin/accounts/batch-update",
                    Some(json!({"accountIds":[j.account_id],"enabled":false})),
                )
                .await?;
            }
            if Self::action_account(host, j).await? {
                return Err(fault("账户关闭调度后校验未通过"));
            }
            Ok(())
        };
        let result = match deadline {
            Some(deadline) => match tokio::time::timeout_at(deadline, action).await {
                Ok(result) => result,
                Err(_) => {
                    // Disabling is idempotent; defer to the next callback
                    // instead of surfacing a false failure when the budget
                    // was already exhausted.
                    self.jobs[i].0.disable_state = "pending".into();
                    self.jobs[i].0.disable_error = None;
                    self.jobs[i].0.action_message();
                    return self.save_job(host, i).await;
                }
            },
            None => action.await,
        };
        match result {
            Ok(()) => self.jobs[i].0.disable_state = "disabled".into(),
            Err(e) => {
                self.jobs[i].0.disable_state = "failed".into();
                self.jobs[i].0.disable_error = Some(e.message);
            }
        }
        self.jobs[i].0.action_message();
        self.save_job(host, i).await
    }
    pub async fn move_group(&mut self, host: &HostClient, i: usize) -> Result<(), PluginFault> {
        self.move_group_before(host, i, None).await
    }
    async fn move_group_before(
        &mut self,
        host: &HostClient,
        i: usize,
        deadline: Option<tokio::time::Instant>,
    ) -> Result<(), PluginFault> {
        let job = &self.jobs[i].0;
        let restore = job.should_restore_group();
        if !restore && (job.verdict != "degraded" || !job.config.auto_move_group) {
            return Err(fault("任务未满足已配置的移组条件"));
        }
        self.jobs[i].0.group_state = "attempting".into();
        self.jobs[i].0.group_error = None;
        self.jobs[i].0.action_message();
        self.save_job(host, i).await?;
        let action = async {
            let j = &self.jobs[i].0;
            if restore {
                // A retry must never release an account isolated by a newer check.
                if self.jobs.iter().any(|(other, _)| {
                    other.account_id == j.account_id
                        && other.id != j.id
                        && other.created_at >= j.created_at
                }) {
                    return Err(fault("账户已有更新的检测任务，请核对结果后手动移回"));
                }
                Self::action_account(host, j).await?;
            }
            let (target, destination) = if restore && j.config.restore_original {
                (
                    j.original_group_ids
                        .as_deref()
                        .ok_or_else(|| fault("无历史原分组信息，请手动核对账户分组"))?,
                    Destination::Original,
                )
            } else if restore {
                (j.config.normal_groups(), Destination::Normal)
            } else {
                (
                    std::slice::from_ref(&j.config.target_group_id),
                    Destination::Degraded,
                )
            };
            let wanted = group_set(target);
            // Re-detection of an account that already sits in the target group
            // is a no-op. Check membership first so a late callback does not
            // spend its remaining budget on redundant identity/update calls.
            let current = host::account_groups(host, &j.account_id).await?;
            if group_set(&current) == wanted {
                return Ok(());
            }
            if j.trigger_group_verified {
                if current != [j.config.pending_group_id.as_str()] {
                    return Err(fault("账户分组已变化，已停止自动移组"));
                }
            } else if let Some(plan) = &j.plan
                && current.iter().collect::<BTreeSet<_>>()
                    != plan.original_groups.iter().collect::<BTreeSet<_>>()
            {
                return Err(fault("账户分组已变化，已停止计划自动移组"));
            }
            if !restore {
                Self::action_account(host, j).await?;
            }
            Self::write_groups(
                host,
                &j.config,
                vec![(j.account_id.clone(), current)],
                target,
                destination,
                false,
            )
            .await?;
            Self::action_account(host, j).await?;
            Ok(())
        };
        let result = match deadline {
            Some(deadline) => match tokio::time::timeout_at(deadline, action).await {
                Ok(result) => result,
                Err(_) => {
                    // The update is idempotent and membership is re-read on
                    // retry. Keep the action pending rather than reporting a
                    // failure when this callback simply ran out of budget.
                    self.jobs[i].0.group_state = "pending".into();
                    self.jobs[i].0.group_error = None;
                    self.jobs[i].0.action_message();
                    return self.save_job(host, i).await;
                }
            },
            None => action.await,
        };
        match result {
            Ok(()) => self.jobs[i].0.group_state = "moved".into(),
            Err(e) => {
                self.jobs[i].0.group_state = "failed".into();
                self.jobs[i].0.group_error = Some(e.message);
            }
        }
        self.jobs[i].0.action_message();
        self.save_job(host, i).await
    }
    async fn prepare_test_group(&mut self, host: &HostClient, i: usize) -> Result<(), PluginFault> {
        let deadline = self.deadline.unwrap() - Duration::from_millis(500);
        let action = async {
            let identity = self.check_identity(host, i).await?;
            if self.jobs[i].0.identity.is_none() {
                let j = &mut self.jobs[i].0;
                j.identity = Some(identity);
                j.message = "检测前正在移入待测试分组".into();
                self.save_job(host, i).await?;
            }
            let j = &self.jobs[i].0;
            let current = host::account_groups(host, &j.account_id).await?;
            let pending = std::slice::from_ref(&j.config.pending_group_id);
            if current != pending {
                if let Some(plan) = &j.plan
                    && group_set(&current) != group_set(&plan.original_groups)
                {
                    return Err(fault("账户分组已变化，已停止计划自动移组"));
                }
                Self::write_groups(
                    host,
                    &j.config,
                    vec![(j.account_id.clone(), current)],
                    pending,
                    Destination::Pending,
                    false,
                )
                .await?;
            }
            self.check_identity(host, i).await?;
            let original = if j.config.auto_restore && j.config.restore_original {
                Origins::load(host, std::iter::once(j.account_id.as_str()))
                    .await?
                    .get(&j.account_id, pending)
                    .map(<[String]>::to_vec)
            } else {
                None
            };
            Ok(original)
        };
        match tokio::time::timeout_at(deadline, action).await {
            // A state write or membership change may have committed.
            Err(_) => {
                self.loaded = false;
                return Err(fault("检测前移组超时，下次调度将重新核验"));
            }
            Ok(Err(e)) if !self.loaded => return Err(e),
            Ok(Err(e)) => self.jobs[i].0.finish(
                "failed",
                "inconclusive",
                format!("检测前移组失败，已停止检测：{}", e.message),
                now(),
            ),
            Ok(Ok(original)) => {
                let j = &mut self.jobs[i].0;
                j.original_group_ids = original;
                j.trigger_group_verified = true;
                j.message = "已移入待测试分组，等待检测".into();
            }
        }
        self.save_job(host, i).await
    }
    // Old versions allowed multiple active jobs per account. On upgrade keep
    // their snapshots and always finish the oldest one first, even during retries.
    fn active_jobs(&self) -> impl Iterator<Item = (usize, &Job)> {
        let mut occupied = BTreeSet::new();
        self.jobs.iter().enumerate().filter_map(move |(i, (j, _))| {
            (j.active() && occupied.insert(j.account_id.as_str())).then_some((i, j))
        })
    }
    pub fn has_due_jobs(&self) -> bool {
        let at = now();
        self.active_jobs().any(|(_, j)| j.next_at <= at)
    }

    /// Run one fair pass. Only the host maintenance entry can create automatic
    /// jobs. A UI dispatch and continuations only advance already saved work.
    pub async fn tick(
        mut state: MutexGuard<'_, Self>,
        host: &HostClient,
        budget: Duration,
        initial_budget: Duration,
        maintenance: bool,
    ) -> Result<Option<Duration>, PluginFault> {
        state
            .start_tick(host, budget, initial_budget, maintenance)
            .await?;
        let mut visited = BTreeSet::new();
        let mut deferred = false;
        while let Some(ready) = state.next_wave(host, &mut visited, deferred).await? {
            (state, deferred) = Self::probe_ready(state, host, ready, &mut visited).await?;
        }
        state
            .finish_tick(host, maintenance, deferred, visited.is_empty())
            .await
    }

    async fn start_tick(
        &mut self,
        host: &HostClient,
        budget: Duration,
        initial_budget: Duration,
        maintenance: bool,
    ) -> Result<(), PluginFault> {
        self.request_window = initial_budget.saturating_sub(Duration::from_secs(1));
        self.deadline =
            Some(tokio::time::Instant::now() + budget.saturating_sub(Duration::from_millis(400)));
        self.load(host).await?;
        self.recover_interrupted(host).await?;
        if maintenance {
            self.passive.flush(host).await?;
            self.prune(host).await?;
            self.poll_triggers(host).await?;
        }
        for i in 0..self.jobs.len() {
            if self.jobs[i].0.active() && self.progress.is_cancelled(&self.jobs[i].0.id) {
                self.jobs[i]
                    .0
                    .finish("cancelled", "inconclusive", "管理员取消检测", now());
                self.save_job(host, i).await?;
            }
        }
        if maintenance && self.control.next_due.is_some_and(|d| d <= now()) {
            self.run_due_plans(host).await?;
        }
        Ok(())
    }

    async fn next_wave(
        &mut self,
        host: &HostClient,
        visited: &mut BTreeSet<String>,
        deferred: bool,
    ) -> Result<Option<Vec<usize>>, PluginFault> {
        loop {
            // Finish confirmed actions before dispatching another account. A
            // completed action is persisted before the next one starts.
            if let Some(i) = self
                .jobs
                .iter()
                .position(|(j, _)| j.disable_state == "pending")
            {
                if self.remaining() < std::time::Duration::from_secs(6) {
                    break;
                }
                // Older packages could schedule a disable on an ambiguous rejection.
                if !self.jobs[i].0.can_disable() {
                    let job = &mut self.jobs[i].0;
                    job.disable_state = "cancelled".into();
                    job.message = "旧版拒绝记录无法确认账户认证失效，已取消停用".into();
                    self.save_job(host, i).await?;
                    continue;
                }
                self.disable_before(
                    host,
                    i,
                    self.deadline
                        .map(|d| d - std::time::Duration::from_millis(500)),
                )
                .await?;
                continue;
            }
            if let Some(i) = self
                .jobs
                .iter()
                .position(|(j, _)| j.group_state == "pending")
            {
                if self.remaining() < std::time::Duration::from_secs(6) {
                    break;
                }
                self.move_group_before(
                    host,
                    i,
                    self.deadline
                        .map(|d| d - std::time::Duration::from_millis(500)),
                )
                .await?;
                continue;
            }
            if self.remaining() < std::time::Duration::from_secs(6) {
                break;
            }
            // Isolate all eligible accounts before spending the callback on probes.
            let isolation = self.active_jobs().find_map(|(i, j)| {
                (j.status == "queued"
                    && j.config.move_before_detection
                    && !j.trigger_group_verified)
                    .then_some(i)
            });
            if let Some(i) = isolation {
                self.prepare_test_group(host, i).await?;
                continue;
            }
            if deferred {
                break;
            }
            let ready = self.ready_queue(visited);
            let Some(head) = ready.first().copied() else {
                break;
            };
            // 先恢复已落盘的回答/样本，不能为了重新采样丢弃可重放的结果。
            if self.jobs[head].0.pending_outcome.is_some() || self.jobs[head].0.round_ready() {
                visited.insert(self.jobs[head].0.id.clone());
                self.last_job_source = Some(self.jobs[head].0.source.clone());
                let result = async {
                    if self.jobs[head].0.pending_outcome.is_some() {
                        self.validate_probe(host, head).await?;
                    }
                    self.score_ready(host, head).await
                }
                .await;
                if let Err(e) = result {
                    if !self.loaded {
                        return Err(e);
                    }
                    self.jobs[head]
                        .0
                        .finish("failed", "inconclusive", e.message, now());
                    self.save_job(host, head).await?;
                }
                continue;
            }
            return Ok(Some(ready));
        }
        Ok(None)
    }

    async fn finish_tick(
        &mut self,
        host: &HostClient,
        maintenance: bool,
        deferred: bool,
        idle: bool,
    ) -> Result<Option<Duration>, PluginFault> {
        // A pass visits each job once, so even zero-delay retries cannot
        // jump ahead of accounts that have not had their first chance.
        if !deferred && let Some(delay) = self.next_dispatch_delay() {
            return Ok(Some(delay));
        }
        if maintenance
            && idle
            && !self.jobs.iter().any(|(j, _)| j.actions_pending())
            && !self.has_due_jobs()
            && self.remaining() >= Duration::from_secs(6)
        {
            if self.remaining() >= Duration::from_secs(25)
                && self.control.config.auto_check_updates
                && self.control.update.last_attempt_at.is_none_or(|at| {
                    now().saturating_sub(at)
                        >= u64::from(self.control.config.update_interval_hours) * 3600000
                })
            {
                self.check_update(host).await?;
            } else {
                self.gc_banks(host).await?;
            }
        }
        Ok(None)
    }

    /// Refill slots as peers finish. Keep the original per-pass order and
    /// never start an account action while another probe is still in flight.
    async fn probe_ready<'a>(
        mut state: MutexGuard<'a, Self>,
        host: &HostClient,
        mut ready: Vec<usize>,
        visited: &mut BTreeSet<String>,
    ) -> Result<(MutexGuard<'a, Self>, bool), PluginFault> {
        let mut limit = state.concurrency().min(ready.len());
        let adaptive = state.control.config.adaptive_concurrency && limit > 1;
        // Refresh between bounded batches while still allowing slot refills.
        // At most 32 accounts + 32 Keys, below the SDK limit of 200 IDs.
        if adaptive {
            ready.truncate(2 * limit);
        }
        let manager = MutexGuard::mutex(&state);
        let live = Arc::new(());
        state.live_wave = Arc::downgrade(&live);
        // A reload can rebuild the jobs vector while the lock is released.
        let candidates: Vec<_> = ready.iter().map(|&i| state.jobs[i].0.id.clone()).collect();
        if adaptive {
            let mut query = gateway_plugin_sdk::call::queues::QueueQuery::default();
            for i in ready {
                let job = &state.jobs[i].0;
                if !query.account_ids.contains(&job.account_id) {
                    query.account_ids.push(job.account_id.clone());
                }
                if !query.client_key_ids.contains(&job.config.key_id) {
                    query.client_key_ids.push(job.config.key_id.clone());
                }
            }
            drop(state);
            if let Ok(Ok(snapshot)) =
                tokio::time::timeout(Duration::from_millis(350), host.queues().snapshot(query))
                    .await
            {
                limit = crate::dispatch::queue_limit(limit, &snapshot);
            }
            state = manager.lock().await;
            state.load(host).await?;
            limit = limit.min(state.concurrency());
        }
        let reserve = state.effective_reserve(Self::finish_reserve(limit));
        let mut candidates = candidates.into_iter();
        let mut probes = JoinSet::new();
        let mut deferred = false;
        loop {
            while probes.len() < limit && !deferred && state.remaining() >= Duration::from_secs(6) {
                let Some(id) = candidates.next() else { break };
                let Some(i) = state
                    .jobs
                    .iter()
                    .position(|(j, _)| j.id == id && j.active())
                else {
                    continue;
                };
                // Only the outer loop consumes already persisted results.
                if state.jobs[i].0.pending_outcome.is_some()
                    || state.jobs[i].0.round_ready()
                    || state.jobs.iter().any(|(j, _)| j.actions_pending())
                {
                    break;
                }
                visited.insert(id);
                state.last_job_source = Some(state.jobs[i].0.source.clone());
                match state.begin_probe(host, i, reserve).await {
                    Ok(Some(task)) => {
                        probes.spawn(task.run());
                    }
                    Ok(None) => deferred = state.jobs[i].0.active(),
                    Err(e) => {
                        if !state.loaded {
                            return Err(e);
                        }
                        state.jobs[i]
                            .0
                            .finish("failed", "inconclusive", e.message, now());
                        state.save_job(host, i).await?;
                    }
                }
            }
            let mut received = vec![];
            while !probes.is_empty() {
                let completed = if received.is_empty() || state.remaining() < Duration::from_secs(6)
                {
                    // Only the queue owner advances probes. Management can use
                    // the shared state during the entire network wait.
                    drop(state);
                    let next = probes.join_next().await;
                    state = manager.lock().await;
                    state.load(host).await?;
                    next
                } else {
                    probes.try_join_next()
                };
                let Some(completed) = completed else { break };
                let (id, outcome) = completed.map_err(|_| fault("探针任务异常退出"))?;
                let index = state
                    .jobs
                    .iter()
                    .position(|(j, _)| j.id == id && j.pending_probe && j.active())
                    .ok_or_else(|| fault("探针任务返回了未知任务"))?;
                state.record_probe(host, index, outcome).await?;
                // Drain the current wave. Spend remaining retries only on a
                // fresh callback, never against the same rejected snapshot.
                deferred |= state.jobs[index]
                    .0
                    .pending_outcome
                    .as_ref()
                    .is_some_and(|o| {
                        o.diagnostics.kind == "configuration_not_sent"
                            && !o.permanent
                            && o.attempt <= state.jobs[index].0.config.failure_retries
                    });
                received.push(id);
            }
            let mut sampled = vec![];
            for id in received {
                let index = state
                    .jobs
                    .iter()
                    .position(|(j, _)| j.id == id)
                    .ok_or_else(|| fault("已保存的探针任务不存在"))?;
                match state.validate_probe(host, index).await {
                    Ok(true) => sampled.push(index),
                    Ok(false) => {}
                    Err(e) => {
                        if !state.loaded {
                            return Err(e);
                        }
                        state.jobs[index]
                            .0
                            .finish("failed", "inconclusive", e.message, now());
                        state.save_job(host, index).await?;
                    }
                }
            }
            for index in sampled {
                // The sample is already persisted at this point. If scoring
                // cannot finish before the deadline it records waiting_score
                // and the next callback retries without another model request.
                if let Err(e) = state.score_ready(host, index).await {
                    if !state.loaded {
                        return Err(e);
                    }
                    state.jobs[index]
                        .0
                        .finish("failed", "inconclusive", e.message, now());
                    state.save_job(host, index).await?;
                }
            }

            if probes.is_empty() {
                return Ok((state, deferred));
            }
        }
    }

    /// Do not hold a callback for a long timer or trade a retry for a
    /// shortened model timeout. begin_probe checks the actual wave again.
    fn next_dispatch_delay(&self) -> Option<Duration> {
        let now = now();
        let remaining = self.remaining();
        self.active_jobs()
            .filter_map(|(_, job)| {
                if job.pending_probe {
                    return None;
                }
                let delay = Duration::from_millis(job.next_at.saturating_sub(now));
                let window = if job.config.timeout_seconds == 0 {
                    self.request_window
                } else {
                    Duration::from_secs(job.config.timeout_seconds)
                };
                let needed = window
                    .saturating_add(Self::finish_reserve(1))
                    .max(Duration::from_secs(6));
                (delay <= Duration::from_secs(30) && remaining.saturating_sub(delay) >= needed)
                    .then_some(delay)
            })
            .min()
    }

    /// Merge live hits and CPR log entries before checking the shared cooldown.
    /// Log read failures are reported without blocking live observations.
    async fn poll_triggers(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        if self.control.config.trigger_paused {
            return Ok(());
        }
        let poll_logs = !self.control.config.trigger_error_codes.is_empty();
        let passive = self.control.config.passive.as_ref().filter(|p| p.enabled);
        if !poll_logs && passive.is_none() {
            return Ok(());
        }
        if self.remaining() < std::time::Duration::from_secs(8) {
            return Ok(());
        }
        let started = now();
        let since = self
            .control
            .error_trigger
            .since
            .map_or(started.saturating_sub(TRIGGER_LOOKBACK_MS), |since| {
                since.saturating_sub(TRIGGER_OVERLAP_MS)
            })
            .max(started.saturating_sub(TRIGGER_MAX_LOOKBACK_MS));
        let previous_error = self.control.error_trigger.error.clone();
        let previous_since = self.control.error_trigger.since;
        self.control.error_trigger.checked_at = Some(started);
        self.control.error_trigger.error = None;
        let mut records = vec![];
        if poll_logs {
            match host::request_logs(host, since).await {
                Ok(logs) => {
                    records = logs;
                    self.control.error_trigger.since = Some(started);
                }
                Err(e) => {
                    self.control.error_trigger.error =
                        Some(format!("读取请求错误日志失败：{}", e.message));
                }
            }
        }
        let own_requests: BTreeSet<&str> = self
            .jobs
            .iter()
            .flat_map(|(j, _)| j.attempts.iter())
            .filter_map(|a| a.request_id.as_deref())
            .collect();
        let hits = self.passive.candidates();
        let mut fresh = vec![];
        // Prefer a passive recheck when both sources match one account.
        for record in hits.iter().cloned().chain(records) {
            if self.control.error_trigger_seen.contains(&record.key) {
                continue;
            }
            let own = record.plugin_instance.as_deref() == Some(self.instance_id.as_str())
                || record
                    .request_id
                    .as_deref()
                    .is_some_and(|id| own_requests.contains(id));
            let codes = &self.control.config.trigger_error_codes;
            let matched = (!own)
                .then(|| {
                    record
                        .codes
                        .iter()
                        .find(|c| record.origin != TriggerOrigin::Log || codes.contains(c))
                })
                .flatten()
                .cloned();
            fresh.push((record, matched));
        }
        drop(own_requests);
        // Persist the watermark when entries arrive, an error clears, or the
        // stored value is old enough that a restart would re-read too much.
        let changed = !fresh.is_empty()
            || (self.control.error_trigger.since == Some(started)
                && previous_since
                    .is_none_or(|at| started.saturating_sub(at) >= TRIGGER_OVERLAP_MS));
        let accounts = if passive.is_some_and(|p| p.filtered())
            || fresh.iter().any(|(_, matched)| matched.is_some())
        {
            match self.passive.accounts(host).await {
                Ok(accounts) => accounts,
                Err(e) => {
                    // Leave the entries unseen so the next poll retries them.
                    self.control.error_trigger.since = previous_since;
                    self.control.error_trigger.error = Some(format!("读取账户失败：{}", e.message));
                    self.save(host).await?;
                    return Ok(());
                }
            }
        } else {
            vec![]
        };
        let cooldown = u64::from(self.control.config.trigger_cooldown_minutes) * 60_000;
        let mut candidates =
            std::collections::BTreeMap::<String, (host::RequestLog, TriggerCode, String)>::new();
        for (record, matched) in fresh {
            self.control.error_trigger_seen.push(record.key.clone());
            let Some(code) = matched else { continue };
            let account = record
                .account_id
                .as_deref()
                .and_then(|id| accounts.iter().find(|a| a.id == id))
                .or_else(|| {
                    [
                        record.account_email.as_deref(),
                        record.account_name.as_deref(),
                    ]
                    .into_iter()
                    .flatten()
                    .find_map(|name| {
                        accounts.iter().find(|a| {
                            a.id == name || a.email.as_deref() == Some(name) || a.name == name
                        })
                    })
                });
            let config = &self.control.config;
            let Some(account) = account.filter(|a| {
                a.enabled
                    && a.supported
                    && !a.schedule_blocked()
                    && match record.origin {
                        TriggerOrigin::Passive(_) => {
                            passive.is_some_and(|p| a.matches_scope(&p.plans, &p.groups))
                        }
                        TriggerOrigin::Log => {
                            a.matches_scope(&config.trigger_plans, &config.trigger_groups)
                        }
                    }
            }) else {
                continue;
            };
            // One check per account: skip while any detection runs, and for
            // the cooldown after the previous log or passive trigger.
            let observed_at = record.origin.observed_at(started);
            if self.account_busy(&account.id)
                || self.jobs.iter().any(|(j, _)| {
                    j.account_id == account.id
                        && (j
                            .finished_at
                            .is_some_and(|end| j.created_at <= observed_at && observed_at < end)
                            || (matches!(j.source.as_str(), "error_code" | "passive")
                                && observed_at.saturating_sub(j.created_at) < cooldown))
                })
            {
                continue;
            }
            let label = account
                .email
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| account.name.clone());
            candidates
                .entry(account.id.clone())
                .or_insert((record, code, label));
        }
        if self.control.error_trigger_seen.len() > TRIGGER_SEEN_LIMIT {
            let keep_from = self.control.error_trigger_seen.len() - TRIGGER_SEEN_LIMIT;
            self.control.error_trigger_seen.drain(..keep_from);
        }
        for (account_id, (record, code, label)) in candidates {
            let is_passive = matches!(record.origin, TriggerOrigin::Passive(_));
            let request = format!("request-log-{}", &banks::hash(record.key.as_bytes())[..32]);
            match self
                .submit_from(
                    host,
                    vec![account_id],
                    &request,
                    if is_passive {
                        Trigger::Passive
                    } else {
                        Trigger::Log
                    },
                    &accounts,
                )
                .await
            {
                Ok(ids) if ids.is_empty() => continue,
                Ok(ids) => {
                    if let Some(i) = ids
                        .first()
                        .and_then(|id| self.jobs.iter().position(|(j, _)| &j.id == id))
                        .filter(|i| self.jobs[*i].0.trigger.is_none())
                    {
                        self.jobs[i].0.trigger = Some(TriggerSource {
                            code: code.clone(),
                            request_id: record.request_id,
                            message: record.message,
                            observed_at: record.origin.observed_at(started),
                        });
                        self.jobs[i].0.message = if is_passive {
                            format!("被动检测命中 {code}，已排队主动检测")
                        } else {
                            format!("请求日志出现 {code}，已自动排队检测")
                        };
                        self.save_job(host, i).await?;
                    }
                    let status = &mut self.control.error_trigger;
                    status.matched_at = Some(now());
                    status.matched_account = Some(label);
                    status.matched_code = Some(code);
                    status.matched_total += 1;
                }
                Err(e) => {
                    if !self.loaded {
                        return Err(e);
                    }
                    self.control.error_trigger.error =
                        Some(format!("{label} 触发检测失败：{}", e.message));
                }
            }
        }
        if changed || self.control.error_trigger.error != previous_error {
            self.save(host).await?;
        } else {
            self.progress.set_trigger(self.trigger_status());
        }
        self.passive.acknowledge(&hits);
        Ok(())
    }
    pub fn trigger_status(&self) -> Value {
        let mut status = serde_json::to_value(&self.control.error_trigger).unwrap();
        let paused = self.control.config.trigger_paused;
        let passive = !paused
            && self
                .control
                .config
                .passive
                .as_ref()
                .is_some_and(|p| p.enabled);
        status["passive"] = json!(passive);
        status["enabled"] =
            json!(!paused && (passive || !self.control.config.trigger_error_codes.is_empty()));
        status["codes"] = json!(self.control.config.trigger_error_codes);
        status
    }
    fn remaining(&self) -> std::time::Duration {
        self.deadline
            .map(|d| d.saturating_duration_since(tokio::time::Instant::now()))
            .unwrap_or_default()
    }
    fn concurrency(&self) -> usize {
        self.dispatch.limit(&self.control.config)
    }
    /// Leave room at the end of the callback to persist every result in a
    /// parallel wave before the host cancels the maintenance RPC. Larger waves
    /// need more time for validation and per-job state writes.
    fn finish_reserve(wave: usize) -> std::time::Duration {
        let extra = u64::try_from(wave.saturating_sub(1)).unwrap_or(15) * 180;
        std::time::Duration::from_millis((300 + extra).min(3000))
    }
    fn effective_reserve(&self, requested: std::time::Duration) -> std::time::Duration {
        requested.min(
            self.remaining()
                .saturating_sub(std::time::Duration::from_secs(1)),
        )
    }
    fn ready_queue(&self, visited: &BTreeSet<String>) -> Vec<usize> {
        // Alternate sources within a pass. Stable ties keep submission order.
        let mut queue: Vec<(usize, (u8, u8, u8))> = self
            .active_jobs()
            .filter(|(_, j)| {
                !visited.contains(&j.id)
                    && (!j.pending_probe || j.pending_outcome.is_some())
                    && j.next_at <= now()
            })
            .map(|(i, j)| {
                (
                    i,
                    (
                        u8::from(j.samples.is_empty() && j.pending_outcome.is_none()),
                        u8::from(self.last_job_source.as_deref() == Some(j.source.as_str())),
                        u8::from(j.status != "running"),
                    ),
                )
            })
            .collect();
        queue.sort_by_key(|(_, key)| *key);
        queue.into_iter().map(|(i, _)| i).collect()
    }
    /// Grades the stored sample of one job. Probes never run here: a job
    /// reaches this method only with a validated sample ready for scoring.
    async fn score_ready(&mut self, host: &HostClient, i: usize) -> Result<(), PluginFault> {
        if !self.jobs[i].0.round_ready() {
            return Ok(());
        }
        // Scoring starts only when the callback still holds a safe share of
        // its budget; otherwise the validated sample waits for the next
        // dispatch instead of racing the callback deadline.
        if self.remaining() < std::time::Duration::from_millis(300) {
            self.progress
                .phase(&self.jobs[i].0.id, "waiting_score", json!({}));
            return Ok(());
        }
        self.progress
            .phase(&self.jobs[i].0.id, "scoring", json!({}));
        let deadline = self.deadline.unwrap() - std::time::Duration::from_millis(150);
        let scoring = async {
            let detector = self.prepare_score(host, i).await?;
            crate::engine::score(&detector, &self.jobs[i].0.samples)
        };
        let score = match tokio::time::timeout_at(deadline, scoring).await {
            Ok(result) => result?,
            Err(_) => {
                self.progress
                    .phase(&self.jobs[i].0.id, "waiting_score", json!({}));
                return Ok(()); // The validated sample is already persisted.
            }
        };
        let j = &mut self.jobs[i].0;
        let verdict = j.classify(&score);
        self.finish_round(host, i, verdict, Some(score), None).await
    }

    async fn finish_round(
        &mut self,
        host: &HostClient,
        i: usize,
        verdict: &str,
        score: Option<Score>,
        audio: Option<AudioSignal>,
    ) -> Result<(), PluginFault> {
        let j = &mut self.jobs[i].0;
        let score_unranked = score.as_ref().is_some_and(|s| s.results.is_empty());
        let method = j.current_method();
        let confirmation = j.confirming_method();
        j.rounds.push(Round {
            number: j.rounds.len() as u32 + 1,
            verdict: verdict.into(),
            score,
            audio,
            method: Some(method),
            confirmation,
            top_p: j
                .attempts
                .last()
                .and_then(|a| a.diagnostics.as_ref())
                .and_then(|d| d.top_p),
            finished_at: now(),
        });
        j.samples.clear();
        j.challenges.clear();
        j.round_attempts = 0;
        let method_rounds = j
            .rounds
            .iter()
            .rev()
            .take_while(|r| r.method.unwrap_or(method) == method && r.confirmation == confirmation)
            .count() as u32;
        let exhausted = method_rounds
            >= j.config.confirmation_rounds + j.config.low_confidence_retries
            || verdict == "low_confidence" && j.low_retries_used >= j.config.low_confidence_retries;
        if j.has_method_workflow()
            && (!matches!(verdict, "suspected" | "low_confidence") || exhausted)
        {
            let verdict = match verdict {
                "suspected" | "low_confidence" => "inconclusive",
                other => other,
            };
            let message = match verdict {
                "degraded" => "命中降智信号",
                "no_match" => "未命中降智信号",
                _ => "证据不足",
            };
            return self.finish_method(host, i, verdict, message.into()).await;
        }
        match verdict {
            "degraded" => j.finish_detection(verdict, "已确认降智", now()),
            "suspected" | "low_confidence" => {
                if exhausted {
                    j.finish(
                        "completed",
                        "inconclusive",
                        "复测预算已耗尽，证据不足，不关闭调度",
                        now(),
                    );
                } else {
                    if verdict == "low_confidence" {
                        j.low_retries_used += 1;
                    }
                    j.verdict = verdict.into();
                    j.message = if verdict == "low_confidence" && score_unranked {
                        "本轮未得到排名（回答不像模型输出），等待自动复测"
                    } else if verdict == "low_confidence" {
                        "所有模型概率均低于阈值，等待自动复测"
                    } else {
                        "疑似降智，等待连续复测确认"
                    }
                    .into();
                    j.next_at = now() + u64::from(j.config.retry_delay_seconds) * 1000;
                }
            }
            "no_match" => j.finish_detection(verdict, "未降智", now()),
            _ => j.finish(
                "completed",
                "inconclusive",
                if method == DetectionMethod::TopP {
                    "上游 top_p 缺失或无法判定，证据不足"
                } else {
                    "概率未达到降智判定阈值，证据不足"
                },
                now(),
            ),
        }
        if j.active() {
            self.progress
                .phase(&j.id, "waiting_retest", json!({"nextAt":j.next_at}));
        }
        self.save_probe_job(host, i).await
    }

    async fn finish_method(
        &mut self,
        host: &HostClient,
        i: usize,
        verdict: &str,
        message: String,
    ) -> Result<(), PluginFault> {
        let j = &mut self.jobs[i].0;
        let confirmation = j.confirming_method();
        j.method_results.push(MethodResult {
            method: j.current_method(),
            verdict: verdict.into(),
            confirmation,
            message,
        });
        j.samples.clear();
        j.challenges.clear();
        j.round_attempts = 0;
        j.consecutive = 0;
        j.low_retries_used = 0;
        let primary_left = j.method_results.len() < j.config.methods().len();
        let needs_confirmation = j.confirming_method() && j.has_primary_hit();
        if primary_left || needs_confirmation {
            j.verdict = if needs_confirmation { "suspected" } else { "" }.into();
            j.message = format!(
                "等待{}：{}",
                if needs_confirmation {
                    "复检"
                } else {
                    "检测"
                },
                j.current_method().label()
            );
            j.next_at = now();
            self.progress.phase(&j.id, "next_challenge", json!({}));
        } else if j
            .method_results
            .iter()
            .all(|result| result.verdict == "failed")
        {
            let reason = j.method_results.last().unwrap().message.clone();
            j.finish("failed", "inconclusive", reason, now());
            if j.can_disable() {
                j.disable_state = "pending".into();
                j.action_message();
            }
        } else {
            let verdict = j.method_verdict();
            let message = match verdict {
                "degraded" => "已确认降智",
                "no_match" => "未降智",
                _ if confirmation => "复检未确认降智，证据不足",
                _ => "检测证据不足",
            };
            j.finish_detection(verdict, message, now());
        }
        self.save_probe_job(host, i).await
    }
    /// Prepares one account for a model probe and returns the request task.
    /// `Ok(None)` means nothing will be sent this callback: the request was
    /// cancelled, had been interrupted before, or must not start inside a
    /// shortened window. All bookkeeping up to `pending_probe` stays here so
    /// the spawned task only performs network work.
    async fn begin_probe(
        &mut self,
        host: &HostClient,
        i: usize,
        reserve: std::time::Duration,
    ) -> Result<Option<ProbeTask>, PluginFault> {
        if self.progress.is_cancelled(&self.jobs[i].0.id) {
            self.jobs[i]
                .0
                .finish("cancelled", "inconclusive", "管理员取消检测", now());
            return self.save_job(host, i).await.map(|()| None);
        }
        if self.jobs[i].0.pending_probe {
            self.jobs[i].0.finish(
                "interrupted",
                "inconclusive",
                "上一次探针执行被中断，请新建检测",
                now(),
            );
            return self.save_job(host, i).await.map(|()| None);
        }
        if self.jobs[i].0.status == "queued" {
            let ident = self.check_identity(host, i).await?;
            self.jobs[i].0.identity = Some(ident);
            if self.jobs[i].0.config.uses_fingerprint() {
                let bank = self.active_bank();
                self.jobs[i].0.bank_hash = Some(bank.hash);
                self.jobs[i].0.bank_commit = Some(bank.commit);
            }
            self.jobs[i].0.status = "running".into();
            self.jobs[i].0.message = "准备第一轮挑战".into();
            self.save_job(host, i).await?;
        }
        if self.jobs[i].0.challenges.is_empty() {
            self.progress
                .phase(&self.jobs[i].0.id, "preparing", json!({}));
            let job = &mut self.jobs[i].0;
            let method = job.current_method();
            if method == DetectionMethod::Fingerprint {
                job.challenges = crate::engine::challenges(job.config.challenges_per_round)?;
                self.prepare_score(host, i).await?;
            } else {
                let prompt = if method == DetectionMethod::TopP {
                    "Reply with only OK."
                } else {
                    "Answer only AUDIO if there is an audio attachment, otherwise answer NONE."
                };
                job.challenges = vec![Challenge {
                    id: format!("probe-{}", uuid::Uuid::new_v4()),
                    prompt: prompt.into(),
                    expected_count: 0,
                }];
            }
            self.save_job(host, i).await?;
        }
        // 每一波都比较扣除收尾后的实际窗口，顺延不消耗采样尝试。
        let request_window = self.request_window.saturating_sub(reserve);
        let desired = if self.jobs[i].0.config.timeout_seconds == 0 {
            request_window
        } else {
            request_window.min(std::time::Duration::from_secs(
                self.jobs[i].0.config.timeout_seconds,
            ))
        };
        let available = self.remaining().saturating_sub(reserve);
        if available < desired.saturating_sub(std::time::Duration::from_millis(500)) {
            self.jobs[i].0.message = "准备完成，等待下一次调度发起请求".into();
            self.progress
                .phase(&self.jobs[i].0.id, "waiting_request", json!({}));
            self.save_probe_job(host, i).await?;
            return Ok(None);
        }
        let challenge = self.jobs[i].0.challenges[self.jobs[i].0.samples.len()].clone();
        self.check_identity(host, i).await?;
        self.jobs[i].0.pending_probe = true;
        self.jobs[i].0.round_attempts += 1;
        self.jobs[i].0.message = format!("第{}轮，正在检测", self.jobs[i].0.rounds.len() + 1);
        self.save_job(host, i).await?;
        self.progress.phase(&self.jobs[i].0.id,"requesting",json!({"round":self.jobs[i].0.rounds.len()+1,"attempt":self.jobs[i].0.round_attempts,"challenge":self.jobs[i].0.samples.len()+1,"challengeCount":self.jobs[i].0.challenges.len(),"expectedCount":challenge.expected_count}));
        Ok(Some(ProbeTask {
            job: self.jobs[i].0.clone(),
            prompt: challenge.prompt,
            host: host.clone(),
            deadline: self.deadline.map(|d| d.checked_sub(reserve).unwrap_or(d)),
            target_window: desired,
            progress: self.progress.clone(),
        }))
    }
    /// 先保存可重放回执，避免校验进程或回调被取消时丢失已收到的回答。
    async fn record_probe(
        &mut self,
        host: &HostClient,
        i: usize,
        result: Result<ExecutionResult, Box<ExecutionError>>,
    ) -> Result<(), PluginFault> {
        let j = &mut self.jobs[i].0;
        let challenge = &j.challenges[j.samples.len()];
        let (request_id, text, error, permanent, diagnostics) = match result {
            Ok(result) => (
                result.request_id,
                result.text,
                None,
                false,
                result.diagnostics,
            ),
            Err(error) => (
                error.request_id,
                None,
                Some(error.message),
                error.permanent,
                error.diagnostics,
            ),
        };
        j.pending_outcome = Some(ProbeOutcome {
            challenge_id: challenge.id.clone(),
            expected_count: challenge.expected_count,
            attempt: j.round_attempts,
            at: now(),
            request_id,
            text,
            error,
            permanent,
            diagnostics,
        });
        j.pending_probe = false;
        j.message = "已保存回答，等待校验".into();
        // JSON 转义也计入 250KB 存储限制；超限是明确失败，不能静默截断样本。
        if j.pending_outcome
            .as_ref()
            .and_then(|o| o.text.as_ref())
            .is_some_and(|text| text.len() > 32768)
            || serde_json::to_vec(j).unwrap().len() > 240000
        {
            let outcome = j.pending_outcome.as_mut().unwrap();
            outcome.text = None;
            outcome.error =
                Some("模型回答或任务记录超过可持久化样本上限，请减少输出长度或重试次数".into());
            outcome.permanent = true;
            // 本地存储上限不属于请求拒绝，不能继续重试或触发账户停用。
            outcome.diagnostics.kind = "persistence_limit".into();
            outcome.diagnostics.audio = None;
            outcome.diagnostics.failure = None;
        }
        self.progress.phase(&j.id, "waiting_validation", json!({}));
        self.save_probe_job(host, i).await
    }
    /// 只消费已持久化回执；尝试记录、样本与回执消费通过同一次 CAS 保存。
    async fn validate_probe(&mut self, host: &HostClient, i: usize) -> Result<bool, PluginFault> {
        let Some(outcome) = self.jobs[i].0.pending_outcome.clone() else {
            return Ok(false);
        };
        let blocked = outcome.diagnostics.kind == "schedule_blocked";
        if blocked || self.progress.is_cancelled(&self.jobs[i].0.id) {
            let reason = if blocked {
                "非当班或班次额度达限，已跳过检测"
            } else {
                "管理员取消检测"
            };
            self.jobs[i].0.attempts.push(Attempt {
                request_id: outcome.request_id,
                at: outcome.at,
                error: Some(reason.into()),
                diagnostics: Some(outcome.diagnostics),
            });
            self.jobs[i].0.pending_probe = false;
            self.jobs[i]
                .0
                .finish("cancelled", "inconclusive", reason, now());
            return self.save_probe_job(host, i).await.map(|()| false);
        }
        let j = &self.jobs[i].0;
        if outcome.attempt != j.round_attempts
            || j.challenges.get(j.samples.len()).is_none_or(|c| {
                c.id != outcome.challenge_id || c.expected_count != outcome.expected_count
            })
        {
            return Err(fault("探针回执与任务轮次不一致"));
        }
        if outcome.text.is_some() && self.remaining() < std::time::Duration::from_millis(350) {
            self.progress.phase(&j.id, "waiting_validation", json!({}));
            return Ok(false);
        }
        self.progress
            .phase(&self.jobs[i].0.id, "validating", json!({}));
        let audio = outcome.diagnostics.audio;
        let top_p = outcome.diagnostics.top_p;
        let method = j.current_method();
        let (numbers, error) = if method != DetectionMethod::Fingerprint {
            (None, outcome.error)
        } else if let Some(text) = &outcome.text {
            match crate::engine::sample(text, outcome.expected_count, outcome.diagnostics.partial) {
                Ok(numbers) => (Some(numbers), None),
                Err(error) => (
                    None,
                    Some(if outcome.diagnostics.partial {
                        format!("部分结果未通过样本校验：{}", error.message)
                    } else {
                        error.message
                    }),
                ),
            }
        } else {
            (None, outcome.error)
        };
        let retry_ms = if j.config.adaptive_concurrency {
            if self.control.config.key_id == j.config.key_id {
                self.dispatch.observe(
                    &self.control.config,
                    &outcome.diagnostics,
                    error.is_none(),
                    now(),
                );
            }
            crate::dispatch::retry_ms(&outcome.diagnostics, j.config.retry_delay_seconds, &j.id)
        } else {
            u64::from(j.config.retry_delay_seconds) * 1000
        };
        let j = &mut self.jobs[i].0;
        // 请求拒绝也遵循用户配置的重试预算；本地无法持久化的回答仍直接终止。
        let permanent = outcome.permanent && outcome.diagnostics.kind != "request_rejected";
        j.pending_probe = false;
        j.pending_outcome = None;
        j.attempts.push(Attempt {
            request_id: outcome.request_id,
            at: outcome.at,
            error: error.clone(),
            diagnostics: Some(outcome.diagnostics),
        });
        if method == DetectionMethod::Audio
            && let Some(signal) = audio
        {
            let verdict = match signal {
                AudioSignal::Unsupported | AudioSignal::NotDetected => j.confirm_hit(true),
                AudioSignal::TooShort | AudioSignal::Accepted => j.confirm_hit(false),
            };
            self.finish_round(host, i, verdict, None, audio).await?;
            return Ok(false);
        }
        if method == DetectionMethod::TopP && error.is_none() {
            let verdict = match top_p {
                Some(0.98) => j.confirm_hit(true),
                Some(1.0) => j.confirm_hit(false),
                _ => "inconclusive",
            };
            self.finish_round(host, i, verdict, None, None).await?;
            return Ok(false);
        }
        let sampled;
        if let Some(numbers) = numbers {
            j.samples.push(Sample {
                numbers,
                expected_count: outcome.expected_count,
            });
            if !j.round_ready() {
                // More challenges in this round: each challenge has its own failure-retry budget.
                j.round_attempts = 0;
                j.message = format!(
                    "第{}轮已获得 {}/{} 个有效样本，继续采样",
                    j.rounds.len() + 1,
                    j.samples.len(),
                    j.challenges.len()
                );
                j.next_at = now();
                self.progress.phase(&j.id, "next_challenge", json!({}));
                self.save_probe_job(host, i).await?;
                return Ok(false);
            }
            j.message = if j
                .attempts
                .last()
                .and_then(|a| a.diagnostics.as_ref())
                .is_some_and(|d| d.partial)
            {
                "已接纳本轮部分结果，样本校验通过，等待评分"
            } else {
                "已获得本轮有效样本，等待评分"
            }
            .into();
            sampled = true;
        } else if permanent || j.round_attempts > j.config.failure_retries {
            if j.has_method_workflow() && !permanent {
                return self
                    .finish_method(
                        host,
                        i,
                        "failed",
                        error.unwrap_or_else(|| "采样失败".into()),
                    )
                    .await
                    .map(|()| false);
            }
            j.finish(
                "failed",
                "inconclusive",
                error.unwrap_or_else(|| "采样失败".into()),
                now(),
            );
            if j.can_disable() {
                j.disable_state = "pending".into();
                j.action_message();
            } else if j
                .attempts
                .last()
                .and_then(|a| a.diagnostics.as_ref())
                .is_some_and(|d| {
                    matches!(d.kind.as_str(), "request_rejected" | "account_auth_failed")
                })
            {
                j.message.push_str("；保留账户调度，等待下次自动检测");
            }
            sampled = false;
        } else {
            j.message = format!(
                "{}；等待重试（{}/{}）",
                error.unwrap_or_default(),
                j.round_attempts,
                j.config.failure_retries
            );
            j.next_at = now().saturating_add(retry_ms);
            self.progress
                .phase(&j.id, "waiting_retry", json!({"nextAt":j.next_at}));
            sampled = false;
        }
        self.save_probe_job(host, i).await?;
        Ok(sampled)
    }
}

/// One in-flight model probe. The task owns only network work: it never
/// touches jobs, host state or the scoring worker, so several of them can run
/// at the same time inside a single maintenance callback.
struct ProbeTask {
    job: crate::domain::Job,
    prompt: String,
    host: HostClient,
    deadline: Option<tokio::time::Instant>,
    target_window: std::time::Duration,
    progress: Arc<Progress>,
}
impl ProbeTask {
    async fn run(self) -> (String, Result<ExecutionResult, Box<ExecutionError>>) {
        let outcome = host::execute(
            &self.host,
            &self.job,
            &self.prompt,
            self.deadline,
            self.target_window,
            self.progress,
        )
        .await;
        (self.job.id.clone(), outcome)
    }
}
