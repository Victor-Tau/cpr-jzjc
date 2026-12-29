//! Display-only account snapshots. Detection, passive scope and group writes
//! always read live host data, even when the UI has a recent snapshot.
use crate::{
    host::{self, fault},
    manager::Manager,
};
use gateway_plugin_sdk::{PluginFault, client::HostClient};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::Mutex};

#[derive(Default)]
pub struct Directory(Mutex<Cache>);

#[derive(Default)]
struct Cache {
    complete: Option<(u64, Vec<Value>)>,
    pending: Option<(String, Vec<Value>)>,
}

impl Directory {
    pub async fn page(
        &self,
        host: &HostClient,
        sync: String,
        offset: usize,
        size: usize,
        refresh: bool,
    ) -> Result<Value, PluginFault> {
        if !matches!(size, 10 | 50)
            || offset >= 100_000
            || !offset.is_multiple_of(size)
            || sync.is_empty()
            || sync.len() > 80
        {
            return Err(fault("账户分页参数无效，请刷新"));
        }
        if offset == 0 {
            let mut cache = self.0.lock().unwrap();
            if !refresh
                && let Some((at, rows)) = &cache.complete
                && host::now().saturating_sub(*at) < 30_000
            {
                return Ok(json!({"accounts":rows,"nextOffset":null,"syncedAt":at,"cached":true}));
            }
            cache.pending = Some((sync.clone(), Vec::new()));
        }
        let page = offset / size + 1;
        let (accounts, last) = host::account_page(host, page, size)
            .await
            .map_err(|mut e| {
                e.message = format!("{}（第 {page} 页，每页 {size} 条）", e.message);
                e
            })?;
        let rows = Manager::account_page(host, &accounts).await?;
        let end = offset + rows.len();
        if end > 100_000 || (!last && end >= 100_000) {
            return Err(fault("账户数量超过100000"));
        }
        let mut reply = json!({"accounts":rows,"nextOffset":(!last).then_some(end)});
        let mut cache = self.0.lock().unwrap();
        // Concurrent tabs may finish independently. Only a complete, contiguous
        // sync can replace the last good snapshot.
        if let Some((token, pending)) = &mut cache.pending
            && *token == sync
            && pending.len() == offset
        {
            pending.extend(rows);
            if last {
                let mut ids = HashSet::new();
                if !pending.iter().all(|a| ids.insert(a["id"].as_str())) {
                    cache.pending = None;
                    return Err(fault("账户列表发生变化，请刷新"));
                }
                let synced = host::now();
                reply["syncedAt"] = json!(synced);
                cache.complete = Some((synced, std::mem::take(pending)));
                cache.pending = None;
            }
        }
        Ok(reply)
    }
}
