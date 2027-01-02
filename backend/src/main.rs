mod accounts;
mod banks;
mod dispatch;
mod domain;
mod engine;
mod host;
mod lmfpd;
mod management;
mod manager;
mod passive;
mod progress;
mod writer;
use gateway_plugin_sdk::{
    CallBudgets, Manifest, PluginFault, Stage,
    call::management::*,
    client::{
        Empty, HostClient, PluginBuilder, PluginSession, SessionConfig, TypedCall, TypedReply,
        methods,
    },
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tokio::sync::Mutex;

/// Marks persisted state as authoritative when the host cancels a maintenance
/// callback before the tick future can run its own error handling.
struct ReloadOnCancel {
    flag: Arc<AtomicBool>,
    armed: bool,
}
impl Drop for ReloadOnCancel {
    fn drop(&mut self) {
        if self.armed {
            self.flag.store(true, Ordering::SeqCst);
        }
    }
}

fn cancel_source(body: &Value) -> Result<Option<&str>, PluginFault> {
    match body.get("source").filter(|value| !value.is_null()) {
        None => Ok(None),
        Some(value) => match value.as_str() {
            Some(source @ ("manual" | "schedule" | "error_code" | "passive")) => Ok(Some(source)),
            _ => Err(host::fault(
                "检测来源必须为 manual、schedule、error_code 或 passive",
            )),
        },
    }
}

fn registration() -> ManagementRegistration {
    let routes = [
        ("GET", "api/bootstrap"),
        ("GET", "api/passive"),
        ("POST", "api/passive/reset"),
        ("GET", "api/accounts"),
        ("GET", "api/models"),
        ("GET", "api/jobs"),
        ("GET", "api/progress"),
        ("GET", "api/report"),
        ("POST", "api/config"),
        ("POST", "api/config/preview"),
        ("POST", "api/schedules/run"),
        ("POST", "api/banks/downgrade"),
        ("POST", "api/submit"),
        ("POST", "api/dispatch"),
        ("POST", "api/cancel"),
        ("POST", "api/delete"),
        ("POST", "api/retry-disable"),
        ("POST", "api/retry-group"),
        ("POST", "api/move-normal"),
        ("POST", "api/move-original"),
        ("POST", "api/move-degraded"),
        ("POST", "api/banks/check"),
        ("POST", "api/banks/apply"),
        ("POST", "api/banks/rollback"),
        ("POST", "api/banks/builtin"),
    ]
    .into_iter()
    .map(|(m, p)| ManagementRoute {
        method: m.into(),
        path: p.into(),
        request_content_types: if m == "GET" {
            vec![]
        } else {
            vec!["application/json".into()]
        },
        response_content_types: vec!["application/json".into()],
    })
    .collect();
    ManagementRegistration {
        routes,
        resources: ["web/index.html", "web/app.js", "web/app.css"]
            .into_iter()
            .map(|p| ManagementResource {
                path: p.into(),
                public: false,
            })
            .collect(),
        pages: vec![ManagementPage {
            id: "modeltrace-health".into(),
            title: "账号降智检测".into(),
            description: Some(concat!("v", env!("CARGO_PKG_VERSION"), " · Powered by Tau").into()),
            entry: "web/index.html".into(),
            icon: None,
        }],
        callbacks: vec![],
    }
}

// Always acquire the queue before state when both are needed. The single
// queue owner can release state during model I/O without admitting a second
// dispatcher, maintenance pass or job mutation.
struct Runtime {
    directory: accounts::Directory,
    queue: Mutex<()>,
    state: Mutex<manager::Manager>,
    reader: Mutex<manager::Manager>,
    writer: writer::Writer,
}

fn query(request: &ManagementRequest, key: &str) -> String {
    url::form_urlencoded::parse(request.query.as_bytes())
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}

async fn handle(
    runtime: &Runtime,
    call: TypedCall<ManagementRequest>,
    busy_on_arrival: &std::collections::BTreeSet<String>,
) -> Result<Value, PluginFault> {
    let h = &call.host;
    let route = (call.request.method.as_str(), call.request.path.as_str());
    if route == ("GET", "api/accounts") && !query(&call.request, "limit").is_empty() {
        let param = |key| query(&call.request, key);
        return runtime
            .directory
            .page(
                h,
                param("sync"),
                param("offset").parse().unwrap_or(usize::MAX),
                param("limit").parse().unwrap_or(0),
                param("refresh") == "1",
            )
            .await;
    }
    if matches!(route, ("GET", "api/accounts" | "api/passive")) {
        let monitor = {
            let monitor = runtime.state.lock().await.passive.clone();
            monitor.warm(h).await?;
            monitor
        };
        if route.1 == "api/passive" {
            if query(&call.request, "pageOffset").is_empty() {
                monitor.refresh_scope(h).await;
            }
            return Ok(monitor.status());
        }
        let offset = query(&call.request, "offset").parse::<usize>().unwrap_or(0);
        let rows = monitor.accounts(h).await?;
        let end = offset.saturating_add(500).min(rows.len());
        if offset > rows.len() {
            return Err(host::fault("账户分页位置无效，请刷新"));
        }
        let accounts = manager::Manager::account_page(h, &rows[offset..end]).await?;
        return Ok(
            json!({"accounts":accounts,"nextOffset":if end<rows.len(){Some(end)}else{None}}),
        );
    }
    if route == ("GET", "api/bootstrap") {
        let keys = host::keys(h).await?;
        let groups = host::groups(h).await?;
        let snapshot = |m: &manager::Manager| {
            json!({
                "config": m.control.config,
                "configRevision": m.control.config_revision,
                "banks": m.bank_status(),
                "keys": keys,
                "groups": groups,
                "jobs": m.summaries(),
                "scheduleStates": m.control.schedule_states,
                "nextDue": m.control.next_due,
                "scheduleError": m.control.schedule_error,
                "lastScheduleAt": m.control.last_schedule_at,
                "errorTrigger": m.trigger_status(),
            })
        };
        let mut reader = runtime.reader.lock().await;
        let view = runtime.writer.view(h).await?;
        reader.observe(h, view.version).await?;
        // A journal or a missing row may belong to a live writer. Only
        // recover under both locks and a lease, re-reading durable state.
        if reader.needs_repair()
            && !view.busy
            && let Ok(_owner) = runtime.queue.try_lock()
            && let Ok(mut state) = runtime.state.try_lock()
            && let Some(token) = runtime.writer.try_claim(h, &state.reload_flag()).await?
        {
            let mut guard = ReloadOnCancel {
                flag: state.reload_flag(),
                armed: true,
            };
            state.loaded = false;
            let result = state.load(h).await.map(|()| snapshot(&state));
            let result = runtime.writer.release(h, token, result).await;
            guard.armed = result.is_err();
            return result;
        }
        return Ok(snapshot(&reader));
    }

    if route == ("GET", "api/models") {
        let models = h
            .models()
            .list(gateway_plugin_sdk::call::host::ModelListRequest {
                client_key_id: query(&call.request, "keyId"),
                protocol: "openai".into(),
                client_version: concat!("modeltrace-health/", env!("CARGO_PKG_VERSION")).into(),
            })
            .await?;
        return Ok(json!({"models": models.models}));
    }

    let body: Value = if call.payload.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&call.payload).map_err(|_| host::fault("请求JSON格式无效"))?
    };
    let settings = matches!(route, ("POST", "api/config" | "api/config/preview"));
    let _queue = if settings {
        None
    } else {
        Some(runtime.queue.lock().await)
    };
    let mut m = runtime.state.lock().await;
    m.load(h).await?;
    if route == ("POST", "api/config") {
        let cfg = serde_json::from_value(body["config"].clone())
            .map_err(|_| host::fault("配置字段格式无效"))?;
        let revision = body["revision"]
            .as_u64()
            .ok_or_else(|| host::fault("缺少配置版本"))?;
        return manager::Manager::set_config(m, h, cfg, revision).await;
    }
    let mut guard = ReloadOnCancel {
        flag: m.reload_flag(),
        armed: true,
    };
    let result = handle_locked(&mut m, call, body, busy_on_arrival).await;
    guard.armed = false;
    if result.is_err() && !settings {
        m.loaded = false;
    }
    result
}

async fn handle_locked(
    m: &mut manager::Manager,
    call: TypedCall<ManagementRequest>,
    body: Value,
    busy_on_arrival: &std::collections::BTreeSet<String>,
) -> Result<Value, PluginFault> {
    let h = &call.host;
    match (call.request.method.as_str(), call.request.path.as_str()) {
        ("POST", "api/passive/reset") => {
            let account = body["accountId"]
                .as_str()
                .ok_or_else(|| host::fault("缺少账户 ID"))?;
            let request = body["requestId"]
                .as_str()
                .ok_or_else(|| host::fault("缺少观测 ID"))?;
            m.passive.reset(h, account, request).await?;
            Ok(json!({"ok":true}))
        }
        ("GET", "api/progress") => m
            .progress
            .read(
                Some(query(&call.request, "since").as_str()),
                true,
                query(&call.request, "delta") == "1",
            )
            .ok_or_else(|| host::fault("进度尚未准备")),
        ("GET", "api/jobs") => Ok(
            json!({"jobs":m.summaries(),"banks":m.bank_status(),"scheduleStates":m.control.schedule_states,"nextDue":m.control.next_due,"scheduleError":m.control.schedule_error,"errorTrigger":m.trigger_status()}),
        ),
        ("GET", "api/report") => {
            let id = query(&call.request, "id");
            let j = &m
                .jobs
                .iter()
                .find(|(j, _)| j.id == id)
                .ok_or_else(|| host::fault("报告不存在"))?
                .0;
            let mut value = serde_json::to_value(j).unwrap();
            value.as_object_mut().unwrap().remove("samples");
            value.as_object_mut().unwrap().remove("challenges");
            value.as_object_mut().unwrap().remove("pendingOutcome");
            Ok(value)
        }
        ("POST", "api/config/preview") => {
            let mut config = body["config"].clone();
            domain::Config::strip_legacy_mode(&mut config);
            let had_settings = config.get("passive").is_some();
            let mut cfg: domain::Config =
                serde_json::from_value(config).map_err(|_| host::fault("配置字段格式无效"))?;
            cfg.migrate_passive(had_settings);
            cfg.migrate_schedule();
            cfg.normalize_normal_groups();
            cfg.validate(
                &m.active_bank()
                    .models
                    .iter()
                    .map(|model| model.id.clone())
                    .collect::<Vec<_>>(),
            )
            .map_err(host::fault)?;
            Ok(json!({"config":cfg}))
        }
        ("POST", "api/schedules/run") => {
            if body["revision"].as_u64() != Some(m.control.config_revision) {
                return Err(host::fault("计划已更新，请刷新后重试"));
            }
            m.run_now(
                h,
                body["id"].as_str().unwrap_or_default(),
                body["requestId"].as_str().unwrap_or_default(),
                busy_on_arrival,
            )
            .await
        }
        ("POST", "api/banks/downgrade") => {
            if body["confirm"].as_str() != Some("2.2.1")
                || body["revision"].as_u64() != Some(m.control.config_revision)
            {
                return Err(host::fault("请确认已备份并刷新配置"));
            }
            m.prepare_downgrade(h).await?;
            Ok(m.bank_status())
        }
        ("POST", "api/submit") => {
            let ids: Vec<String> = serde_json::from_value(body["accountIds"].clone())
                .map_err(|_| host::fault("账户列表格式错误"))?;
            let id = body["requestId"]
                .as_str()
                .ok_or_else(|| host::fault("缺少提交ID"))?;
            Ok(json!({"submitted":m.submit(h,ids,id,busy_on_arrival).await?}))
        }
        ("POST", "api/cancel") => {
            m.cancel(h, body["id"].as_str(), cancel_source(&body)?)
                .await?;
            Ok(json!({"ok":true}))
        }
        ("POST", "api/delete") => {
            if body.get("ids").is_some_and(|ids| !ids.is_null()) {
                let ids: Vec<String> = serde_json::from_value(body["ids"].clone())
                    .map_err(|_| host::fault("任务ID列表格式错误"))?;
                Ok(m.delete_jobs(h, &ids).await?)
            } else {
                m.delete_job(
                    h,
                    body["id"]
                        .as_str()
                        .ok_or_else(|| host::fault("缺少任务ID"))?,
                )
                .await?;
                Ok(json!({"ok":true,"deleted":1,"skipped":0}))
            }
        }
        ("POST", "api/retry-disable") => {
            let id = body["id"].as_str().unwrap_or("");
            let i = m
                .jobs
                .iter()
                .position(|(j, _)| j.id == id && j.disable_state == "failed")
                .ok_or_else(|| host::fault("没有可重试的停用操作"))?;
            m.disable(h, i).await?;
            Ok(json!({"ok":true}))
        }
        ("POST", "api/retry-group") => {
            let id = body["id"].as_str().unwrap_or("");
            let i = m
                .jobs
                .iter()
                .position(|(j, _)| j.id == id && j.group_state == "failed")
                .ok_or_else(|| host::fault("没有可重试的移组操作"))?;
            m.move_group(h, i).await?;
            Ok(json!({"ok":true}))
        }
        ("POST", path @ ("api/move-normal" | "api/move-degraded" | "api/move-original")) => {
            let destination = match path {
                "api/move-original" => manager::Destination::Original,
                "api/move-degraded" => manager::Destination::Degraded,
                _ => manager::Destination::Normal,
            };
            if let Some(ids) = body.get("accountIds") {
                if body.get("accountId").is_some() {
                    return Err(host::fault("请仅提交一个账户列表"));
                }
                let ids: Vec<String> = serde_json::from_value(ids.clone())
                    .map_err(|_| host::fault("账户列表格式错误"))?;
                let targets: Vec<String> = match body.get("targetGroupIds") {
                    Some(value) => serde_json::from_value(value.clone())
                        .map_err(|_| host::fault("目标分组格式错误"))?,
                    None => vec![
                        body["targetGroupId"]
                            .as_str()
                            .ok_or_else(|| host::fault("缺少目标分组"))?
                            .to_owned(),
                    ],
                };
                let moved = m.move_accounts(h, &ids, destination, &targets).await?;
                return Ok(json!({"movedIds":moved}));
            }
            let id = body["accountId"].as_str().unwrap_or("");
            if id.is_empty() || id.len() > 128 {
                return Err(host::fault("账户ID无效"));
            }
            let moved = m.move_account_group(h, id, destination).await?;
            Ok(json!({"moved":moved}))
        }
        ("POST", "api/banks/check") => {
            m.check_update(h).await?;
            Ok(m.bank_status())
        }
        ("POST", "api/banks/apply") => {
            m.apply_update(h).await?;
            Ok(m.bank_status())
        }
        ("POST", "api/banks/rollback") => {
            m.switch_bank(h, false).await?;
            Ok(m.bank_status())
        }
        ("POST", "api/banks/builtin") => {
            m.switch_bank(h, true).await?;
            Ok(m.bank_status())
        }
        _ => Err(host::fault("管理接口不存在")),
    }
}
/// All model calls stay inside the owning RPC. New submissions are durable
/// before the UI requests dispatch. Overlapping callers share one queue.
async fn run_queue(
    manager: &Runtime,
    host: &HostClient,
    instance_id: &str,
    maintenance: bool,
) -> Result<(), PluginFault> {
    let remaining = || {
        host.remaining_budget()
            .ok_or_else(|| host::fault("调用预算不可用"))
    };
    let window = remaining()?;
    let mut first = true;
    loop {
        let (owner, mut m) = if maintenance {
            // Queue behind brief management calls instead of silently losing
            // an entire maintenance interval. A fault asks CPR to retry.
            let wait = remaining()?.saturating_sub(Duration::from_secs(6));
            tokio::time::timeout(wait, async {
                let owner = manager.queue.lock().await;
                (owner, manager.state.lock().await)
            })
            .await
            .map_err(|_| host::fault("队列仍在处理其他请求，请稍后重试"))?
        } else {
            let Ok(owner) = manager.queue.try_lock() else {
                return Ok(());
            };
            (owner, manager.state.lock().await)
        };
        let budget = remaining()?;
        if budget < Duration::from_secs(6) {
            return Ok(());
        }
        let mut guard = ReloadOnCancel {
            flag: m.reload_flag(),
            armed: true,
        };
        m.instance_id = instance_id.to_owned();
        let progress = m.progress.clone();
        let token = manager.writer.claim(host, &guard.flag).await?;
        let result = async {
            manager::Manager::tick(m, host, remaining()?, window, maintenance && first).await
        }
        .await;
        let result = manager.writer.release(host, token, result).await;
        // An error or cancellation must recover from durable state on the next call.
        guard.armed = result.is_err();
        let Some(delay) = result? else { return Ok(()) };
        first = false;
        drop(owner);
        if delay.is_zero() {
            tokio::task::yield_now().await;
        } else {
            progress.wait_for_queue_change(delay).await;
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut session = PluginSession::accept(
        tokio::io::stdin(),
        tokio::io::stdout(),
        SessionConfig::default(),
    )
    .await?;
    let manifest = Manifest::from_author_slice(include_bytes!("../../plugin.json"))?;
    if session.handshake().plugin_id != manifest.plugin_id()?
        || session.handshake().contributes != manifest.contributes
    {
        return Err("插件握手身份不匹配".into());
    }
    // 默认模型请求需要完整的 120 秒，另留准备、并行结果保存和评分时间。
    // CPR 的管理页面在 180 秒超时，给响应传输留出余量。
    session.set_call_budgets(CallBudgets::from([
        (Stage::Maintenance, 180_000),
        (Stage::Management, 170_000),
    ]))?;
    let progress = Arc::new(progress::Progress::new());
    let manager = manager::Manager::new(progress.clone());
    let passive = manager.passive.clone();
    let completion = passive.clone();
    let management_reload = manager.reload_flag();
    let manager = Arc::new(Runtime {
        directory: Default::default(),
        queue: Mutex::new(()),
        state: Mutex::new(manager),
        reader: Mutex::new(manager::Manager::new(Arc::new(progress::Progress::new()))),
        writer: writer::Writer::default(),
    });
    let background = manager.clone();
    let shutdown = manager.clone();
    let plugin = PluginBuilder::from_json(include_bytes!("../../plugin.json"))?
        .management(registration(), move |call| {
            let manager = manager.clone();
            let progress = progress.clone();
            let reload_signal = management_reload.clone();
            async move {
                let method = call.request.method.clone();
                let request_query = call.request.query.clone();
                let path = call.request.path.as_str();
                let host = call.host.clone();
                if method == "GET" && matches!(path, "api/progress" | "api/jobs" | "api/report") {
                    let result = async {
                        let view = manager.writer.view(&host).await?;
                        let (snapshot, ready) = if view.local
                            && !reload_signal.load(Ordering::SeqCst)
                            && progress.ready()
                        {
                            (
                                progress.clone(),
                                manager.queue.try_lock().is_ok_and(|_owner| {
                                    manager.state.try_lock().is_ok_and(|m| m.has_due_jobs())
                                }),
                            )
                        } else {
                            let mut m = manager.reader.lock().await;
                            m.observe(&host, view.version).await?;
                            (m.progress.clone(), m.has_due_jobs())
                        };
                        let mut value = match path {
                            "api/jobs" => snapshot.read(None, false, false),
                            "api/report" => snapshot.report(&query(&call.request, "id")),
                            _ => snapshot.read(
                                Some(&query(&call.request, "since")),
                                true,
                                query(&call.request, "delta") == "1",
                            ),
                        }
                        .ok_or_else(|| host::fault("报告不存在"))?;
                        if path == "api/progress" {
                            value["dispatchReady"] = json!(ready && !view.busy);
                        }
                        Ok(value)
                    }
                    .await;
                    return management::reply(result, &method, &request_query);
                }
                // The lease callbacks can outlast the probe that was running
                // when the user clicked. Take the snapshot before any await.
                let mut busy_on_arrival = if matches!(path, "api/submit" | "api/schedules/run") {
                    progress.busy_accounts()
                } else {
                    Default::default()
                };
                let lease = if method == "POST" && path != "api/dispatch" {
                    match manager.writer.claim(&host, &reload_signal).await {
                        Ok(token) => Some(token),
                        Err(e) => return management::reply(Err(e), &method, &request_query),
                    }
                } else {
                    None
                };
                let result = async {
                    if lease.is_some() && reload_signal.load(Ordering::SeqCst) {
                        // A peer may have completed jobs since our last local snapshot.
                        busy_on_arrival.clear();
                        manager.state.lock().await.load(&host).await?;
                    }
                    if method == "POST" && call.request.path == "api/dispatch" {
                        run_queue(&manager, &call.host, &call.context.instance_id, false)
                            .await
                            .map(|()| json!({"ok":true}))
                    } else if call.request.method == "POST" && call.request.path == "api/cancel" {
                        match serde_json::from_slice::<Value>(&call.payload) {
                            Ok(body) => match cancel_source(&body).and_then(|source| {
                                progress.cancel(body["id"].as_str(), source)?;
                                Ok(source)
                            }) {
                                Ok(source) => {
                                    if let Ok(_owner) = manager.queue.try_lock()
                                        && let Ok(mut m) = manager.state.try_lock()
                                    {
                                        let mut guard = ReloadOnCancel {
                                            flag: reload_signal.clone(),
                                            armed: true,
                                        };
                                        let result = m
                                            .cancel(&call.host, body["id"].as_str(), source)
                                            .await
                                            .map(|()| json!({"ok":true}));
                                        guard.armed = false;
                                        if result.is_err() {
                                            m.loaded = false;
                                        }
                                        result
                                    } else {
                                        Ok(json!({"ok":true}))
                                    }
                                }
                                Err(error) => Err(error),
                            },
                            Err(_) => Err(host::fault("请求JSON格式无效")),
                        }
                    } else {
                        handle(&manager, call, &busy_on_arrival).await
                    }
                }
                .await;
                let result = match lease {
                    Some(token) => manager.writer.release(&host, token, result).await,
                    None => result,
                };
                management::reply(result, &method, &request_query)
            }
        })?
        .middleware(move |call: gateway_plugin_sdk::client::RequestCall| {
            passive.clone().inspect(call)
        })?
        // Keep existing CPR scheduler bindings valid on upgrade. Passive
        // observations can only enqueue tests, never exclude candidates.
        .on(methods::SCHEDULE_ACCOUNT, |_| async {
            Ok(TypedReply::new(
                gateway_plugin_sdk::call::policy::AccountScheduleDecision::Delegate {
                    rules: vec![],
                },
            ))
        })?
        .on(methods::OBSERVE, move |call| {
            use gateway_plugin_sdk::call::observation::Event;
            // Older CPR instances may still deliver standalone WebSocket frames.
            if let Event::RequestCompleted(event) = call.request {
                completion.complete(&event);
            }
            async { Ok(TypedReply::new(Empty {})) }
        })?
        .on(methods::RECONCILE, move |call| {
            let manager = background.clone();
            async move {
                run_queue(&manager, &call.host, &call.context.instance_id, true).await?;
                Ok(TypedReply::new(Empty {}))
            }
        })?
        .build()?;
    let result = session.run(plugin).await;
    shutdown
        .state
        .lock()
        .await
        .engine
        .cleanup()
        .map_err(|e| std::io::Error::other(e.message))?;
    result?;
    Ok(())
}
