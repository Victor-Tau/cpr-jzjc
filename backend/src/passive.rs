//! Observe the attempt stream in place. Only the matching successful terminal
//! event commits an observation. Scheduling never waits for the job manager.
use crate::host::{self, fault};
use gateway_plugin_sdk::{
    PluginFault,
    call::{
        middleware::{MiddlewareHeader, MiddlewareTransport},
        model::WirePayload,
        observation::{RequestCompleted, RequestOutcome},
        policy::{
            AccountScheduleDecision as Decision, AccountScheduleRequest, AccountScheduleRole,
        },
    },
    client::{HostClient, MiddlewareResponse, RequestCall},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Vm2api,
    TopP,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    pub enabled: bool,
    pub mode: Mode,
    pub degraded_threshold: u8,
    pub restrict_on_degraded: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: Mode::Vm2api,
            degraded_threshold: 3,
            restrict_on_degraded: true,
        }
    }
}
impl Settings {
    pub fn upgrade(top_p: bool) -> Self {
        Self {
            enabled: top_p,
            mode: if top_p { Mode::TopP } else { Mode::Vm2api },
            restrict_on_degraded: false,
            ..Self::default()
        }
    }
}

#[derive(PartialEq, Eq, Debug, Copy, Clone)]
enum Family {
    Astra,
    Sol,
}

fn family(model: &str) -> Option<Family> {
    let model = model.trim().to_ascii_lowercase();
    let model = model
        .strip_prefix("openai/")
        .unwrap_or(&model)
        .split(':')
        .next()?;
    let model = model.strip_suffix("-fast").unwrap_or(model);
    let mut result = None;
    for token in model.split(['-', '_', '.', '/']) {
        match token {
            "luna" | "image" | "dall" | "mini" | "nano" | "spark" | "audio" | "realtime"
            | "transcribe" | "tts" | "whisper" | "embedding" => return None,
            "astra" => result = Some(Family::Astra),
            "sol" if result.is_none() => result = Some(Family::Sol),
            _ => {}
        }
    }
    result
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
    fn evaluate(&self, model: &str, mode: Mode) -> Option<(bool, &'static str)> {
        let class = family(model)?;
        let matches =
            |target: f64| !self.explicit && self.top_p.is_some_and(|v| (v - target).abs() < 0.001);
        let degraded = matches(0.98);
        let normal = matches(1.0);
        if mode == Mode::Vm2api && !self.websocket {
            if let Some(enabled) = self.safety {
                return Some(if enabled {
                    (false, "safety_buffering_enabled")
                } else {
                    (true, "safety_buffering_false")
                });
            }
            if self.trusted_http {
                if normal {
                    return None;
                }
                return Some((
                    true,
                    if class == Family::Astra && degraded {
                        "safety_buffering_absent_and_top_p_098"
                    } else {
                        "safety_buffering_absent"
                    },
                ));
            }
        }
        if class == Family::Sol {
            return None;
        }
        if degraded {
            Some((true, "top_p_098"))
        } else if normal {
            Some((false, "top_p_1_0"))
        } else {
            None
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
    last_degraded: bool,
    degraded: bool,
    consecutive: u32,
    restricted: bool,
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
    epoch: u64,
    pending: BTreeMap<String, Attempt>,
    buckets: Vec<Bucket>,
    dropped: u64,
}
impl State {
    fn find(&self, id: &str) -> Option<&Slot> {
        self.buckets.iter().find_map(|b| b.slots.get(id))
    }
    fn record(&mut self, id: &str, request: &str, at: u64, model: String, signals: Signals) {
        let Some(settings) = self.settings.as_ref().filter(|p| p.enabled) else {
            return;
        };
        let Some((hit, reason)) = signals.evaluate(&model, settings.mode) else {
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
        let prev = b.slots.get(id);
        if prev.is_some_and(|p| p.request_id == request || p.at > at) {
            return;
        }
        let consecutive = if hit {
            prev.map_or(1, |p| p.consecutive.saturating_add(1))
        } else {
            0
        };
        let slot = Slot {
            request_id: request.into(),
            at,
            model,
            signals,
            reason: reason.into(),
            last_degraded: hit,
            degraded: hit || prev.is_some_and(|p| p.degraded),
            consecutive,
            restricted: prev.is_some_and(|p| p.restricted)
                || (settings.restrict_on_degraded
                    && consecutive >= u32::from(settings.degraded_threshold)),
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
            cfg.passive.unwrap_or_else(|| Settings::upgrade(false))
        } else {
            Settings::default()
        };
        self.state.lock().unwrap().settings.get_or_insert(settings);
        Ok(())
    }
    pub fn configure(&self, settings: Option<Settings>) {
        let mut s = self.state.lock().unwrap();
        let settings = settings.unwrap_or_else(|| Settings::upgrade(false));
        if s.settings.as_ref() == Some(&settings) {
            return;
        }
        if s.settings.as_ref().is_some_and(|p| p.mode != settings.mode) {
            for b in &mut s.buckets {
                for v in b.slots.values_mut() {
                    v.consecutive = 0;
                }
                b.revision += 1;
            }
        }
        s.settings = Some(settings);
        s.epoch += 1;
        s.pending.clear();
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
                data
            })
            .collect::<Vec<_>>();
        json!({"accounts":accounts,"dropped":s.dropped})
    }
    // Keep the scheduler's restriction in place until the host acknowledges
    // the reset. A newer observation received during the write wins.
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
            Ok(())
        } else {
            Err(fault("写入期间收到更新的观测，请刷新后核对"))
        }
    }
    pub fn schedule(&self, req: &AccountScheduleRequest, uri: &str) -> Decision {
        let path = uri
            .split('?')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if req.provider != "openai"
            || path.contains("/admin/")
            || path.contains("/images/")
            || req.model.as_deref().is_some_and(|m| {
                m.to_ascii_lowercase()
                    .split(['-', '_', '.', '/', ':'])
                    .any(|v| {
                        matches!(
                            v,
                            "image"
                                | "dall"
                                | "whisper"
                                | "tts"
                                | "audio"
                                | "transcribe"
                                | "embedding"
                                | "realtime"
                        )
                    })
            })
        {
            return Decision::Delegate;
        }
        let s = self.state.lock().unwrap();
        if !s
            .settings
            .as_ref()
            .is_some_and(|v| v.enabled && v.restrict_on_degraded)
        {
            return Decision::Delegate;
        }
        let exclude_account_ids: Vec<_> = req
            .candidates
            .iter()
            .filter(|c| {
                c.role != AccountScheduleRole::Pinned
                    && s.find(&c.account_id).is_some_and(|v| v.restricted)
            })
            .map(|c| c.account_id.clone())
            .collect();
        if exclude_account_ids.is_empty() {
            Decision::Delegate
        } else {
            Decision::DelegateFiltered {
                exclude_account_ids,
            }
        }
    }
    pub async fn inspect(
        self: Arc<Self>,
        call: RequestCall,
        ws: Arc<crate::ws::Monitor>,
    ) -> Result<MiddlewareResponse, PluginFault> {
        let head = &call.request.head;
        if head.provider.as_deref() != Some("openai") {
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
        let explicit = head.body_omitted || (!skip && explicit(&call.request.body));
        if skip || explicit {
            ws.ignore(&head.request_id);
        }
        if skip || self.warm(&call.host).await.is_err() {
            return call.next.run(call.request).await;
        }
        let epoch = {
            let s = self.state.lock().unwrap();
            s.settings.as_ref().filter(|p| p.enabled).map(|_| s.epoch)
        };
        let (Some(epoch), Some(index), Some(account)) = (
            epoch,
            head.attempt_index,
            head.account_id.as_deref().and_then(bounded),
        ) else {
            return call.next.run(call.request).await;
        };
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
        if family(&model).is_none()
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
    fn model_tokens_and_exclusions() {
        assert_eq!(
            family("  OPENAI/GPT-6.2_astra-fast:alias "),
            Some(Family::Astra)
        );
        assert_eq!(family(SOL), Some(Family::Sol));
        for token in [
            "luna",
            "image",
            "dall",
            "mini",
            "nano",
            "spark",
            "audio",
            "realtime",
            "transcribe",
            "tts",
            "whisper",
            "embedding",
        ] {
            assert_eq!(family(&format!("openai/gpt-6.3-astra-{token}")), None);
        }
        assert_eq!(family("gpt-5.4"), None);
        assert_eq!(family("gpt-solstice"), None);
    }
    #[test]
    fn vm2api_matrix() {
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
                                    (_, _, _, ASTRA, Some(1.0)) => Some(false),
                                    _ => None,
                                };
                                assert_eq!(s.evaluate(model, Mode::Vm2api).map(|v| v.0), expected);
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
        assert_eq!(s.evaluate(ASTRA, Mode::Vm2api), Some((true, "top_p_098")));
        assert_eq!(s.response_model.as_deref(), Some("gpt-6-luna"));
        s.explicit = explicit(br#"{"top_p":null}"#);
        assert_eq!(s.evaluate(ASTRA, Mode::Vm2api), None);
        assert!(explicit(br#"{"response":{"top_p":1}}"#));
        assert!(!explicit(br#"{"input":[{"top_p":0.98}]}"#));
        let mut other = Signals::default();
        other.bytes(br#"{"top_p":0.9995}"#);
        assert_eq!(
            other.evaluate(ASTRA, Mode::TopP),
            Some((false, "top_p_1_0"))
        );
        assert_eq!(other.evaluate(SOL, Mode::TopP), None);
        other.top_p = Some(0.978);
        assert_eq!(other.evaluate(ASTRA, Mode::TopP), None);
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
            assert_eq!(s.evaluate(SOL, Mode::Vm2api), None);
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
            s.evaluate(SOL, Mode::Vm2api),
            Some((true, "safety_buffering_absent"))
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
