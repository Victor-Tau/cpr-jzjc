use crate::domain::{
    Account, AudioSignal, DetectionMethod, Group, Identity, ProbeFailure, TriggerCode,
};
use gateway_plugin_sdk::{
    ErrorCode, PluginFault,
    call::{
        host::*,
        middleware::{MiddlewareHeader, http::Version},
        model::WirePayload,
    },
    client::{HostClient, HttpBody, HttpFrame, HttpRequest as DispatchRequest},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{borrow::Cow, collections::BTreeSet};

pub fn fault(message: impl Into<String>) -> PluginFault {
    PluginFault::new(ErrorCode::Rejected, message)
}
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
pub async fn runtime(host: &HostClient, id: &str) -> Result<AuthRuntimeAccount, PluginFault> {
    host.accounts()
        .get_runtime(AuthGetRequest {
            account_id: id.into(),
        })
        .await
}
pub fn identity(a: &AuthRuntimeAccount) -> Identity {
    Identity {
        authentication_kind: a.authentication_kind.clone(),
        upstream_user_id: a.upstream_user_id.clone(),
        upstream_account_id: a.upstream_account_id.clone(),
    }
}
pub async fn state_get(
    host: &HostClient,
    ns: &str,
    key: &str,
) -> Result<Option<StateRecord>, PluginFault> {
    let r = host
        .state()
        .get(StateGetRequest {
            namespace: ns.into(),
            key: key.into(),
        })
        .await?;
    Ok(r.record)
}
pub const STATE_LIMIT: usize = 250_000;
pub async fn state_put<T: Serialize>(
    host: &HostClient,
    ns: &str,
    key: &str,
    value: &T,
    version: Option<u64>,
) -> Result<u64, PluginFault> {
    let value = serde_json::to_value(value).map_err(|_| fault("状态编码失败"))?;
    if serde_json::to_vec(&value).unwrap().len() > STATE_LIMIT {
        return Err(fault("单条状态超过存储上限"));
    }
    let r = host
        .state()
        .put(StatePutRequest {
            namespace: ns.into(),
            key: key.into(),
            value,
            expected_version: version,
        })
        .await?;
    Ok(r.version)
}
pub async fn state_delete(host: &HostClient, ns: &str, key: &str) -> Result<(), PluginFault> {
    if let Some(r) = state_get(host, ns, key).await? {
        let _ = host
            .state()
            .delete(StateDeleteRequest {
                namespace: ns.into(),
                key: key.into(),
                expected_version: r.version,
            })
            .await?;
    }
    Ok(())
}
pub async fn admin(
    host: &HostClient,
    method: &str,
    uri: &str,
    data: Option<Value>,
) -> Result<Value, PluginFault> {
    let body = data
        .map(|v| HttpBody::from_bytes(serde_json::to_vec(&v).unwrap()))
        .unwrap_or_else(HttpBody::empty);
    let mut r = host
        .admin()
        .dispatch(DispatchRequest {
            settings: Value::Null,
            method: method.into(),
            uri: uri.into(),
            version: Version::Http11,
            headers: vec![MiddlewareHeader {
                name: "content-type".into(),
                value: b"application/json".to_vec(),
            }],
            timeout_ms: Some(15_000),
            body,
        })
        .await?;
    // CPR 超时可能只返回 408，先保留状态码，避免空响应被误报为格式错误
    if !(200..300).contains(&r.status) {
        let _ = r.body.close().await;
        if matches!(r.status, 408 | 504) {
            return Err(PluginFault::new(
                ErrorCode::Timeout,
                format!("宿主管理接口超时（HTTP {}）", r.status),
            ));
        }
        return Err(fault(format!("宿主管理接口失败（HTTP {}）", r.status)));
    }
    let mut bytes = vec![];
    while let Some(frame) = r.body.read().await? {
        if let HttpFrame::Data(c) = frame {
            if bytes.len() + c.len() > 2 * 1024 * 1024 {
                let _ = r.body.close().await;
                return Err(fault("宿主管理接口响应过大"));
            }
            bytes.extend(c);
        }
    }
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| fault("宿主管理接口格式无效"))?;
    if v["code"] != 200 {
        return Err(fault(format!("宿主管理接口失败（HTTP {}）", r.status)));
    }
    Ok(v["data"].clone())
}
pub async fn accounts(host: &HostClient) -> Result<Vec<Account>, PluginFault> {
    let mut result = vec![];
    let mut seen = BTreeSet::new();
    for page in 1..=1000 {
        let (rows, last) = account_page(host, page, 100).await?;
        for row in rows {
            if !seen.insert(row.id.clone()) {
                return Err(fault("宿主账户分页重复"));
            }
            result.push(row);
        }
        if last {
            return Ok(result);
        }
    }
    Err(fault("账户数量超过100000"))
}

pub async fn account_page(
    host: &HostClient,
    page: usize,
    size: usize,
) -> Result<(Vec<Account>, bool), PluginFault> {
    let mut result = vec![];
    let mut seen = BTreeSet::new();
    let data = admin(
        host,
        "GET",
        &format!("/api/admin/accounts?page={page}&pageSize={size}"),
        None,
    )
    .await?;
    let items = data["items"]
        .as_array()
        .ok_or_else(|| fault("账户列表缺少items"))?;
    for a in items {
        let id = a["id"]
            .as_str()
            .ok_or_else(|| fault("账户ID无效"))?
            .to_string();
        if !seen.insert(id.clone()) {
            return Err(fault("宿主账户分页重复"));
        }
        result.push(Account {
            id,
            name: a["name"].as_str().unwrap_or_default().into(),
            email: a["email"].as_str().map(str::to_string),
            provider: a["provider"].as_str().unwrap_or_default().into(),
            enabled: a["enabled"].as_bool().unwrap_or(false),
            status: a["status"].as_str().unwrap_or("unknown").into(),
            plan_type: a["planType"].as_str().map(|s| s.trim().to_lowercase()),
            // Missing/malformed memberships cannot safely be recorded as ungrouped.
            groups: serde_json::from_value(a["groups"].clone())
                .map_err(|_| fault("账户分组信息缺失或格式错误"))?,
            supported: a["provider"] == "openai",
            schedule_duty: a["scheduleDuty"].as_str().map(str::to_owned),
        });
    }
    let total = data["page"]["total"]
        .as_u64()
        .or_else(|| data["total"].as_u64());
    let last =
        items.len() < size || total.is_some_and(|n| ((page - 1) * size + items.len()) as u64 >= n);
    Ok((result, last))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TriggerOrigin {
    Log,
    Passive(u64),
}
impl TriggerOrigin {
    pub fn observed_at(self, fallback: u64) -> u64 {
        match self {
            Self::Log => fallback,
            Self::Passive(at) => at,
        }
    }
}

/// One log entry or a live observation awaiting the same queue checks.
#[derive(Clone, Debug, PartialEq)]
pub struct RequestLog {
    /// Stable identity of the log entry, used for persistent deduplication.
    pub key: String,
    pub origin: TriggerOrigin,
    pub request_id: Option<String>,
    pub account_id: Option<String>,
    pub account_name: Option<String>,
    pub account_email: Option<String>,
    pub codes: Vec<TriggerCode>,
    /// Plugin instance that issued the request, when it was a plugin model call.
    pub plugin_instance: Option<String>,
    /// Short diagnostic shown in the job report.
    pub message: Option<String>,
}

/// Log pages read per maintenance callback; the window is short, so this is
/// only reached by deployments producing hundreds of errors per minute.
const ERROR_LOG_PAGE_SIZE: usize = 50;
const ERROR_LOG_PAGES: usize = 10;

fn first<'a>(item: &'a Value, names: &[&str]) -> Option<&'a Value> {
    names
        .iter()
        .find_map(|name| item.get(*name).filter(|value| !value.is_null()))
}

fn value_string(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| value.as_u64().map(|n| n.to_string()))
}

fn value_code(value: &Value) -> Option<u16> {
    value
        .as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .or_else(|| value.as_str()?.trim().parse().ok())
        .filter(|code| (100..=599).contains(code))
}

fn json_field(value: &Value) -> Cow<'_, Value> {
    value
        .as_str()
        .and_then(|text| serde_json::from_str(text).ok())
        .map_or(Cow::Borrowed(value), Cow::Owned)
}

/// Finds HTTP statuses embedded in diagnostics such as
/// `OpenAI upstream failure: kind=upstream_capacity_unavailable, status=503`.
/// Only a standalone three-digit number directly after `status` is accepted.
pub fn message_codes(text: &str) -> Vec<u16> {
    let lower = text.to_ascii_lowercase();
    let mut codes = vec![];
    let mut offset = 0;
    while let Some(found) = lower[offset..].find("status") {
        let mut rest = &lower[offset + found + "status".len()..];
        for suffix in ["_code", "code"] {
            if let Some(stripped) = rest.strip_prefix(suffix) {
                rest = stripped;
                break;
            }
        }
        let rest = rest.trim_start_matches(['=', ':', ' ', '"', '\'']);
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 3
            && let Ok(code) = rest[..3].parse::<u16>()
            && (100..=599).contains(&code)
            && !codes.contains(&code)
        {
            codes.push(code);
        }
        offset += found + "status".len();
    }
    codes
}

/// Normalizes one entry of CPR's operations error list. Usage-record field
/// names are accepted as well so a proxied or older serializer still works.
pub fn parse_request_log(item: &Value) -> Option<RequestLog> {
    let id = first(item, &["id", "requestId", "request_id"]).and_then(value_string)?;
    let source = item
        .get("metadata")
        .and_then(|m| m.get("source"))
        .and_then(value_string)
        .unwrap_or_else(|| "request".into());
    let account = item.get("account").unwrap_or(&Value::Null);
    let mut codes = vec![];
    for name in [
        "upstreamStatusCode",
        "upstream_status_code",
        "clientStatusCode",
        "client_status_code",
        "statusCode",
        "status_code",
        "errorCode",
        "error_code",
    ] {
        if let Some(code) = item.get(name).and_then(value_code)
            && !codes.contains(&code)
        {
            codes.push(code);
        }
    }
    if let Some(code) = item
        .get("error")
        .and_then(|e| e.get("code"))
        .and_then(value_code)
        && !codes.contains(&code)
    {
        codes.push(code);
    }
    for name in ["message", "errorMessage", "error_message"] {
        if let Some(text) = item.get(name).and_then(Value::as_str) {
            for code in message_codes(text) {
                if !codes.contains(&code) {
                    codes.push(code);
                }
            }
        }
    }
    let plugin_instance = first(item, &["requestKind", "request_kind"])
        .and_then(Value::as_str)
        .filter(|kind| kind.starts_with("plugin_"))
        .and(first(item, &["subagentKind", "subagent_kind"]))
        .and_then(value_string);
    let details =
        json_field(first(item, &["errorDetails", "error_details"]).unwrap_or(&Value::Null));
    let upstream = json_field(&details["upstream"]);
    let mut matches = Vec::new();
    for value in [
        &item["providerErrorCode"],
        &item["provider_error_code"],
        &item["errorCode"],
        &item["error_code"],
        &item["error"]["code"],
        &item["upstreamError"]["code"],
        &details["error"]["code"],
        &upstream["error"]["code"],
        &upstream["response"]["error"]["code"],
    ] {
        if let Some(code) = value.as_str().and_then(TriggerCode::upstream)
            && !matches.contains(&code)
        {
            matches.push(code);
        }
    }
    matches.extend(codes.into_iter().map(TriggerCode::Http));
    Some(RequestLog {
        key: format!("{source}:{id}"),
        origin: TriggerOrigin::Log,
        request_id: first(item, &["requestId", "request_id"])
            .and_then(value_string)
            .or_else(|| (source != "ops_event").then(|| id.clone())),
        account_id: first(item, &["accountId", "account_id"])
            .or_else(|| account.get("id"))
            .and_then(value_string),
        account_name: first(item, &["accountName", "account_name"])
            .or_else(|| account.get("name"))
            .and_then(value_string),
        account_email: first(item, &["accountEmail", "account_email"])
            .or_else(|| account.get("email"))
            .and_then(value_string),
        codes: matches,
        plugin_instance,
        message: first(item, &["message", "errorMessage", "error_message"])
            .and_then(Value::as_str)
            .map(|text| text.chars().take(240).collect()),
    })
}

/// Reads CPR's operations error log since `since_ms`. Unlike usage records,
/// this list carries the upstream HTTP status and also includes intermediate
/// failures that CPR recovered by switching to another account.
pub async fn request_logs(
    host: &HostClient,
    since_ms: u64,
) -> Result<Vec<RequestLog>, PluginFault> {
    let start = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(since_ms as i64)
        .ok_or_else(|| fault("请求日志时间范围无效"))?
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let mut result = vec![];
    for page in 1..=ERROR_LOG_PAGES {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("currentPage", &page.to_string())
            .append_pair("pageSize", &ERROR_LOG_PAGE_SIZE.to_string())
            .append_pair("startTime", &start)
            .finish();
        let data = admin(
            host,
            "GET",
            &format!("/api/admin/operations/errors?{query}"),
            None,
        )
        .await?;
        let items = data["items"]
            .as_array()
            .ok_or_else(|| fault("请求错误日志格式无效"))?;
        result.extend(items.iter().filter_map(parse_request_log));
        if items.len() < ERROR_LOG_PAGE_SIZE
            || data["total"]
                .as_u64()
                .is_some_and(|total| (page * ERROR_LOG_PAGE_SIZE) as u64 >= total)
        {
            break;
        }
    }
    Ok(result)
}

pub async fn groups(host: &HostClient) -> Result<Vec<Group>, PluginFault> {
    let mut result = vec![];
    let mut seen = BTreeSet::new();
    for page in 1..=1000 {
        let data = admin(
            host,
            "GET",
            &format!("/api/admin/account-groups/options?page={page}&pageSize=200"),
            None,
        )
        .await?;
        let items = data["items"]
            .as_array()
            .ok_or_else(|| fault("分组列表缺少items"))?;
        for item in items {
            let group: Group =
                serde_json::from_value(item.clone()).map_err(|_| fault("分组信息无效"))?;
            if !seen.insert(group.id.clone()) {
                return Err(fault("宿主分组分页重复"));
            }
            result.push(group);
        }
        if items.len() < 200
            || data["page"]["totalPages"]
                .as_u64()
                .is_some_and(|total| page >= total)
        {
            return Ok(result);
        }
    }
    Err(fault("分组数量超过200000"))
}
pub async fn account_groups(
    host: &HostClient,
    account_id: &str,
) -> Result<Vec<String>, PluginFault> {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("accountId", account_id)
        .finish();
    let data = admin(
        host,
        "GET",
        &format!("/api/admin/accounts/detail?{query}"),
        None,
    )
    .await?;
    if data["account"]["id"].as_str() != Some(account_id) {
        return Err(fault("宿主返回了不同账户，移组已终止"));
    }
    data["account"]["groups"]
        .as_array()
        .ok_or_else(|| fault("账户分组信息缺失"))?
        .iter()
        .map(|g| {
            g["id"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| fault("账户分组ID无效"))
        })
        .collect()
}
pub async fn keys(host: &HostClient) -> Result<Vec<ClientKey>, PluginFault> {
    let mut cursor = None;
    let mut keys = vec![];
    let mut seen = BTreeSet::new();
    loop {
        let p = host
            .keys()
            .list(KeyListRequest { cursor, limit: 100 })
            .await?;
        keys.extend(p.keys.into_iter().filter(|k| k.enabled));
        cursor = p.next_cursor;
        let Some(c) = &cursor else { return Ok(keys) };
        if !seen.insert(c.clone()) || seen.len() > 100 {
            return Err(fault("Key分页无效"));
        }
    }
}

pub struct ExecutionError {
    pub request_id: Option<String>,
    pub message: String,
    pub permanent: bool,
    pub diagnostics: crate::domain::ProbeDiagnostics,
}

pub struct ExecutionResult {
    pub request_id: Option<String>,
    pub text: Option<String>,
    pub diagnostics: crate::domain::ProbeDiagnostics,
}

fn failure_token(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|token| {
            !token.is_empty()
                && token.len() <= 96
                && token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        })
        .map(str::to_owned)
}

fn fault_status(error: &PluginFault) -> Option<u16> {
    error
        .http_status
        .or_else(|| error.response.as_ref().map(|r| r.status))
}

fn probe_failure(error: &PluginFault) -> Option<ProbeFailure> {
    let details = error.details.as_ref().unwrap_or(&Value::Null);
    let provider = &details["provider"];
    let failure = ProbeFailure {
        classification: failure_token(&details["kind"]),
        code: failure_token(&details["diagnostic"]["code"])
            .filter(|c| {
                matches!(
                    c.as_str(),
                    "account_policy_filtered" | "account_policy_unavailable"
                )
            })
            .or_else(|| failure_token(&provider["code"]))
            .or_else(|| failure_token(&details["code"])),
        retry_after_ms: provider["retry_after_ms"]
            .as_u64()
            .or_else(|| details["retry_after_ms"].as_u64()),
        http_status: fault_status(error),
    };
    (failure.classification.is_some()
        || failure.code.is_some()
        || failure.retry_after_ms.is_some()
        || failure.http_status.is_some())
    .then_some(failure)
}

// Return only controlled messages. A gateway 401 can refer to the metering Key.
// Only specific upstream credential evidence may enable the opt-in disable action.
fn classify_error(e: &PluginFault, preflight: bool) -> (&'static str, &'static str, bool) {
    let d = e.details.as_ref().unwrap_or(&Value::Null);
    let kind = d["kind"].as_str().unwrap_or_default();
    let provider = &d["provider"];
    if preflight {
        return if e.code == ErrorCode::PermissionDenied || kind == "policy_denied" {
            (
                "key_access_denied",
                "计量 Key 未获授权，请检查 Key 状态和账户分组",
                true,
            )
        } else {
            (
                "key_check_failed",
                "计量 Key 权限预检失败，未发送模型请求",
                false,
            )
        };
    }
    let code = provider["code"]
        .as_str()
        .or_else(|| d["code"].as_str())
        .unwrap_or_default();
    for token in [
        kind,
        d["diagnostic"]["code"].as_str().unwrap_or_default(),
        code,
    ] {
        match token {
            "account_policy_filtered" | "policy_denied" => {
                return (
                    "policy_denied",
                    "宿主策略拒绝请求，请检查调度规则和分组权限",
                    true,
                );
            }
            "account_policy_unavailable" => {
                return ("policy_unavailable", "宿主调度策略暂不可用", false);
            }
            "budget_exhausted" => return ("budget_exhausted", "计量 Key 预算已用尽", true),
            "quota_exhausted" | "account_pool_quota_exhausted" | "insufficient_quota" => {
                return ("quota_exhausted", "可用额度不足", true);
            }
            "key_rate_limited" | "key_concurrency_limited" => {
                return ("key_limited", "计量 Key 限流或并发已满", false);
            }
            "account_capacity_unavailable"
            | "middleware_capacity_unavailable"
            | "concurrency_queue_full"
            | "concurrency_queue_timeout" => {
                return ("queue_busy", "宿主队列繁忙或等待超时", false);
            }
            "model_not_found" | "invalid_request" | "unsupported" => {
                return ("request_rejected", "请检查模型名称、权限和请求参数", false);
            }
            _ => {}
        }
    }
    if kind == "upstream_unavailable"
        && provider["kind"] == "unauthorized"
        && fault_status(e) == Some(401)
        && e.send_state == gateway_plugin_sdk::SendState::Sent
        && (provider["code"] == "token_revoked" || provider["credential_recovery_required"] == true)
    {
        return (
            "account_auth_failed",
            "上游账户认证失效，请在宿主刷新凭据或重新授权",
            false,
        );
    }
    if code == "server_is_overloaded" {
        return (
            "upstream_failure",
            "Our servers are currently overloaded. Please try again later.",
            false,
        );
    }
    if kind == "rate_limited" || fault_status(e) == Some(429) || code == "rate_limit_exceeded" {
        return ("upstream_failure", "上游限流", false);
    }
    if e.code == ErrorCode::Timeout {
        return ("request_timeout", "模型请求超时", false);
    }
    if matches!(
        e.code,
        ErrorCode::PermissionDenied | ErrorCode::InvalidInput | ErrorCode::Unsupported
    ) || matches!(fault_status(e), Some(400 | 401 | 403 | 404 | 422))
    {
        return (
            "request_rejected",
            "请求被拒绝，请检查计量 Key、模型参数及上游权限",
            false,
        );
    }
    (
        "upstream_failure",
        "模型请求失败或未完整结束，请检查宿主请求记录",
        false,
    )
}

/// Pin every probe to its submitted account. The host resolves credentials and
/// the account's configured outbound proxy from this account ID; omitting it
/// would allow normal account selection to choose a different route.
fn model_execute_request(account_id: &str, key_id: &str, model: &str) -> ModelExecuteRequest {
    ModelExecuteRequest {
        client_key_id: Some(key_id.into()),
        model: model.into(),
        protocol: "openai".into(),
        operation: ModelOperation::Generate,
        provider: Some("openai".into()),
        account_id: Some(account_id.into()),
        previous_response_id: None,
    }
}

// A generic invalid_value can refer to any parameter. Only match the model's
// explicit modality rejection or the specific short-clip validation result.
fn audio_error(code: Option<&str>, message: &str) -> Option<AudioSignal> {
    let message = message.trim().trim_end_matches('.');
    if code == Some("audio_too_short")
        || message.eq_ignore_ascii_case("The audio input is too short")
    {
        Some(AudioSignal::TooShort)
    } else if message.eq_ignore_ascii_case("Audio input is not supported by this model")
        || code == Some("audio_input_not_supported")
    {
        Some(AudioSignal::Unsupported)
    } else {
        None
    }
}

fn audio_fault(e: &PluginFault) -> Option<AudioSignal> {
    if fault_status(e).is_some_and(|status| !matches!(status, 200 | 400 | 422)) {
        return None;
    }
    let details = e.details.as_ref().unwrap_or(&Value::Null);
    let provider = &details["provider"];
    let code = provider["code"]
        .as_str()
        .or_else(|| details["code"].as_str());
    if let Some(signal) = audio_error(code, &e.message) {
        return Some(signal);
    }
    // RPC v9 carries the raw HTTP response separately from the provider details.
    let from_json = |data: &Value| {
        let error = data
            .get("error")
            .or_else(|| data.pointer("/response/error"))
            .unwrap_or(data);
        audio_error(
            error["code"].as_str(),
            error["message"].as_str().unwrap_or_default(),
        )
    };
    from_json(&json_field(&provider["raw_upstream_error"])).or_else(|| {
        let response = e.response.as_ref()?;
        let data = serde_json::from_slice(&response.body).ok()?;
        from_json(&data)
    })
}

pub async fn execute(
    host: &HostClient,
    job: &crate::domain::Job,
    prompt: &str,
    parent_deadline: Option<tokio::time::Instant>,
    target_window: std::time::Duration,
    progress: std::sync::Arc<crate::progress::Progress>,
) -> Result<ExecutionResult, Box<ExecutionError>> {
    let cfg = &job.config;
    let method = job.current_method();
    let model = if method == DetectionMethod::Fingerprint {
        &cfg.request_model
    } else {
        crate::domain::ASTRA_MODEL
    };
    let mut stream = None;
    let mut request_id = None;
    let started = tokio::time::Instant::now();
    let mut response = StreamResponse::default();
    let configured_deadline = (cfg.timeout_seconds != 0)
        .then(|| started.checked_add(std::time::Duration::from_secs(cfg.timeout_seconds)))
        .flatten();
    let host_limited = parent_deadline
        .is_some_and(|parent| configured_deadline.is_none_or(|configured| parent <= configured));
    let deadline = match (configured_deadline, parent_deadline) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    let budget_ms = deadline.map(|deadline| {
        deadline
            .saturating_duration_since(started)
            .as_millis()
            .min(u128::from(u64::MAX)) as u64
    });
    let mut preflight = true;
    let request = async {
        // 请求使用公开模型名，可能是别名。只有宿主执行时知道实际的上游模型。
        let access = host
            .keys()
            .check_access(gateway_plugin_sdk::call::data::AccessQuery {
                client_key_id: cfg.key_id.clone(),
                account_ids: vec![job.account_id.clone()],
                upstream_model: None,
            })
            .await?;
        let [row] = access.accounts.as_slice() else {
            return Err(fault("权限预检响应不完整"));
        };
        if access.schema_version != 1
            || access.client_key_id != cfg.key_id
            || row.account_id != job.account_id
        {
            return Err(fault("权限预检身份不匹配"));
        }
        if !row.allowed {
            return Err(PluginFault::new(
                ErrorCode::PermissionDenied,
                "计量 Key 无权访问该账户",
            ));
        }
        preflight = false;
        let body = if method == DetectionMethod::Audio {
            use base64::{Engine as _, engine::general_purpose::STANDARD};
            let wav = STANDARD.encode(include_bytes!("../../demo.wav"));
            json!({
                "model": model,
                "input": [{"role":"user","content":[
                    {"type":"input_audio","audio_url":format!("data:audio/wav;base64,{wav}")},
                    {"type":"input_text","text":prompt}
                ]}],
                "instructions": "Answer concisely.",
                "stream": true,
                "store": false
            })
        } else if method == DetectionMethod::TopP {
            // Leave top_p unset so the response reflects the upstream default.
            json!({
                "model": model,
                "input": [{"role":"user","content":[{"type":"input_text","text":prompt}]}],
                "reasoning": {"effort":"low"},
                "stream": true,
                "store": false
            })
        } else {
            let mut body = json!({"model":model,"input":[{"role":"user","content":[{"type":"input_text","text":prompt}]}],"stream":true,"store":false,"max_output_tokens":cfg.max_output_tokens});
            if let Some(t) = cfg.temperature {
                body["temperature"] = json!(t);
            }
            if !cfg.reasoning_effort.is_empty() {
                body["reasoning"] = json!({"effort":cfg.reasoning_effort});
            }
            body
        };
        let opened = host
            .models()
            .execute_stream(
                model_execute_request(&job.account_id, &cfg.key_id, model),
                serde_json::to_vec(&body).unwrap(),
            )
            .await?;
        request_id = Some(opened.request_id().to_owned());
        progress.phase(&job.id, "waiting_response", json!({"requestId":request_id}));
        let reader = stream.insert(opened);
        let mut last_update = tokio::time::Instant::now() - std::time::Duration::from_secs(1);
        // 即使已收到 completed 也读到宿主 EOF，让宿主完成结算。
        while let Some(batch) = reader.read(262144).await? {
            for e in batch.events {
                if let Some(w) = e.wire {
                    if w.protocol != "openai" {
                        return Err(fault("模型协议无效"));
                    }
                    if response.terminal.is_none() {
                        response.wire(w.payload)?;
                    }
                }
            }
            if last_update.elapsed() >= std::time::Duration::from_millis(250)
                || response.terminal.is_some()
            {
                progress.phase(
                    &job.id,
                    "receiving",
                    json!({"requestId":request_id,"receivedBytes":response.received_bytes,
                        "outputBytes":response.output_bytes(),"reasoningBytes":response.reasoning_bytes()}),
                );
                last_update = tokio::time::Instant::now();
            }
        }
        Ok::<(), PluginFault>(())
    };
    // Zero disables the plugin deadline. Huge durations that cannot fit the
    // monotonic clock also have no reachable deadline; never overflow Instant.
    let bounded = async {
        match deadline {
            Some(deadline) => tokio::time::timeout_at(deadline, request).await,
            None => Ok(request.await),
        }
    };
    let result = tokio::select! {
        biased;
        ()=progress.cancelled(&job.id)=>Ok(Err(fault("管理员取消检测"))),
        result=bounded=>result,
    };
    if let Some(mut s) = stream {
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), s.close()).await;
    }
    // EOF 收尾超时不能覆盖此前已经收到的确定终止原因。
    let timed_out = result.is_err() && response.terminal.is_none();
    let kind = if let Some(terminal) = response.terminal {
        terminal
    } else if timed_out && host_limited {
        "host_budget_timeout"
    } else if timed_out {
        "request_timeout"
    } else {
        response.terminal.unwrap_or("stream_ended")
    };
    let diagnostics = crate::domain::ProbeDiagnostics {
        audio: None,
        method: Some(method),
        top_p: response.top_p,
        kind: kind.into(),
        elapsed_ms: started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64,
        received_bytes: response.received_bytes,
        output_bytes: Some(response.output_bytes()),
        reasoning_bytes: Some(response.reasoning_bytes()),
        partial: kind != "completed",
        budget_ms,
        target_budget_ms: Some(target_window.as_millis().min(u128::from(u64::MAX)) as u64),
        full_window: Some(
            budget_ms
                .is_none_or(|ms| u128::from(ms) >= target_window.as_millis().saturating_sub(500)),
        ),
        failure: None,
    };
    if !preflight && method == DetectionMethod::Audio && !progress.is_cancelled(&job.id) {
        let signal = match &result {
            Ok(Err(e)) => response.audio.or_else(|| audio_fault(e)),
            Ok(Ok(())) if kind == "completed" => response.text().and_then(|text| {
                let reply = text.trim();
                if reply.eq_ignore_ascii_case("AUDIO") {
                    Some(AudioSignal::Accepted)
                } else if reply.eq_ignore_ascii_case("NONE") {
                    Some(AudioSignal::NotDetected)
                } else {
                    None
                }
            }),
            _ => None,
        };
        if let Some(signal) = signal {
            return Ok(ExecutionResult {
                request_id,
                text: None,
                diagnostics: crate::domain::ProbeDiagnostics {
                    audio: Some(signal),
                    kind: "audio".into(),
                    partial: false,
                    ..diagnostics
                },
            });
        }
    }
    if method == DetectionMethod::TopP
        && kind == "completed"
        && !matches!(&result, Ok(Err(_)))
        && !progress.is_cancelled(&job.id)
    {
        return Ok(ExecutionResult {
            request_id,
            text: None,
            diagnostics,
        });
    }
    // Only clean EOF, an output limit, or our own deadline can salvage text.
    // Protocol errors, explicit upstream failures and cancellation stay failures.
    if method == DetectionMethod::Fingerprint
        && (response.terminal.is_some() || timed_out || matches!(&result, Ok(Ok(()))))
        && !progress.is_cancelled(&job.id)
        && let Some(text) = response.text()
    {
        return Ok(ExecutionResult {
            request_id,
            text: Some(text),
            diagnostics,
        });
    }
    let mut schedule_blocked = false;
    let (message, mut kind, permanent, failure) = match result {
        Ok(Err(e)) => {
            let failure = probe_failure(&e);
            let (kind, message, permanent) = classify_error(&e, preflight);
            // A new callback may resolve a fresh host configuration. Never
            // repeat an ambiguous attempt or override a policy denial.
            let (kind, message, permanent) = if !preflight
                && !permanent
                && e.details
                    .as_ref()
                    .is_some_and(|d| d["kind"] == "runtime_configuration_unavailable")
            {
                let not_sent = e.code == ErrorCode::Fault
                    && e.send_state == gateway_plugin_sdk::SendState::NotSent
                    && request_id.is_none()
                    && e.http_status.is_none()
                    && e.response.is_none()
                    && e.details.as_ref().is_some_and(|d| {
                        d.get("provider").is_none()
                            && d.get("engine").is_none()
                            // CPR serializes an absent gateway diagnostic as null.
                            && d["diagnostic"].is_null()
                    })
                    && response.received_bytes == 0;
                if not_sent {
                    (
                        "configuration_not_sent",
                        "宿主配置暂不可用，模型请求未发出",
                        false,
                    )
                } else {
                    (
                        "configuration_unavailable",
                        "宿主配置不可用，停止自动重试",
                        true,
                    )
                }
            } else {
                (kind, message, permanent)
            };
            // A queued account may have crossed a shift boundary. Only a local
            // refusal plus a live, matching account can establish this condition.
            if !preflight
                && kind == "upstream_failure"
                && e.send_state == gateway_plugin_sdk::SendState::NotSent
                && failure.as_ref().is_some_and(|f| {
                    f.classification.as_deref() == Some("no_available_provider")
                        || f.code.as_deref() == Some("no_available_provider")
                })
            {
                let query = url::form_urlencoded::Serializer::new(String::new())
                    .append_pair("accountId", &job.account_id)
                    .finish();
                let uri = format!("/api/admin/accounts/quota?{query}");
                let timeout = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
                let until = parent_deadline.map_or(timeout, |d| d.min(timeout));
                if let Ok(Ok(data)) =
                    tokio::time::timeout_at(until, admin(host, "GET", &uri, None)).await
                {
                    let a = &data["account"];
                    schedule_blocked = a["id"] == job.account_id
                        && matches!(a["scheduleDuty"].as_str(), Some("offDuty" | "quotaReached"));
                }
            }
            (message, kind, permanent, failure)
        }
        Ok(Ok(())) if method == DetectionMethod::Audio => {
            ("未收到明确的音频检测信号", "upstream_failure", false, None)
        }
        Ok(Ok(())) => (
            "模型回答为空或缺少有效正文",
            "upstream_failure",
            false,
            None,
        ),
        _ => ("模型请求超时", "request_timeout", false, None),
    };
    if schedule_blocked {
        kind = "schedule_blocked";
    } else if timed_out && host_limited {
        kind = "host_budget_timeout";
    }
    Err(Box::new(ExecutionError {
        request_id,
        message: if schedule_blocked {
            "非当班或班次额度达限，已跳过检测".into()
        } else if timed_out && host_limited {
            format!(
                "宿主调用预算超时（本次请求窗口约{:.1}秒，正文{:.1}KB，流数据{:.1}KB）",
                budget_ms.unwrap_or_default() as f64 / 1000.0,
                response.output_bytes() as f64 / 1024.0,
                response.received_bytes as f64 / 1024.0
            )
        } else {
            message.into()
        },
        permanent,
        diagnostics: crate::domain::ProbeDiagnostics {
            kind: kind.into(),
            partial: false,
            failure,
            ..diagnostics
        },
    }))
}
/// Accepts Responses JSON, WebSocket messages and complete SSE frames.
/// Terminal snapshots replace deltas so retransmitted text is not counted twice.
#[derive(Default)]
struct StreamResponse {
    audio: Option<AudioSignal>,
    top_p: Option<f64>,
    received_bytes: usize,
    pending: Vec<u8>,
    delta: String,
    output: Option<String>,
    reasoning_delta_bytes: usize,
    reasoning_snapshot_bytes: usize,
    terminal: Option<&'static str>,
}

impl StreamResponse {
    fn wire(&mut self, payload: WirePayload) -> Result<(), PluginFault> {
        match payload {
            WirePayload::Json { data, .. } => {
                self.add_bytes(data.to_string().len() + 8)?;
                self.event(data)
            }
            WirePayload::WebSocket { data, message, .. } => {
                self.add_bytes(message.len())?;
                // RPC v5 preserves native WebSocket messages. The host may also
                // provide a parsed view; decode the complete message otherwise.
                let data = match data {
                    Some(data) => data,
                    None => serde_json::from_slice(&message)
                        .map_err(|_| fault("模型WebSocket JSON无效"))?,
                };
                self.event(data)
            }
            WirePayload::RawSse { frame } => self.sse(&frame),
            _ => Err(fault("模型未返回Responses事件")),
        }
    }

    fn add_bytes(&mut self, bytes: usize) -> Result<(), PluginFault> {
        self.received_bytes += bytes;
        if self.received_bytes > 1024 * 1024 {
            return Err(fault("回答超过1MiB"));
        }
        Ok(())
    }

    fn sse(&mut self, bytes: &[u8]) -> Result<(), PluginFault> {
        self.add_bytes(bytes.len())?;
        self.pending.extend_from_slice(bytes);
        // Scan line endings as bytes: UTF-8 and CRLF may cross read boundaries.
        while let Some(end) = self
            .pending
            .windows(2)
            .position(|w| w == b"\n\n")
            .map(|i| (i, 2))
            .into_iter()
            .chain(
                self.pending
                    .windows(4)
                    .position(|w| w == b"\r\n\r\n")
                    .map(|i| (i, 4)),
            )
            .min_by_key(|(i, _)| *i)
        {
            let frame = self.pending.drain(..end.0 + end.1).collect::<Vec<_>>();
            let frame = std::str::from_utf8(&frame).map_err(|_| fault("流编码无效"))?;
            let data = frame
                .lines()
                .filter_map(|l| l.strip_prefix("data:").map(str::trim_start))
                .collect::<Vec<_>>()
                .join("\n");
            if !data.is_empty() && data != "[DONE]" {
                let value = serde_json::from_str(&data).map_err(|_| fault("模型流JSON无效"))?;
                self.event(value)?;
            }
        }
        Ok(())
    }

    fn event(&mut self, value: Value) -> Result<(), PluginFault> {
        match value["type"].as_str().unwrap_or("") {
            "response.created" => {
                self.top_p = value.pointer("/response/top_p").and_then(Value::as_f64);
            }
            "response.output_text.delta" => {
                self.delta.push_str(value["delta"].as_str().unwrap_or(""));
            }
            "response.reasoning_text.delta" | "response.reasoning_summary_text.delta" => {
                self.reasoning_delta_bytes += value["delta"].as_str().unwrap_or("").len();
            }
            "response.completed" | "response.incomplete" => {
                self.snapshot(&value["response"]);
                if value["type"] == "response.completed" {
                    if value["response"]["status"]
                        .as_str()
                        .is_some_and(|s| s != "completed")
                        || !value["response"]["error"].is_null()
                    {
                        return Err(fault("模型未完整结束 upstream_error"));
                    }
                    self.top_p = value
                        .pointer("/response/top_p")
                        .and_then(Value::as_f64)
                        .or(self.top_p);
                    self.terminal = Some("completed");
                } else if value["response"]["incomplete_details"]["reason"] == "max_output_tokens" {
                    self.terminal = Some("output_limit");
                } else {
                    return Err(fault("模型未完整结束 upstream_error"));
                }
            }
            "response.failed" | "error" => {
                let error = value
                    .get("error")
                    .filter(|e| e.is_object())
                    .or_else(|| value.pointer("/response/error"))
                    .unwrap_or(&value);
                let code = failure_token(&error["code"]);
                self.audio = audio_error(
                    code.as_deref(),
                    error["message"].as_str().unwrap_or_default(),
                );
                let retry_header = |name: &str| {
                    [&error["headers"][name], &value["headers"][name]]
                        .into_iter()
                        .find_map(|v| v.as_u64().or_else(|| v.as_str()?.parse::<u64>().ok()))
                };
                let retry_after_ms = retry_header("retry-after-ms")
                    .or_else(|| retry_header("retry-after")?.checked_mul(1000));
                let mut failure = fault(format!(
                    "模型返回错误 {}",
                    code.as_deref().unwrap_or("upstream_error")
                ));
                failure.details = Some(json!({
                    "kind": if code.as_deref() == Some("server_is_overloaded") { "upstream_unavailable" } else { "upstream_failure" },
                    "code": code,
                    "retry_after_ms": retry_after_ms,
                }));
                return Err(failure);
            }
            _ => {}
        }
        Ok(())
    }

    fn snapshot(&mut self, response: &Value) {
        let mut output = Vec::new();
        let mut reasoning = 0;
        if let Some(items) = response["output"].as_array() {
            for item in items {
                if item["type"] == "reasoning" {
                    for key in ["content", "summary"] {
                        if let Some(parts) = item[key].as_array() {
                            reasoning += parts
                                .iter()
                                .filter_map(|p| p["text"].as_str())
                                .map(str::len)
                                .sum::<usize>();
                        }
                    }
                } else if let Some(parts) = item["content"].as_array() {
                    output.extend(
                        parts
                            .iter()
                            .filter(|p| p["type"] == "output_text")
                            .filter_map(|p| p["text"].as_str()),
                    );
                }
            }
        }
        if !output.is_empty() {
            self.output = Some(output.join("\n"));
        }
        self.reasoning_snapshot_bytes = reasoning;
    }

    fn output_bytes(&self) -> usize {
        self.output.as_ref().unwrap_or(&self.delta).len()
    }

    fn reasoning_bytes(&self) -> usize {
        self.reasoning_delta_bytes
            .max(self.reasoning_snapshot_bytes)
    }

    fn text(&self) -> Option<String> {
        let text = self.output.as_ref().unwrap_or(&self.delta);
        let text = if self.terminal == Some("completed") {
            text.as_str()
        } else {
            // The last integer may be split across tokens (e.g. 35 -> 355).
            // Drop an unterminated numeric suffix before sample validation.
            text.trim_end_matches(char::is_numeric)
        };
        (!text.trim().is_empty()).then(|| text.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_is_read_from_upstream_failure_message() {
        let text = "OpenAI upstream failure: kind=upstream_capacity_unavailable, status=503";
        assert_eq!(message_codes(text), vec![503]);
        assert_eq!(message_codes("statusCode: 429; status=429"), vec![429]);
        assert_eq!(message_codes("status=none"), Vec::<u16>::new());
        assert_eq!(message_codes("status=5030 status=99"), Vec::<u16>::new());
        assert_eq!(message_codes("request 503 failed"), Vec::<u16>::new());
    }

    #[test]
    fn cpr_error_log_entry_matches_status_and_account() {
        // Shape of /api/admin/operations/errors items in CPR 3.39.1.
        let item = json!({
            "id": "req-1", "requestId": "req-1", "kind": "model_request",
            "accountId": "acct-7", "accountName": "worker", "accountEmail": "w@example.com",
            "clientStatusCode": 502, "upstreamStatusCode": 503,
            "providerErrorCode": "server_is_overloaded",
            "requestKind": null, "subagentKind": null,
            "message": "OpenAI upstream failure: kind=upstream_capacity_unavailable, status=503",
            "metadata": {"source": "model_request"}
        });
        let log = parse_request_log(&item).unwrap();
        assert_eq!(log.key, "model_request:req-1");
        assert_eq!(log.account_id.as_deref(), Some("acct-7"));
        assert_eq!(
            log.codes,
            vec![
                TriggerCode::Upstream("server_is_overloaded".into()),
                TriggerCode::Http(503),
                TriggerCode::Http(502)
            ]
        );
        assert_eq!(log.plugin_instance, None);
        // Intermediate failures are ops events: status only in the message.
        let event = json!({
            "id": "evt-9", "requestId": "req-2", "accountId": "acct-8",
            "upstreamStatusCode": null, "providerErrorCode": "server_is_overloaded",
            "message": "OpenAI upstream failure: kind=upstream_capacity_unavailable, status=503",
            "metadata": {"source": "ops_event"}
        });
        let log = parse_request_log(&event).unwrap();
        assert_eq!(log.key, "ops_event:evt-9");
        assert_eq!(log.request_id.as_deref(), Some("req-2"));
        assert_eq!(
            log.codes,
            vec![
                TriggerCode::Upstream("server_is_overloaded".into()),
                TriggerCode::Http(503)
            ]
        );
    }

    #[test]
    fn plugin_requests_and_legacy_usage_fields_are_recognized() {
        let own = json!({"id":"r","accountId":"a","upstreamStatusCode":503,
            "requestKind":"plugin_bound_model","subagentKind":"instance-1"});
        assert_eq!(
            parse_request_log(&own).unwrap().plugin_instance.as_deref(),
            Some("instance-1")
        );
        let legacy = json!({"request_id":"r","account":{"id":"a","name":"n"},"errorCode":"503"});
        let log = parse_request_log(&legacy).unwrap();
        assert_eq!(
            (log.account_id.as_deref(), log.codes),
            (Some("a"), vec![TriggerCode::Http(503)])
        );
        // A provider error code string is not an HTTP status.
        let text = json!({"id":"r","errorCode":"server_is_overloaded"});
        assert_eq!(
            parse_request_log(&text).unwrap().codes,
            vec![TriggerCode::Upstream("server_is_overloaded".into())]
        );
        assert!(parse_request_log(&json!({"accountId":"a"})).is_none());
    }

    #[test]
    fn audio_fault_requires_specific_evidence() {
        let mut error = fault("Invalid upstream request.");
        error.http_status = Some(400);
        error.details = Some(json!({"provider":{"code":"invalid_value"}}));
        assert_eq!(audio_fault(&error), None);
        let bytes = br#"{"error":{"code":"invalid_value","message":"Audio input is not supported by this model."}}"#;
        error.http_status = None;
        error.response = Some(Box::new(gateway_plugin_sdk::FaultResponse {
            status: 400,
            content_type: None,
            headers: vec![],
            body: bytes.to_vec(),
        }));
        assert_eq!(audio_fault(&error), Some(AudioSignal::Unsupported));
        error.response.as_mut().unwrap().status = 403;
        assert_eq!(audio_fault(&error), None);
        error.response = None;
        error.details = Some(json!({"provider":{"code":"audio_too_short"}}));
        assert_eq!(audio_fault(&error), Some(AudioSignal::TooShort));
    }

    #[test]
    fn audio_errors_survive_fragmented_sse_without_exposing_content() {
        let mut response = StreamResponse::default();
        response
            .sse(br#"data: {"type":"error","error":{"code":"invalid_value","message":"Audio "#)
            .unwrap();
        let error = response
            .sse(b"input is not supported by this model.\"}}\n\n")
            .unwrap_err();
        assert_eq!(response.audio, Some(AudioSignal::Unsupported));
        assert!(!error.message.contains("Audio input"));
    }

    #[test]
    fn model_request_pins_account_for_proxy_routing() {
        let request = model_execute_request("account-with-proxy", "", "gpt-6.1-sol");
        let value = serde_json::to_value(request).unwrap();
        assert_eq!(value["account_id"], "account-with-proxy");
        assert_eq!(value["provider"], "openai");
    }

    #[test]
    fn websocket_metadata_and_output_use_native_message_bytes() {
        let mut response = StreamResponse::default();
        let mut bytes = 0;
        for data in [
            json!({"type":"codex.response.metadata","headers":{"x-models-etag":"test"}}),
            json!({"type":"response.output_text.delta","delta":"12,35"}),
            json!({"type":"response.completed","response":{"output":[
                {"content":[{"type":"output_text","text":"12,35"}]}
            ]}}),
        ] {
            let message = serde_json::to_vec_pretty(&data).unwrap();
            bytes += message.len();
            response
                .wire(WirePayload::WebSocket {
                    event: None,
                    data: Some(data),
                    message,
                })
                .unwrap();
        }
        assert_eq!(response.text().as_deref(), Some("12,35"));
        assert_eq!(response.terminal, Some("completed"));
        assert_eq!(response.received_bytes, bytes);
        assert_eq!(response.output_bytes(), 5);
    }

    #[test]
    fn websocket_without_parsed_view_decodes_complete_message() {
        let mut response = StreamResponse::default();
        response
            .wire(WirePayload::WebSocket {
                event: None,
                data: None,
                message: br#"{"type":"response.output_text.delta","delta":"12,35,"}"#.to_vec(),
            })
            .unwrap();
        assert_eq!(response.text().as_deref(), Some("12,35,"));
    }

    #[test]
    fn websocket_rejects_malformed_failed_and_oversized_messages() {
        for message in [
            b"not json".to_vec(),
            br#"{"type":"response.failed"}"#.to_vec(),
            vec![b' '; 1024 * 1024 + 1],
        ] {
            assert!(
                StreamResponse::default()
                    .wire(WirePayload::WebSocket {
                        event: None,
                        data: None,
                        message,
                    })
                    .is_err()
            );
        }
    }

    #[test]
    fn fragmented_sse_counts_utf8_and_ignores_unfinished_frames() {
        let s = "data: {\"type\":\"response.reasoning_text.delta\",\"delta\":\"推理\"}\r\n\r\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"12,35\"}\r\n\r\ndata: {\"type\":";
        let mut response = StreamResponse::default();
        for byte in s.as_bytes() {
            response.sse(&[*byte]).unwrap();
        }
        assert_eq!(response.text().unwrap(), "12,");
        assert_eq!(response.output_bytes(), 5);
        assert_eq!(response.reasoning_bytes(), 6);
        assert_eq!(response.received_bytes, s.len());
    }

    #[test]
    fn completed_snapshot_does_not_double_count_deltas() {
        let mut response = StreamResponse::default();
        response
            .event(json!({"type":"response.output_text.delta","delta":"123"}))
            .unwrap();
        response
            .event(json!({"type":"response.reasoning_summary_text.delta","delta":"思考"}))
            .unwrap();
        response
            .event(json!({"type":"response.completed","response":{"output":[
                {"type":"reasoning","summary":[{"type":"summary_text","text":"思考"}]},
                {"type":"message","content":[{"type":"output_text","text":"123"}]}
            ]}}))
            .unwrap();
        assert_eq!(response.text().unwrap(), "123");
        assert_eq!(response.output_bytes(), 3);
        assert_eq!(response.reasoning_bytes(), 6);
    }

    #[test]
    fn only_output_limit_is_a_salvageable_incomplete_event() {
        let mut response = StreamResponse::default();
        response
            .event(json!({"type":"response.incomplete","response":{
                "incomplete_details":{"reason":"max_output_tokens"},
                "output":[{"content":[{"type":"output_text","text":"12,35"}]}]
            }}))
            .unwrap();
        assert_eq!(response.terminal, Some("output_limit"));
        assert_eq!(response.text().unwrap(), "12,");
        for event in [
            json!({"type":"response.failed"}),
            json!({"type":"error"}),
            json!({"type":"response.incomplete","response":{"incomplete_details":{"reason":"content_filter"}}}),
        ] {
            assert!(StreamResponse::default().event(event).is_err());
        }
        let mut reasoning = StreamResponse::default();
        reasoning
            .event(json!({"type":"response.reasoning_text.delta","delta":"1,2,3,"}))
            .unwrap();
        assert!(reasoning.text().is_none());
    }
}
