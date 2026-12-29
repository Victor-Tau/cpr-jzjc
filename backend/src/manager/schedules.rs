//! Persist one clock per plan. A due timestamp is also the replay key until
//! the submission and the new clock have both been committed.
use super::*;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScheduleState {
    pub next_due: Option<u64>,
    last_run_at: Option<u64>,
    error: Option<String>,
    matched: usize,
    submitted: usize,
    busy: usize,
    overlap: usize,
}

impl Manager {
    pub(super) fn load_schedules(&mut self) {
        let c = &mut self.control;
        c.config.migrate_schedule();
        for p in &c.config.schedules {
            let state = c.schedule_states.entry(p.id.clone()).or_default();
            if p.id == "legacy" && c.config.schedules.len() == 1 {
                state.next_due = c.next_due;
                state.last_run_at = c.last_schedule_at;
                state.error = c.schedule_error.clone();
            }
            if p.schedule.enabled {
                state
                    .next_due
                    .get_or_insert_with(|| next_due(&p.schedule, now()));
            } else {
                state.next_due = None;
            }
        }
        self.refresh_schedule_summary();
    }

    pub(super) fn reconcile_schedules(&mut self, config: &Config) {
        let c = &mut self.control;
        c.schedule_states
            .retain(|id, _| config.schedules.iter().any(|p| &p.id == id));
        let time = now();
        for plan in &config.schedules {
            let old = c.config.schedules.iter().find(|p| p.id == plan.id);
            let state = c.schedule_states.entry(plan.id.clone()).or_default();
            if old.is_none_or(|p| p.schedule.normalized() != plan.schedule.normalized()) {
                state.next_due = plan
                    .schedule
                    .enabled
                    .then(|| next_due(&plan.schedule, time));
                state.error = None;
            }
        }
    }

    pub(super) fn refresh_schedule_summary(&mut self) {
        let c = &mut self.control;
        c.next_due = c.schedule_states.values().filter_map(|s| s.next_due).min();
        c.last_schedule_at = c
            .schedule_states
            .values()
            .filter_map(|s| s.last_run_at)
            .max();
        c.schedule_error = c.config.schedules.iter().find_map(|p| {
            let error = c.schedule_states.get(&p.id)?.error.as_ref()?;
            Some(if c.config.schedules.len() == 1 {
                error.clone()
            } else {
                format!("{}：{error}", p.name)
            })
        });
    }

    pub(super) async fn run_due_plans(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        let at = now();
        let mut due = self
            .control
            .config
            .schedules
            .iter()
            .filter_map(|p| {
                let d = self.control.schedule_states.get(&p.id)?.next_due?;
                (p.schedule.enabled && d <= at).then(|| (p.clone(), d))
            })
            .collect::<Vec<_>>();
        due.sort_by_key(|(p, _)| std::cmp::Reverse(p.priority));
        let rows = host::accounts(host).await?;
        let mut claimed = BTreeSet::new();
        for (p, d) in due {
            if self.remaining() < Duration::from_secs(6) {
                break;
            }
            let request = if p.id == "legacy" {
                format!("schedule-{d}")
            } else {
                format!("plan-{}-{d}", p.id)
            };
            self.enqueue_plan(host, &p, &rows, &mut claimed, &request, None)
                .await?;
        }
        Ok(())
    }

    pub async fn run_now(
        &mut self,
        host: &HostClient,
        id: &str,
        request: &str,
        busy_on_arrival: &BTreeSet<String>,
    ) -> Result<Value, PluginFault> {
        if request.is_empty() || request.len() > 128 {
            return Err(fault("执行请求 ID 无效"));
        }
        let p = self
            .control
            .config
            .schedules
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or_else(|| fault("定时计划不存在"))?;
        let rows = host::accounts(host).await?;
        let request = format!("now-{}-{}", p.id, &banks::hash(request.as_bytes())[..32]);
        self.enqueue_plan(
            host,
            &p,
            &rows,
            &mut BTreeSet::new(),
            &request,
            Some(busy_on_arrival),
        )
        .await?;
        Ok(json!(self.control.schedule_states[&p.id]))
    }

    async fn enqueue_plan(
        &mut self,
        host: &HostClient,
        p: &Plan,
        rows: &[Account],
        claimed: &mut BTreeSet<String>,
        request: &str,
        manual_busy: Option<&BTreeSet<String>>,
    ) -> Result<(), PluginFault> {
        let s = &p.schedule;
        let mut state = ScheduleState::default();
        let mut ids = vec![];
        for a in rows.iter().filter(|a| {
            a.enabled
                && a.supported
                && !a.schedule_blocked()
                && if s.scope == "ids" {
                    s.account_ids.contains(&a.id)
                } else {
                    a.matches(&s.filter)
                }
        }) {
            state.matched += 1;
            if claimed.contains(&a.id) {
                state.overlap += 1;
            } else if self.account_busy(&a.id)
                || manual_busy.is_some_and(|busy| busy.contains(&a.id))
            {
                state.busy += 1;
            } else {
                ids.push(a.id.clone());
            }
        }
        if !ids.is_empty() {
            match self
                .submit_from(host, ids.clone(), request, Trigger::Schedule(p), rows)
                .await
            {
                Ok(jobs) => {
                    state.submitted = jobs.len();
                    claimed.extend(ids);
                }
                Err(e) if !self.loaded => return Err(e),
                Err(e) => state.error = Some(e.message.chars().take(256).collect()),
            }
        }
        let time = now();
        state.last_run_at = Some(time);
        state.next_due = if manual_busy.is_none() {
            Some(next_due(s, time))
        } else {
            self.control
                .schedule_states
                .get(&p.id)
                .and_then(|r| r.next_due)
        };
        self.control.schedule_states.insert(p.id.clone(), state);
        self.refresh_schedule_summary();
        self.save(host).await
    }
}
