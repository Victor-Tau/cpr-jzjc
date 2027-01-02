//! Serialize queue mutations across host processes sharing an instance.
//! Keep local config/cancel calls concurrent with a running probe. Each
//! borrower extends the lease past its own RPC budget before doing any work.
use crate::host::{fault, now, state_get, state_put};
use gateway_plugin_sdk::{PluginFault, client::HostClient};
use serde_json::json;
use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::Mutex;

const KEY: &str = "queue-writer-v1";

#[derive(Default)]
struct Lease {
    holders: Weak<()>,
    version: Option<u64>,
}

#[derive(Default)]
pub struct Writer(Mutex<Lease>);

pub struct View {
    pub local: bool,
    pub busy: bool,
    pub version: Option<u64>,
}

impl Writer {
    pub async fn claim(
        &self,
        host: &HostClient,
        reload: &AtomicBool,
    ) -> Result<Arc<()>, PluginFault> {
        self.try_claim(host, reload)
            .await?
            .ok_or_else(|| fault("其他进程正在处理此队列，本次未提交"))
    }

    pub async fn try_claim(
        &self,
        host: &HostClient,
        reload: &AtomicBool,
    ) -> Result<Option<Arc<()>>, PluginFault> {
        let mut lease = self.0.lock().await;
        let row = state_get(host, "control", KEY).await?;
        let version = row.as_ref().map(|r| r.version);
        let deadline = row
            .as_ref()
            .map_or(Some(0), |r| r.value["until"].as_u64())
            .ok_or_else(|| fault("队列占用记录无效"))?;
        let local = lease.holders.upgrade();
        if (local.is_some() || deadline > now()) && version != lease.version {
            return Ok(None);
        }
        let budget = host
            .remaining_budget()
            .ok_or_else(|| fault("调用预算不可用"))?;
        let until = deadline.max(now() + budget.as_millis() as u64 + 30_000);
        let token = local.unwrap_or_default();
        let next = state_put(host, "control", KEY, &json!({"until":until}), version).await?;
        if version != lease.version {
            reload.store(true, Ordering::SeqCst);
        }
        *lease = Lease {
            holders: Arc::downgrade(&token),
            version: Some(next),
        };
        Ok(Some(token))
    }

    pub async fn release<T>(
        &self,
        host: &HostClient,
        token: Arc<()>,
        result: Result<T, PluginFault>,
    ) -> Result<T, PluginFault> {
        let mut lease = self.0.lock().await;
        drop(token);
        if lease.holders.strong_count() == 0 {
            let released =
                state_put(host, "control", KEY, &json!({"until":0}), lease.version).await;
            match released {
                Ok(v) => {
                    lease.version = Some(v);
                }
                Err(_) if result.is_ok() => {
                    return Err(fault("队列释放未确认，请核对原任务，勿重复提交"));
                }
                Err(_) => {}
            }
        }
        result
    }

    // A foreign writer may change jobs without changing control/main.
    pub async fn view(&self, host: &HostClient) -> Result<View, PluginFault> {
        let lease = self.0.lock().await;
        let row = state_get(host, "control", KEY).await?;
        let version = row.as_ref().map(|r| r.version);
        let local = version.is_some() && version == lease.version;
        let busy = row.is_some_and(|r| r.value["until"].as_u64().is_some_and(|v| v > now()));
        Ok(View {
            local,
            busy,
            version,
        })
    }
}
