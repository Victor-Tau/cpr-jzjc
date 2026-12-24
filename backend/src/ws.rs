//! Capture only Responses sampling metadata. Observer callbacks never wait for
//! the job manager or call back into CPR, even during a long detection.
use crate::{
    banks,
    domain::{TriggerCode, WsTrigger},
    host::{RequestLog, now},
};
use gateway_plugin_sdk::call::observation::WebSocketResponse;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Mutex,
};

const LIMIT: usize = 8192;
#[derive(Deserialize)]
struct Frame {
    #[serde(rename = "type")]
    kind: String,
    response: Response,
}
#[derive(Deserialize)]
struct Response {
    top_p: Option<f64>,
}
type Attempt = (String, String, u32);

#[derive(Default)]
pub struct Monitor(Mutex<State>);

#[derive(Default)]
struct State {
    // Before the first config load, buffer only bounded metadata for cold starts.
    rule: Option<WsTrigger>,
    created: BTreeMap<Attempt, f64>,
    recent: BTreeSet<String>,
    order: VecDeque<String>,
    completed: VecDeque<Sample>,
    streaks: BTreeMap<String, u8>,
    pending: BTreeMap<String, RequestLog>,
    last_at: Option<u64>,
}
impl State {
    fn remember(&mut self, request: &str) {
        if self.recent.contains(request) {
            return;
        }
        if self.order.len() >= LIMIT
            && let Some(old) = self.order.pop_front()
        {
            self.recent.remove(&old);
        }
        self.recent.insert(request.into());
        self.order.push_back(request.into());
    }
}
struct Sample {
    account: String,
    request: String,
    model: String,
    value: Option<f64>,
    at: u64,
}

impl Monitor {
    pub fn configure(&self, rule: &WsTrigger) {
        let mut state = self.0.lock().unwrap();
        if state.rule.as_ref().is_some_and(|old| old != rule) || !rule.enabled {
            *state = State::default();
        }
        state.rule = Some(rule.clone());
    }

    // Only attempt middleware can tell if the caller supplied top_p.
    pub fn ignore(&self, request: &str) {
        if request.len() <= 256 {
            let mut s = self.0.lock().unwrap();
            if s.rule.as_ref().is_none_or(|rule| rule.enabled) {
                s.remember(request);
            }
        }
    }

    pub fn observe(&self, event: &WebSocketResponse, payload: &[u8]) {
        if !event.payload_included
            || event.provider != "openai"
            || event
                .event_type
                .as_deref()
                .is_some_and(|k| !matches!(k, "response.created" | "response.completed"))
        {
            return;
        }
        let (Some(account), Some(model)) = (&event.account_id, &event.requested_model) else {
            return;
        };
        if account.is_empty()
            || account.len() > 128
            || model.len() > 128
            || event.request_id.is_empty()
            || event.request_id.len() > 256
        {
            return;
        }
        let mut s = self.0.lock().unwrap();
        if s.rule
            .as_ref()
            .is_some_and(|r| !r.enabled || r.model != *model)
            || s.recent.contains(&event.request_id)
        {
            return;
        }
        // Serde skips output, tools and all other fields without building a JSON tree.
        let Ok(frame) = serde_json::from_slice::<Frame>(payload) else {
            return;
        };
        let key = (
            event.request_id.clone(),
            account.clone(),
            event.attempt_index,
        );
        if frame.kind == "response.created" {
            if let Some(value) = frame.response.top_p {
                if s.created.len() >= LIMIT {
                    s.created.pop_first();
                }
                s.created.insert(key, value);
            }
            return;
        }
        if frame.kind != "response.completed" {
            return;
        }
        let value = frame.response.top_p.or(s.created.remove(&key));
        s.remember(&event.request_id);
        if s.completed.len() >= LIMIT {
            s.completed.pop_front();
            s.streaks.clear();
        }
        s.completed.push_back(Sample {
            account: account.clone(),
            request: event.request_id.clone(),
            model: model.clone(),
            value,
            at: now(),
        });
    }

    // Consume completed requests in delivery order. Keep candidates until the
    // account lookup succeeds so a transient admin API failure can be retried.
    pub fn candidates(&self, rule: &WsTrigger, own: &BTreeSet<&str>) -> Vec<RequestLog> {
        let mut s = self.0.lock().unwrap();
        while let Some(sample) = s.completed.pop_front() {
            if sample.model != rule.model || own.contains(sample.request.as_str()) {
                continue;
            }
            s.last_at = Some(sample.at);
            let account = sample.account;
            if sample.value != Some(rule.top_p) {
                s.streaks.remove(&account);
                continue;
            }
            if s.streaks.len() >= LIMIT {
                s.streaks.pop_first();
            }
            let count = s.streaks.entry(account.clone()).or_default();
            *count += 1;
            if *count < rule.consecutive {
                continue;
            }
            s.streaks.remove(&account);
            if s.pending.len() >= LIMIT {
                s.pending.pop_first();
            }
            let record = RequestLog {
                key: format!("ws:{}", &banks::hash(sample.request.as_bytes())[..32]),
                origin: crate::host::TriggerOrigin::WebSocket(sample.at),
                request_id: Some(sample.request),
                account_id: Some(account.clone()),
                account_name: None,
                account_email: None,
                codes: vec![TriggerCode::Upstream(format!("WS top_p={}", rule.top_p))],
                plugin_instance: None,
                message: Some(format!(
                    "上游 WebSocket · 请求模型 {} · top_p = {} · 连续命中 {} 次",
                    rule.model, rule.top_p, rule.consecutive
                )),
            };
            s.pending.insert(account, record);
        }
        s.pending.values().cloned().collect()
    }
    pub fn acknowledge(&self) {
        self.0.lock().unwrap().pending.clear();
    }
    pub fn last_at(&self) -> Option<u64> {
        self.0.lock().unwrap().last_at
    }
}
