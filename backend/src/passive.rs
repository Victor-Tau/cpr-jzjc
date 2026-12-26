//! Observe the attempt stream in place. Only the matching successful terminal
//! event commits an observation. A hit requests an active test, never a verdict.
use crate::host::{self, fault};
use gateway_plugin_sdk::{
    PluginFault,
    call::{
        middleware::{MiddlewareHeader, MiddlewareTransport},
        model::WirePayload,
        observation::{RequestCompleted, RequestOutcome},
    },
    client::{HostClient, MiddlewareResponse, RequestCall},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Safety {
    #[default]
    Off,
    Auto,
    Disabled,
    Missing,
    DisabledOrMissing,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rule {
    model: String,
    #[serde(default)]
    safety: Safety,
    http_top_p: Option<f64>,
    ws_top_p: Option<f64>,
}

// Compare borrowed slices on the request path, even with a long rule list.
fn model_id(model: &str) -> &str {
    let model = model.trim().split(':').next().unwrap_or_default();
    let model = match model.split_at_checked("openai/".len()) {
        Some((prefix, id)) if prefix.eq_ignore_ascii_case("openai/") => id,
        _ => model,
    };
    match model.split_at_checked(model.len().saturating_sub("-fast".len())) {
        Some((id, suffix)) if suffix.eq_ignore_ascii_case("-fast") => id,
        _ => model,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    pub enabled: bool,
    pub plans: Vec<String>,
    pub groups: Vec<String>,
    pub rules: Vec<Rule>,
}

impl Default for Settings {
    fn default() -> Self {
        Self::upgrade(false)
    }
}
impl Settings {
    pub fn filtered(&self) -> bool {
        self.enabled && (!self.plans.is_empty() || !self.groups.is_empty())
    }

    pub fn upgrade(top_p_only: bool) -> Self {
        let rules = [
            crate::domain::ASTRA_MODEL,
            "gpt-6.2-astra",
            "gpt-6.2-sol",
            "gpt-6.1-sol",
        ]
        .into_iter()
        .filter(|m| !top_p_only || m.ends_with("-astra"))
        .map(|model| {
            let target = model.ends_with("-astra").then_some(0.98);
            Rule {
                model: model.into(),
                safety: if top_p_only {
                    Safety::Off
                } else {
                    Safety::Auto
                },
                http_top_p: target,
                ws_top_p: target,
            }
        })
        .collect();
        Self {
            enabled: false,
            plans: vec![],
            groups: vec![],
            rules,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.rules.len() > 128 || (self.enabled && self.rules.is_empty()) {
            return Err("启用被动检测时至少配置一个模型，最多 128 个".into());
        }
        let mut seen = BTreeSet::new();
        for rule in &self.rules {
            let id = model_id(&rule.model);
            if id.is_empty()
                || bounded(&rule.model).is_none()
                || rule.model.contains(char::is_whitespace)
            {
                return Err("被动检测模型名须为 1–128 字节，不能含空白或控制字符".into());
            }
            if !seen.insert(id.to_ascii_lowercase()) {
                return Err(format!("被动检测模型重复，{}", rule.model));
            }
            if rule.safety == Safety::Off && rule.http_top_p.is_none() && rule.ws_top_p.is_none() {
                return Err(format!("请为 {} 设置至少一项检测内容", rule.model));
            }
            if [rule.http_top_p, rule.ws_top_p]
                .into_iter()
                .flatten()
                .any(|p| !(0.0..=1.0).contains(&p))
            {
                return Err("被动检测 top_p 须在 0–1 之间".into());
            }
        }
        Ok(())
    }
    fn rule(&self, model: &str) -> Option<&Rule> {
        let id = model_id(model);
        self.rules
            .iter()
            .find(|r| model_id(&r.model).eq_ignore_ascii_case(id))
    }
    fn evaluate(&self, model: &str, signals: &Signals) -> Option<(bool, &'static str)> {
        self.rule(model)?.evaluate(signals)
    }
}

impl Rule {
    fn evaluate(&self, s: &Signals) -> Option<(bool, &'static str)> {
        let target = if s.websocket {
            self.ws_top_p
        } else {
            self.http_top_p
        };
        let sample = s.top_p.filter(|_| !s.explicit);
        let hit = sample
            .zip(target)
            .is_some_and(|(v, t)| (v - t).abs() < 0.001);
        if !s.websocket && self.safety != Safety::Off {
            let missing = s.trusted_http && s.safety.is_none();
            if self.safety == Safety::Auto {
                if let Some(enabled) = s.safety {
                    return Some(if enabled {
                        (false, "Safety 已开启")
                    } else {
                        (true, "Safety 已关闭")
                    });
                }
                if missing {
                    // Preserve the default 1.0 conflict exception, even on Sol.
                    if !hit && sample.is_some_and(|v| (v - 1.0).abs() < 0.001) {
                        return None;
                    }
                    return Some((
                        true,
                        if hit {
                            "Safety 缺失且 top_p 命中"
                        } else {
                            "Safety 缺失"
                        },
                    ));
                }
            } else {
                if matches!(self.safety, Safety::Disabled | Safety::DisabledOrMissing)
                    && s.safety == Some(false)
                {
                    return Some((true, "Safety 已关闭"));
                }
                if matches!(self.safety, Safety::Missing | Safety::DisabledOrMissing) && missing {
                    return Some((true, "Safety 缺失"));
                }
                if !hit && (s.safety.is_some() || missing) {
                    return Some((false, "HTTP 条件未命中"));
                }
            }
        }
        sample.zip(target).map(|_| {
            if hit {
                (true, "top_p 命中")
            } else {
                (false, "top_p 未命中")
            }
        })
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Signals {
    websocket: bool,
    trusted_http: bool,
    safety: Option<bool>,
    faster_model: Option<String>,
    explicit: bool,
    top_p: Option<f64>,
    response_model: Option<String>,
}
fn bounded(s: &str) -> Option<String> {
    (!s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control)).then(|| s.to_owned())
}
fn ws_transport(v: &str) -> bool {
    let v = v.trim().to_ascii_lowercase();
    v.starts_with("ws") || v == "websocket"
}
impl Signals {
    fn headers(&mut self, transport: &str, headers: &[MiddlewareHeader]) {
        if self.websocket {
            return;
        }
        let get = |key: &str| {
            headers
                .iter()
                .find(|h| h.name.eq_ignore_ascii_case(key))
                .map(|h| std::str::from_utf8(&h.value).unwrap_or("").trim())
        };
        let primary = get("x-codex-transport");
        let declared = primary.or_else(|| get("x-codex-upstream-transport"));
        if ws_transport(transport)
            || declared.is_some_and(ws_transport)
            || get("sec-websocket-accept").is_some()
            || get("x-codex-websocket-max-message-bytes").is_some()
            || get("upgrade").is_some_and(|s| s.eq_ignore_ascii_case("websocket"))
            || (declared.is_none()
                && get("x-tap-turn-timing").is_some_and(|s| {
                    serde_json::from_str::<Value>(s)
                        .ok()
                        .is_some_and(|v| v["transport"].as_str().is_some_and(ws_transport))
                }))
        {
            self.websocket = true;
            self.safety = None;
            self.faster_model = None;
            self.trusted_http = false;
            return;
        }
        if let Some(s) = get("x-codex-safety-buffering-enabled") {
            self.safety = match s.to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" => Some(true),
                "0" | "false" | "no" => Some(false),
                _ => self.safety,
            };
        }
        if let Some(s) = get("x-codex-safety-buffering-faster-model") {
            self.faster_model = bounded(s);
        }
        self.trusted_http |= self.safety.is_some()
            || primary.is_some_and(|s| s.to_ascii_lowercase().starts_with("http"))
            || headers.iter().any(|h| {
                let k = h.name.to_ascii_lowercase();
                matches!(
                    k.as_str(),
                    "x-codex-safety-buffering-faster-model"
                        | "x-request-id"
                        | "request-id"
                        | "cf-ray"
                        | "openai-processing-ms"
                        | "openai-organization"
                        | "x-oai-request-id"
                        | "x-envoy-upstream-service-time"
                        | "x-codex-plan-type"
                        | "x-codex-turn-state"
                ) || ["x-codex-primary-", "x-codex-secondary-", "x-codex-credits-"]
                    .iter()
                    .any(|p| k.starts_with(p))
            });
    }
    fn observe(&mut self, v: &Value, event: Option<&str>) {
        if self.top_p.is_some() {
            return;
        }
        let kind = v.get("type").map(|s| s.as_str().unwrap_or("")).or(event);
        if !matches!(
            kind,
            None | Some(
                "response"
                    | "response.created"
                    | "response.in_progress"
                    | "response.completed"
                    | "response.done"
            )
        ) {
            return;
        }
        let response = match (kind, v.get("response")) {
            (_, Some(response)) => response,
            (None | Some("response"), None) => v,
            _ => return,
        };
        if let Some(p) = response["top_p"].as_f64().filter(|v| v.is_finite()) {
            self.top_p = Some(p);
            self.response_model = response["model"].as_str().and_then(bounded);
        }
    }
    fn bytes(&mut self, data: &[u8]) {
        if self.top_p.is_some() || !data.windows(5).any(|b| b == b"top_p") {
            return;
        }
        let Ok(raw) = std::str::from_utf8(data) else {
            return;
        };
        let raw = raw.trim();
        if raw.starts_with('{') {
            if let Ok(v) = serde_json::from_str(raw) {
                self.observe(&v, None);
            }
            return;
        }
        let event = raw
            .lines()
            .find_map(|l| l.strip_prefix("event:").map(str::trim));
        let json = raw
            .lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .collect::<Vec<_>>()
            .join("\n");
        if let Ok(v) = serde_json::from_str(&json) {
            self.observe(&v, event);
        }
    }
    fn wire(&mut self, payload: &WirePayload) {
        match payload {
            WirePayload::Json { data, event, .. } => self.observe(data, event.as_deref()),
            WirePayload::WebSocket { message, .. } => self.bytes(message),
            WirePayload::RawSse { frame } => self.bytes(frame),
            WirePayload::RawJson { body } | WirePayload::RawBody { body } => self.bytes(body),
        }
    }
}

// Deserialize only parameter presence. Never keep prompt, tools, or output text.
#[derive(Default, Deserialize)]
struct Params {
    #[serde(default, deserialize_with = "present")]
    top_p: bool,
}
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    serde::de::IgnoredAny::deserialize(d).map(|_| true)
}
#[derive(Deserialize)]
struct Input {
    #[serde(default, deserialize_with = "present")]
    top_p: bool,
    #[serde(default)]
    response: Option<Params>,
}
fn explicit(body: &[u8]) -> bool {
    serde_json::from_slice::<Input>(body)
        .map_or(true, |p| p.top_p || p.response.is_some_and(|r| r.top_p))
}

const PENDING_LIMIT: usize = 8192;
const BUCKET_SIZE: usize = 128;
const BUCKETS: usize = 64;

#[derive(Clone)]
struct Attempt {
    index: u32,
    account: String,
    model: String,
    signals: Signals,
    valid: bool,
    epoch: u64,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Slot {
    request_id: String,
    at: u64,
    model: String,
    signals: Signals,
    reason: String,
    // Old observations have no rule match and must never trigger a job.
    #[serde(default)]
    matched: Option<bool>,
    // Older slots may include standalone searches. Start their counts at zero.
    #[serde(default)]
    normal_count: u64,
    #[serde(default)]
    abnormal_count: u64,
}
#[derive(Default)]
struct Bucket {
    slots: BTreeMap<String, Slot>,
    version: Option<u64>,
    revision: u64,
    saved: u64,
}
#[derive(Default)]
struct State {
    settings: Option<Settings>,
    // Only keep matching IDs. A missing snapshot must never broaden a filter.
    eligible: Option<BTreeSet<String>>,
    scope_request: u64,
    epoch: u64,
    pending: BTreeMap<String, Attempt>,
    hits: BTreeMap<String, host::RequestLog>,
    buckets: Vec<Bucket>,
    dropped: u64,
}
impl State {
    fn in_scope(&self, id: &str) -> bool {
        !self.settings.as_ref().is_some_and(Settings::filtered)
            || self.eligible.as_ref().is_some_and(|ids| ids.contains(id))
    }
    fn record(&mut self, id: &str, request: &str, at: u64, model: String, signals: Signals) {
        let Some(settings) = self
            .settings
            .as_ref()
            .filter(|p| p.enabled && self.in_scope(id))
        else {
            return;
        };
        let Some((hit, reason)) = settings.evaluate(&model, &signals) else {
            return;
        };
        let index = self
            .buckets
            .iter()
            .position(|b| b.slots.contains_key(id))
            .or_else(|| {
                self.buckets
                    .iter()
                    .position(|b| b.slots.len() < BUCKET_SIZE)
            })
            .unwrap_or(self.buckets.len());
        if index == BUCKETS {
            self.dropped += 1;
            return;
        }
        if index == self.buckets.len() {
            self.buckets.push(Bucket::default());
        }
        let b = &mut self.buckets[index];
        let (normal_count, abnormal_count) = if let Some(prev) = b.slots.get_mut(id) {
            if prev.request_id == request {
                return;
            }
            let count = if hit {
                &mut prev.abnormal_count
            } else {
                &mut prev.normal_count
            };
            *count = count.saturating_add(1);
            // Count late completions without replacing newer data or scheduling a stale hit.
            if prev.at > at {
                b.revision += 1;
                return;
            }
            (prev.normal_count, prev.abnormal_count)
        } else {
            (u64::from(!hit), u64::from(hit))
        };
        if hit {
            let transport = if signals.websocket {
                "WebSocket"
            } else {
                "HTTP"
            };
            let top_p = if signals.explicit {
                "显式指定，已忽略".into()
            } else {
                signals.top_p.map_or("缺失".into(), |v| v.to_string())
            };
            let safety = signals.safety.map_or("无".into(), |v| v.to_string());
            let message = format!(
                "上游模型 {model} · {transport} · {reason} · top_p = {top_p} · Safety Buffering = {safety}"
            );
            self.hits.insert(
                id.into(),
                host::RequestLog {
                    key: format!("passive:{}", &crate::banks::hash(request.as_bytes())[..32]),
                    origin: host::TriggerOrigin::Passive(at),
                    request_id: Some(request.into()),
                    account_id: Some(id.into()),
                    account_name: None,
                    account_email: None,
                    codes: vec![crate::domain::TriggerCode::Upstream(format!(
                        "{transport} · {reason}"
                    ))],
                    plugin_instance: None,
                    message: Some(message),
                },
            );
        }
        let slot = Slot {
            request_id: request.into(),
            at,
            model,
            signals,
            reason: reason.into(),
            matched: Some(hit),
            normal_count,
            abnormal_count,
        };
        b.slots.insert(id.into(), slot);
        b.revision += 1;
    }
}

#[derive(Default)]
pub struct Monitor {
    state: Mutex<State>,
    loaded: tokio::sync::OnceCell<()>,
}

impl Monitor {
    // Only populated buckets plus one empty slot are read. No per-request IO
    // after initial hydration. Maintenance writes changed buckets using CAS.
    pub async fn load(&self, host: &HostClient) -> Result<(), PluginFault> {
        self.loaded
            .get_or_try_init(|| async {
                let mut buckets = Vec::new();
                for i in 0..BUCKETS {
                    let Some(row) = host::state_get(host, "passive", &format!("slots-{i}")).await?
                    else {
                        break;
                    };
                    buckets.push(Bucket {
                        slots: serde_json::from_value(row.value)
                            .map_err(|_| fault("被动检测状态格式错误"))?,
                        version: Some(row.version),
                        ..Default::default()
                    });
                }
                self.state.lock().unwrap().buckets = buckets;
                Ok::<_, PluginFault>(())
            })
            .await
            .map(|_| ())
    }
    pub async fn warm(&self, host: &HostClient) -> Result<(), PluginFault> {
        if self.state.lock().unwrap().settings.is_some() {
            return Ok(());
        }
        self.load(host).await?;
        let settings = if let Some(mut row) = host::state_get(host, "control", "main").await? {
            let v = &mut row.value["config"];
            let had_settings = v.get("passive").is_some();
            crate::domain::Config::strip_legacy_mode(v);
            let mut cfg: crate::domain::Config =
                serde_json::from_value(v.take()).map_err(|_| fault("被动检测配置格式错误"))?;
            cfg.migrate_passive(had_settings);
            cfg.passive_settings()
        } else {
            Settings::default()
        };
        self.state.lock().unwrap().settings.get_or_insert(settings);
        Ok(())
    }
    pub fn configure(&self, settings: Settings) {
        let mut s = self.state.lock().unwrap();
        if s.settings.as_ref() == Some(&settings) {
            return;
        }
        s.hits.clear();
        if s.settings.as_ref().is_none_or(|old| {
            old.enabled != settings.enabled
                || old.plans != settings.plans
                || old.groups != settings.groups
        }) {
            s.eligible = None;
        }
        s.settings = Some(settings);
        s.epoch += 1;
        s.pending.clear();
    }
    pub async fn refresh_scope(&self, host: &HostClient) {
        if self
            .state
            .lock()
            .unwrap()
            .settings
            .as_ref()
            .is_some_and(Settings::filtered)
        {
            let _ = self.accounts(host).await;
        }
    }

    // UI directory reads may overlap a scope refresh or settings change.
    // A late success or failure must not replace a newer eligibility decision.
    pub async fn accounts(
        &self,
        host: &HostClient,
    ) -> Result<Vec<crate::domain::Account>, PluginFault> {
        let (epoch, request, filter) = {
            let mut s = self.state.lock().unwrap();
            s.scope_request += 1;
            (
                s.epoch,
                s.scope_request,
                s.settings.as_ref().filter(|p| p.filtered()).cloned(),
            )
        };
        let rows = host::accounts(host).await;
        if let Some(p) = filter {
            let eligible = rows.as_ref().ok().map(|accounts| {
                accounts
                    .iter()
                    .filter(|a| a.enabled && a.supported && a.matches_scope(&p.plans, &p.groups))
                    .map(|a| a.id.clone())
                    .collect()
            });
            let mut s = self.state.lock().unwrap();
            if s.epoch == epoch && s.scope_request == request {
                s.eligible = eligible;
            }
        }
        rows
    }

    pub async fn flush(&self, host: &HostClient) -> Result<(), PluginFault> {
        let n = self.state.lock().unwrap().buckets.len();
        for i in 0..n {
            let (slots, version, revision) = {
                let s = self.state.lock().unwrap();
                let b = &s.buckets[i];
                if b.saved == b.revision {
                    continue;
                }
                (b.slots.clone(), b.version, b.revision)
            };
            let key = format!("slots-{i}");
            let result = host::state_put(host, "passive", &key, &slots, version).await;
            let version = match result {
                Ok(v) => v,
                Err(e) => {
                    // An interrupted callback may already have committed the write.
                    if let Some(saved) = host::state_get(host, "passive", &key).await?
                        && saved.value == json!(slots)
                    {
                        saved.version
                    } else {
                        return Err(e);
                    }
                }
            };
            let mut s = self.state.lock().unwrap();
            let b = &mut s.buckets[i];
            b.saved = revision;
            b.version = Some(version);
        }
        Ok(())
    }
    pub fn status(&self) -> Value {
        let s = self.state.lock().unwrap();
        let accounts = s
            .buckets
            .iter()
            .flat_map(|b| b.slots.iter())
            .map(|(id, v)| {
                let mut data = json!(v);
                data["accountId"] = json!(id);
                data["inScope"] = json!(s.in_scope(id));
                data
            })
            .collect::<Vec<_>>();
        let scope_pending =
            s.settings.as_ref().is_some_and(Settings::filtered) && s.eligible.is_none();
        json!({"accounts":accounts,"dropped":s.dropped,"scopePending":scope_pending})
    }
    pub fn candidates(&self) -> Vec<host::RequestLog> {
        self.state.lock().unwrap().hits.values().cloned().collect()
    }
    // New hits can arrive while the maintenance handler is awaiting CPR.
    pub fn acknowledge(&self, batch: &[host::RequestLog]) {
        let mut s = self.state.lock().unwrap();
        for record in batch {
            if let Some(id) = &record.account_id
                && s.hits.get(id).is_some_and(|v| v.key == record.key)
            {
                s.hits.remove(id);
            }
        }
    }
    // A newer observation received during the write wins.
    pub async fn reset(
        &self,
        host: &HostClient,
        id: &str,
        request: &str,
    ) -> Result<(), PluginFault> {
        let (i, mut slots, version, revision) = {
            let s = self.state.lock().unwrap();
            let (i, b) = s
                .buckets
                .iter()
                .enumerate()
                .find(|(_, b)| b.slots.get(id).is_some_and(|v| v.request_id == request))
                .ok_or_else(|| fault("被动观测已变化，请刷新后核对"))?;
            (i, b.slots.clone(), b.version, b.revision)
        };
        slots.remove(id);
        let version =
            host::state_put(host, "passive", &format!("slots-{i}"), &slots, version).await?;
        let mut s = self.state.lock().unwrap();
        let b = &mut s.buckets[i];
        b.version = Some(version);
        b.saved = revision;
        if b.slots.get(id).is_some_and(|v| v.request_id == request) {
            b.slots.remove(id);
            s.hits.remove(id);
            Ok(())
        } else {
            Err(fault("写入期间收到更新的观测，请刷新后核对"))
        }
    }
    pub async fn inspect(
        self: Arc<Self>,
        call: RequestCall,
    ) -> Result<MiddlewareResponse, PluginFault> {
        let head = &call.request.head;
        // Standalone search can carry a generation model and generic HTTP
        // headers without any generation-specific Safety or top_p signals.
        if head.provider.as_deref() != Some("openai") || head.operation != "generate" {
            return call.next.run(call.request).await;
        }
        let skip = head.transport == MiddlewareTransport::Internal
            || head
                .headers
                .iter()
                .chain(call.context.request.iter().flat_map(|r| r.headers.iter()))
                .any(|h| {
                    matches!(
                        h.name.to_ascii_lowercase().as_str(),
                        "session-id" | "session_id" | "x-session-id" | "x-http-session-id"
                    ) && h.value.starts_with(b"audio-probe-")
                })
            || call
                .context
                .request
                .as_ref()
                .is_some_and(|ctx| ctx.uri.split('?').next().unwrap_or("").contains("/admin/"));
        if skip || self.warm(&call.host).await.is_err() {
            return call.next.run(call.request).await;
        }
        // account_relation describes session affinity. Even after a switch,
        // attribute signals to the selected account and verify it in complete().
        let (Some(index), Some(account)) = (
            head.attempt_index,
            head.account_id.as_deref().and_then(bounded),
        ) else {
            return call.next.run(call.request).await;
        };
        let epoch = {
            let s = self.state.lock().unwrap();
            s.settings
                .as_ref()
                .filter(|p| p.enabled && s.in_scope(&account))
                .map(|_| s.epoch)
        };
        let Some(epoch) = epoch else {
            return call.next.run(call.request).await;
        };
        let explicit = head.body_omitted || explicit(&call.request.body);
        let request = head.request_id.clone();
        let model = head.model.clone();
        let mut response = call.next.run(call.request).await?;
        let meta = response.metadata.as_deref();
        let Some(model) = meta
            .and_then(|m| m.upstream_model.as_deref())
            .or(model.as_deref())
            .and_then(bounded)
        else {
            return Ok(response);
        };
        if !self
            .state
            .lock()
            .unwrap()
            .settings
            .as_ref()
            .is_some_and(|p| p.rule(&model).is_some())
            || !(200..300).contains(&response.status)
            || request.is_empty()
            || request.len() > 256
        {
            return Ok(response);
        }
        let mut signals = Signals {
            explicit,
            ..Default::default()
        };
        // CPR announces the preferred transport before the upstream attempt.
        // The response observation carries the actual one after HTTP fallback.
        let prefer_ws = meta.is_some_and(|m| ws_transport(&m.transport));
        let mut transport_observed = false;
        signals.headers("", &response.headers);
        let mut attempt = Attempt {
            account,
            index,
            model,
            signals,
            valid: true,
            epoch,
        };
        response.body = response.body.with_facts()?.inspect_frames(move |frame| {
            let event = frame.facts.as_deref();
            let facts = event.and_then(|e| e.host.as_deref());
            if let Some(obs) = facts.and_then(|h| h.observation.as_ref()) {
                transport_observed |= !obs.transport.is_empty();
                attempt.signals.headers(&obs.transport, &obs.client_headers);
                if obs
                    .status_code
                    .is_some_and(|code| !(200..300).contains(&code))
                {
                    attempt.valid = false;
                }
            }
            if attempt.signals.top_p.is_none() {
                if let Some(wire) = facts
                    .and_then(|h| h.middleware_origin_wire.as_ref())
                    .or_else(|| event.and_then(|e| e.wire.as_ref()))
                {
                    attempt.signals.wire(&wire.payload);
                } else {
                    attempt.signals.bytes(&frame.payload);
                }
            }
            if frame.terminal {
                if prefer_ws && !transport_observed {
                    attempt.signals.headers("websocket", &[]);
                }
                let mut s = self.state.lock().unwrap();
                if epoch != s.epoch {
                    return;
                }
                if s.pending.len() >= PENDING_LIMIT {
                    s.pending.pop_first();
                    s.dropped += 1;
                }
                s.pending.insert(request.clone(), attempt.clone());
            }
        })?;
        Ok(response)
    }
    pub fn complete(&self, event: &RequestCompleted) {
        let mut s = self.state.lock().unwrap();
        let Some(attempt) = s.pending.remove(&event.request_id) else {
            return;
        };
        if !attempt.valid
            || attempt.epoch != s.epoch
            || event.operation != "generate"
            || event.terminal.outcome != RequestOutcome::Succeeded
            || event
                .terminal
                .client_status_code
                .is_some_and(|v| !(200..300).contains(&v))
            || event.terminal.attempt_count != attempt.index
            || event.account_id.as_deref() != Some(&attempt.account)
            || event.provider.as_deref() != Some("openai")
        {
            return;
        }
        let Some(model) = bounded(event.upstream_model.as_deref().unwrap_or(&attempt.model)) else {
            return;
        };
        s.record(
            &attempt.account,
            &event.request_id,
            event.completed_at_ms,
            model,
            attempt.signals,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ASTRA: &str = "gpt-6.3-astra";
    const SOL: &str = "gpt-6.1-sol";
    fn header(name: &str, value: &str) -> MiddlewareHeader {
        MiddlewareHeader {
            name: name.into(),
            value: value.as_bytes().to_vec(),
        }
    }
    #[test]
    fn late_observation_counts_without_replacing_or_retriggering() {
        let mut state = State {
            settings: Some(Settings {
                enabled: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        for (request, at, enabled) in [("new", 2, true), ("new", 2, true), ("old", 1, false)] {
            state.record(
                "account",
                request,
                at,
                ASTRA.into(),
                Signals {
                    safety: Some(enabled),
                    ..Default::default()
                },
            );
        }
        let latest = &state.buckets[0].slots["account"];
        assert_eq!(latest.request_id, "new");
        assert_eq!((latest.normal_count, latest.abnormal_count), (1, 1));
        assert!(state.hits.is_empty());
    }
    #[test]
    fn model_rules_and_overrides() {
        let mut p = Settings::default();
        assert!(p.rule(" OPENAI/GPT-6.2-ASTRA-fast:alias ").is_some());
        assert!(p.rule("gpt-6.3-astra-mini").is_none());
        let mut s = Signals {
            top_p: Some(0.9501),
            safety: Some(true),
            ..Default::default()
        };
        p.rules.push(Rule {
            model: "custom".into(),
            safety: Safety::Disabled,
            http_top_p: Some(0.95),
            ws_top_p: Some(0.8),
        });
        assert!(p.evaluate("custom", &s).unwrap().0);
        s.websocket = true;
        assert!(!p.evaluate("custom", &s).unwrap().0);
        s.top_p = Some(0.8);
        assert!(p.evaluate("custom", &s).unwrap().0);
        s.explicit = true;
        assert!(p.evaluate("custom", &s).is_none());
        s.websocket = false;
        s.safety = Some(false);
        assert!(p.evaluate("custom", &s).unwrap().0);
        p.rules.last_mut().unwrap().safety = Safety::Missing;
        assert!(!p.evaluate("custom", &s).unwrap().0);
        s.safety = None;
        assert!(p.evaluate("custom", &s).is_none());
        s.trusted_http = true;
        assert!(p.evaluate("custom", &s).unwrap().0);
    }
    #[test]
    fn combined_matrix() {
        for model in [ASTRA, SOL] {
            for safety in [Some(true), Some(false), None] {
                for trusted_http in [true, false] {
                    for websocket in [true, false] {
                        for explicit in [true, false] {
                            for top_p in [Some(0.98), Some(1.0), Some(0.95), None] {
                                let s = Signals {
                                    safety,
                                    trusted_http,
                                    websocket,
                                    explicit,
                                    top_p,
                                    ..Default::default()
                                };
                                let valid = if explicit { None } else { top_p };
                                let expected = match (websocket, safety, trusted_http, model, valid)
                                {
                                    (false, Some(b), _, _, _) => Some(!b),
                                    (false, None, true, _, Some(1.0)) => None,
                                    (false, None, true, _, _) => Some(true),
                                    (_, _, _, ASTRA, Some(0.98)) => Some(true),
                                    (_, _, _, ASTRA, Some(_)) => Some(false),
                                    _ => None,
                                };
                                assert_eq!(
                                    Settings::default().evaluate(model, &s).map(|v| v.0),
                                    expected
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn first_valid_top_p_and_request_override() {
        let mut s = Signals::default();
        s.bytes(br#"{"type":"response.failed","response":{"top_p":0.98}}"#);
        s.bytes(br#"{"type":"response.done","response":{"top_p":"0.98"}}"#);
        assert_eq!(s.top_p, None);
        s.bytes(b"event: response.in_progress\r\ndata: {\"response\":{\"top_p\":0.9808,\"model\":\"gpt-6-luna\"}}\r\n\r\n");
        s.bytes(br#"{"type":"response.completed","response":{"top_p":1.0}}"#);
        assert_eq!(
            Settings::default().evaluate(ASTRA, &s),
            Some((true, "top_p 命中"))
        );
        assert_eq!(s.response_model.as_deref(), Some("gpt-6-luna"));
        s.explicit = explicit(br#"{"top_p":null}"#);
        assert_eq!(Settings::default().evaluate(ASTRA, &s), None);
        assert!(explicit(br#"{"response":{"top_p":1}}"#));
        assert!(!explicit(br#"{"input":[{"top_p":0.98}]}"#));
        let mut other = Signals::default();
        other.bytes(br#"{"top_p":0.9995}"#);
        assert_eq!(
            Settings::upgrade(true).evaluate(ASTRA, &other),
            Some((false, "top_p 未命中"))
        );
        assert_eq!(Settings::upgrade(true).evaluate(SOL, &other), None);
        other.top_p = None;
        assert_eq!(Settings::upgrade(true).evaluate(ASTRA, &other), None);
    }
    #[test]
    fn transport_headers_and_reused_websocket() {
        for (name, value) in [
            ("X-Codex-Transport", "ws-new"),
            ("x-codex-upstream-transport", "ws"),
            ("sec-websocket-accept", ""),
            ("x-codex-websocket-max-message-bytes", "1048576"),
            ("Upgrade", "WebSocket"),
            (
                "x-tap-turn-timing",
                r#"{"transport":"websocket","ws_reused":true}"#,
            ),
        ] {
            let mut s = Signals::default();
            s.headers(
                "",
                &[
                    header("X-Codex-Safety-Buffering-Enabled", " yes "),
                    header(name, value),
                ],
            );
            assert!(s.websocket && !s.trusted_http && s.safety.is_none());
            assert_eq!(Settings::default().evaluate(SOL, &s), None);
        }
        let mut s = Signals::default();
        s.headers(
            "",
            &[
                header("x-codex-transport", "http-sse"),
                header("x-codex-upstream-transport", "ws"),
                header("x-tap-turn-timing", r#"{"transport":"ws"}"#),
            ],
        );
        assert!(s.trusted_http && !s.websocket);
        assert_eq!(
            Settings::default().evaluate(SOL, &s),
            Some((true, "Safety 缺失"))
        );
        for k in [
            "x-codex-primary-limit",
            "x-codex-secondary-limit",
            "x-codex-credits-used",
            "x-codex-safety-buffering-faster-model",
            "cf-ray",
        ] {
            let mut s = Signals::default();
            s.headers("http_sse", &[header(k, "test")]);
            assert!(s.trusted_http);
        }
        let mut s = Signals::default();
        s.headers(
            "http_sse",
            &[header("x-codex-safety-buffering-enabled", "unknown")],
        );
        assert!(!s.trusted_http);
    }
}
