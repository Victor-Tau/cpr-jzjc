//! Group memberships outlive the job that first isolated the account.
use super::*;

// Share the existing control namespace, reserving a full record for control/main.
// A batch reads and writes at most eight records per phase, not one per account.
const SHARDS: usize = 8;
fn shard(id: &str) -> usize {
    usize::from(u8::from_str_radix(&banks::hash(id.as_bytes())[..2], 16).unwrap()) % SHARDS
}

#[derive(Serialize, Deserialize)]
struct Origin {
    groups: Vec<String>,
    at: String,
    // Until CPR acknowledges a move between isolation groups either location
    // is possible. Preserve the first snapshot even if that RPC is cancelled.
    #[serde(skip_serializing_if = "Option::is_none")]
    previous: Option<String>,
}

#[derive(Default)]
struct Bucket {
    entries: BTreeMap<String, Origin>,
    version: Option<u64>,
    dirty: bool,
}

pub(super) struct Origins([Bucket; SHARDS]);

impl Origins {
    pub async fn load<'a>(
        host: &HostClient,
        ids: impl Iterator<Item = &'a str>,
    ) -> Result<Self, PluginFault> {
        let mut store = Self(Default::default());
        for index in ids.map(shard).collect::<BTreeSet<_>>() {
            if let Some(record) =
                host::state_get(host, "control", &format!("origins-{index}")).await?
            {
                let bucket = &mut store.0[index];
                bucket.entries = serde_json::from_value(record.value)
                    .map_err(|_| fault("原分组记录格式错误"))?;
                bucket.version = Some(record.version);
            }
        }
        Ok(store)
    }

    pub async fn save(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        for (index, bucket) in self.0.iter_mut().enumerate().filter(|(_, b)| b.dirty) {
            if serde_json::to_vec(&bucket.entries).unwrap().len() > 96_000 {
                return Err(fault("原分组记录已满，已停止移组，请先移回已隔离的账户"));
            }
            bucket.version = Some(
                host::state_put(
                    host,
                    "control",
                    &format!("origins-{index}"),
                    &bucket.entries,
                    bucket.version,
                )
                .await?,
            );
            bucket.dirty = false;
        }
        Ok(())
    }

    pub fn get(&self, id: &str, current: &[String]) -> Option<&[String]> {
        let [group] = current else { return None };
        let entry = self.0[shard(id)].entries.get(id)?;
        (entry.at == *group || entry.previous.as_ref() == Some(group)).then_some(&entry.groups)
    }

    pub fn capture(
        &mut self,
        id: &str,
        current: Vec<String>,
        target: &str,
        config: &DetectionConfig,
    ) {
        let isolated = current == [config.pending_group_id.as_str()]
            || current == [config.target_group_id.as_str()];
        let (groups, previous) = match self.get(id, &current) {
            Some(original) => (original.to_vec(), Some(current[0].clone())),
            // A legacy account moving between isolation groups has no known
            // origin. Don't turn either location (or a stale entry) into one.
            None if isolated => {
                self.finish(id, true);
                return;
            }
            None => (current, None),
        };
        let bucket = &mut self.0[shard(id)];
        bucket.entries.insert(
            id.to_owned(),
            Origin {
                groups,
                at: target.to_owned(),
                previous,
            },
        );
        bucket.dirty = true;
    }

    pub fn finish(&mut self, id: &str, returning: bool) {
        let bucket = &mut self.0[shard(id)];
        if returning {
            bucket.dirty |= bucket.entries.remove(id).is_some();
        } else if let Some(entry) = bucket.entries.get_mut(id) {
            bucket.dirty |= entry.previous.take().is_some();
        }
    }
}
