//! Reserve the entire submission before writing a batch. The control record
//! doubles as a short-lived journal so a restart can finish an interrupted batch.
use super::*;

const JOB_LIMIT: usize = 2_000;
// Leave 4 MiB for live samples, pending receipts and follow-up actions.
const WATERMARK: usize = 12 * 1024 * 1024;

impl Manager {
    pub(super) async fn insert_jobs(
        &mut self,
        host: &HostClient,
        jobs: Vec<Job>,
        submitted: &[String],
    ) -> Result<(), PluginFault> {
        if jobs.is_empty() {
            return Ok(());
        }
        let sizes: Vec<_> = jobs
            .iter()
            .map(|j| serde_json::to_vec(j).unwrap().len() + 1)
            .collect();
        let protected = submitted.iter().map(String::as_str).collect();
        let removed = self.evictions(&protected, jobs.len(), sizes.iter().sum())?;
        // Reserve all new fixed-width IDs and the JSON framing for "inserting".
        let mut planned = self.control.clone();
        planned.job_ids.retain(|id| !removed.contains(id));
        planned.job_ids.extend(jobs.iter().map(|j| j.id.clone()));
        let room =
            host::STATE_LIMIT.saturating_sub(serde_json::to_vec(&planned).unwrap().len() + 32);
        if sizes.iter().any(|size| *size > room) {
            return Err(fault("任务索引存储空间不足，请减少计划或清理历史记录"));
        }
        self.remove_jobs(host, &removed).await?;
        let mut used = 0;
        for (job, size) in jobs.into_iter().zip(sizes) {
            if self.control.inserting.len() == 50 || used + size > room {
                self.commit_batch(host).await?;
                used = 0;
            }
            self.control.inserting.push(job);
            used += size;
        }
        self.commit_batch(host).await?;
        self.progress.wake_queue();
        Ok(())
    }

    async fn commit_batch(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        self.write_control(host).await?;
        if let Err(e) = self.finish_batch(host).await {
            self.loaded = false;
            return Err(e);
        }
        self.publish(None);
        Ok(())
    }

    pub(super) async fn finish_batch(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        if self.control.inserting.is_empty() {
            return Ok(());
        }
        for job in std::mem::take(&mut self.control.inserting) {
            let id = job.id.clone();
            // A lost acknowledgement may have committed this key already.
            let (job, version) = match host::state_get(host, "jobs", &id).await? {
                Some(old) => (
                    Job::from_stored(old.value, now()).map_err(|_| fault("已有提交记录损坏"))?,
                    old.version,
                ),
                None => {
                    let v = host::state_put(host, "jobs", &id, &job, None).await?;
                    (job, v)
                }
            };
            self.jobs.push((job, Some(version)));
            self.control.job_ids.push(id);
        }
        self.write_control(host).await
    }

    pub(super) async fn remove_jobs(
        &mut self,
        host: &HostClient,
        removed: &BTreeSet<String>,
    ) -> Result<(), PluginFault> {
        if removed.is_empty() {
            return Ok(());
        }
        // Keep keys indexed until deletion succeeds. load() skips missing keys.
        for id in removed {
            if let Err(e) = host::state_delete(host, "jobs", id).await {
                self.loaded = false;
                return Err(e);
            }
        }
        self.control.job_ids.retain(|id| !removed.contains(id));
        self.jobs.retain(|(job, _)| !removed.contains(&job.id));
        self.save(host).await
    }

    pub(super) async fn prune(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        let removed = self.evictions(&BTreeSet::new(), 0, 0)?;
        self.remove_jobs(host, &removed).await
    }

    fn evictions(
        &self,
        replay: &BTreeSet<&str>,
        incoming: usize,
        mut bytes: usize,
    ) -> Result<BTreeSet<String>, PluginFault> {
        let keep = self.control.config.retention_per_account.max(1) as usize;
        let mut order: Vec<_> = self.jobs.iter().map(|(j, _)| j).collect();
        order.sort_by_key(|j| std::cmp::Reverse(j.created_at));
        let mut seen = BTreeMap::new();
        let mut removed = BTreeSet::new();
        let mut candidates = Vec::new();
        for j in order {
            let n = seen.entry(&j.account_id).or_insert(0usize);
            *n += 1;
            let size = serde_json::to_vec(j).unwrap().len();
            if !j.active()
                && !j.actions_pending()
                && j.disable_state != "failed"
                && j.group_state != "failed"
                && !replay.contains(j.id.as_str())
            {
                if *n > keep {
                    removed.insert(j.id.clone());
                    continue;
                }
                candidates.push((&j.id, size, *n == 1));
            }
            bytes += size;
        }
        let mut count = self.jobs.len() + incoming - removed.len();
        // Reclaim older duplicates before the last report of any account.
        for last in [false, true] {
            for &(id, size, latest) in candidates.iter().rev() {
                if count <= JOB_LIMIT && bytes <= WATERMARK {
                    break;
                }
                if last == latest {
                    removed.insert(id.clone());
                    count -= 1;
                    bytes -= size;
                }
            }
        }
        if incoming > 0 && (count > JOB_LIMIT || bytes > WATERMARK) {
            return Err(fault(format!(
                "本批新增 {incoming} 条任务，存储空间不足，请等待队列完成或减小批次"
            )));
        }
        Ok(removed)
    }
}
