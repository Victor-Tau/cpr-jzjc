use chrono::{Duration, Timelike, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// 旧版按天保留的固定值，仅为兼容旧配置与导入文件而保留，不再参与清理。
pub const HISTORY_RETENTION_DAYS: u32 = 3;
/// 每个账户默认保留的最近检测记录数。
pub const DEFAULT_RETENTION_PER_ACCOUNT: u32 = 10;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Filter {
    pub plan: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plans: Vec<String>,
    pub status: String,
    pub group: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
    pub keyword: String,
}

// Older schedules stored one plan and one group. A populated list takes precedence.
fn selections<'a>(values: &'a [String], legacy: &'a String) -> &'a [String] {
    if values.is_empty() && !legacy.is_empty() {
        std::slice::from_ref(legacy)
    } else {
        values
    }
}

fn validate_scope(label: &str, plans: &[String], groups: &[String]) -> Result<(), String> {
    if plans.len() > 100 || plans.iter().any(|p| p.trim().is_empty() || p.len() > 64) {
        return Err(format!(
            "{label}订阅类型最多100项，且每项不能为空或超过64字符"
        ));
    }
    if groups.iter().any(|id| {
        id.is_empty() || id.len() > 128 || id.chars().any(|c| c.is_whitespace() || c.is_control())
    }) {
        return Err(format!("{label}分组 ID 无效"));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Schedule {
    pub enabled: bool,
    pub kind: String,
    pub interval_minutes: u32,
    pub time: String,
    pub timezone: String,
    pub scope: String,
    pub account_ids: Vec<String>,
    pub filter: Filter,
}
impl Schedule {
    /// Saving a migrated or reordered selection should not postpone the next run.
    pub fn normalized(&self) -> Self {
        let mut schedule = self.clone();
        let f = &mut schedule.filter;
        for (values, legacy) in [(&mut f.plans, &mut f.plan), (&mut f.groups, &mut f.group)] {
            *values = selections(values, legacy).to_vec();
            legacy.clear();
            values.sort_unstable();
            values.dedup();
        }
        schedule
    }
}
impl Default for Schedule {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: "interval".into(),
            interval_minutes: 1440,
            time: "03:00".into(),
            timezone: "UTC".into(),
            scope: "filter".into(),
            account_ids: vec![],
            filter: Filter::default(),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestRejectedAction {
    Continue,
    Disable,
}

/// How a scored round is judged degraded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DegradeRule {
    /// The top candidate is on the degraded-model list.
    #[default]
    DegradedModel,
    /// The top candidate differs from the requested (alias-mapped) target model.
    TargetMismatch,
}

/// How an account is checked during a detection round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetectionMethod {
    /// Use lm-detector challenge responses and the active fingerprint bank.
    #[default]
    Fingerprint,
    /// Check audio support on the fixed Astra model.
    Audio,
    /// Read the upstream sampling value from a dedicated Astra text request.
    TopP,
}

pub const ASTRA_MODEL: &str = "gpt-6.3-astra";

impl DetectionMethod {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fingerprint => "指纹检测",
            Self::Audio => "音频检测",
            Self::TopP => "top_p 检测",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Config {
    #[serde(flatten)]
    pub detection: DetectionConfig,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub schedules: Vec<Plan>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub review_schedule_actions: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trigger_paused: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passive: Option<crate::passive::Settings>,
    /// Request-log error codes that should enqueue an immediate detection.
    pub trigger_error_codes: Vec<TriggerCode>,
    pub trigger_plans: Vec<String>,
    pub trigger_groups: Vec<String>,
    // Read the old log settings once, without enabling them for other sources.
    #[serde(skip_serializing)]
    pub trigger_pending_group_id: String,
    #[serde(skip_serializing)]
    pub trigger_auto_restore: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub review_test_group: bool,
    /// Minimum minutes between passive or log-triggered checks of one account.
    #[serde(default = "default_trigger_cooldown")]
    pub trigger_cooldown_minutes: u32,
    /// Legacy (<1.15) field, kept so old configs and exports still parse.
    pub retention_days: u32,
    /// Number of most recent detection records kept for each account.
    #[serde(default = "default_retention_per_account")]
    pub retention_per_account: u32,
    pub schedule: Schedule,
    pub auto_check_updates: bool,
    pub update_interval_hours: u32,
    pub mirror_prefix: String,
    /// Submit manual checks without the confirmation dialog. Omitted when off so
    /// older versions, which reject unknown fields, can still read the state.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skip_detect_confirm: bool,
    /// Manual return destination is independent of a detection job's policy.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub manual_restore_original: bool,
}
// Retain the flat configuration wire format used by existing backups and reports.
impl std::ops::Deref for Config {
    type Target = DetectionConfig;
    fn deref(&self) -> &DetectionConfig {
        &self.detection
    }
}
impl std::ops::DerefMut for Config {
    fn deref_mut(&mut self) -> &mut DetectionConfig {
        &mut self.detection
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Plan {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub priority: u32,
    pub schedule: Schedule,
    // Read old state and backups only. Never write or execute a plan override.
    #[serde(default, rename = "detection", skip_serializing)]
    legacy_detection: Option<DetectionConfig>,
    #[serde(default, rename = "autoRestore", skip_serializing)]
    legacy_auto_restore: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct DetectionConfig {
    pub request_model: String,
    pub key_id: String,
    pub temperature: Option<f64>,
    pub reasoning_effort: String,
    pub max_output_tokens: u32,
    pub timeout_seconds: u64,
    pub degraded_models: Vec<String>,
    #[serde(default)]
    pub detection_method: DetectionMethod,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub detection_methods: Vec<DetectionMethod>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmation_method: Option<DetectionMethod>,
    #[serde(default)]
    pub degrade_rule: DegradeRule,
    /// The only group used by the "移回正常" action; empty disables it.
    #[serde(default)]
    pub normal_group_id: String,
    /// Set instead of `normal_group_id` when two or more groups are selected.
    /// Omitted otherwise so older versions, which reject unknown fields, can
    /// still read the state.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub normal_group_ids: Vec<String>,
    pub aliases: BTreeMap<String, String>,
    pub low_confidence_percent: f64,
    pub degraded_percent: f64,
    pub confirmation_rounds: u32,
    pub low_confidence_retries: u32,
    pub failure_retries: u32,
    pub request_rejected_action: RequestRejectedAction,
    pub retry_delay_seconds: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub move_before_detection: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pending_group_id: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub auto_restore: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub restore_original: bool,
    pub auto_disable: bool,
    pub auto_move_group: bool,
    pub target_group_id: String,
    #[serde(default = "default_max_concurrency")]
    pub max_concurrency: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adaptive_concurrency: bool,
    /// lm-detector challenges per round (1–3). Three valid replies give a calibrated confidence; fewer give a
    /// ranking only.
    #[serde(default = "default_challenges_per_round")]
    pub challenges_per_round: u32,
}
fn default_challenges_per_round() -> u32 {
    1
}
fn default_max_concurrency() -> u32 {
    4
}
fn default_retention_per_account() -> u32 {
    DEFAULT_RETENTION_PER_ACCOUNT
}
fn default_trigger_cooldown() -> u32 {
    30
}
impl Default for DetectionConfig {
    fn default() -> Self {
        Self {
            request_model: "gpt-6.1-sol".into(),
            key_id: String::new(),
            temperature: None,
            reasoning_effort: "low".into(),
            max_output_tokens: 4096,
            timeout_seconds: 120,
            degraded_models: vec!["gpt-5.6-luna".into()],
            detection_method: DetectionMethod::Fingerprint,
            detection_methods: vec![],
            confirmation_method: None,
            degrade_rule: DegradeRule::DegradedModel,
            normal_group_id: String::new(),
            normal_group_ids: vec![],
            aliases: BTreeMap::new(),
            low_confidence_percent: 20.0,
            degraded_percent: 90.0,
            confirmation_rounds: 1,
            low_confidence_retries: 1,
            failure_retries: 4,
            request_rejected_action: RequestRejectedAction::Continue,
            retry_delay_seconds: 10,
            move_before_detection: false,
            pending_group_id: String::new(),
            auto_restore: false,
            restore_original: false,
            auto_disable: false,
            auto_move_group: false,
            target_group_id: String::new(),
            max_concurrency: 4,
            adaptive_concurrency: false,
            challenges_per_round: default_challenges_per_round(),
        }
    }
}
impl DetectionConfig {
    pub fn methods(&self) -> &[DetectionMethod] {
        if self.detection_methods.is_empty() {
            std::slice::from_ref(&self.detection_method)
        } else {
            &self.detection_methods
        }
    }

    pub fn uses_fingerprint(&self) -> bool {
        self.methods().contains(&DetectionMethod::Fingerprint)
            || self.confirmation_method == Some(DetectionMethod::Fingerprint)
    }

    pub fn uses_top_p(&self) -> bool {
        self.methods().contains(&DetectionMethod::TopP)
            || self.confirmation_method == Some(DetectionMethod::TopP)
    }

    fn retire_legacy_top_p(&mut self) -> bool {
        if self.detection_method != DetectionMethod::TopP && !self.uses_top_p() {
            return false;
        }
        let mut active = self
            .methods()
            .iter()
            .copied()
            .filter(|m| *m != DetectionMethod::TopP)
            .collect::<Vec<_>>();
        self.detection_method = active.first().copied().unwrap_or_default();
        if active.len() < 2 {
            active.clear();
        }
        self.detection_methods = active;
        if self.confirmation_method == Some(DetectionMethod::TopP) {
            self.confirmation_method = None;
        }
        // A weaker combination must not inherit automatic account changes.
        self.auto_disable = false;
        self.auto_move_group = false;
        self.request_rejected_action = RequestRejectedAction::Continue;
        if self.uses_fingerprint() && self.degraded_models.is_empty() {
            self.degraded_models = Self::default().degraded_models;
        }
        true
    }

    pub fn keep_legacy_method(&mut self) -> bool {
        let changed = !self.detection_methods.is_empty()
            || self.confirmation_method.is_some()
            || self.detection_method == DetectionMethod::TopP;
        self.detection_method = self
            .methods()
            .iter()
            .copied()
            .find(|method| *method != DetectionMethod::TopP)
            .unwrap_or_default();
        self.detection_methods.clear();
        self.confirmation_method = None;
        changed
    }

    /// Groups an account joins when it is moved back to normal.
    pub fn normal_groups(&self) -> &[String] {
        selections(&self.normal_group_ids, &self.normal_group_id)
    }
    fn set_normal_groups(&mut self, mut ids: Vec<String>) {
        if ids.len() > 1 {
            self.normal_group_id.clear();
            self.normal_group_ids = ids;
        } else {
            self.normal_group_id = ids.pop().unwrap_or_default();
            self.normal_group_ids.clear();
        }
    }
    /// Removes duplicates and stores a single selection in the legacy field.
    pub fn normalize_normal_groups(&mut self) {
        let mut seen = BTreeSet::new();
        let mut ids = self.normal_groups().to_vec();
        ids.retain(|id| seen.insert(id.clone()));
        self.set_normal_groups(ids);
    }
    /// Downgrade preparation: older versions only know one normal group.
    pub fn keep_first_normal_group(&mut self) {
        let ids = self.normal_groups().iter().take(1).cloned().collect();
        self.set_normal_groups(ids);
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            detection: DetectionConfig::default(),
            schedules: vec![],
            review_schedule_actions: false,
            trigger_paused: false,
            passive: Some(Default::default()),
            trigger_error_codes: vec![TriggerCode::Upstream("server_is_overloaded".into())],
            trigger_plans: vec![],
            trigger_groups: vec![],
            trigger_pending_group_id: String::new(),
            trigger_auto_restore: false,
            review_test_group: false,
            trigger_cooldown_minutes: default_trigger_cooldown(),
            retention_days: HISTORY_RETENTION_DAYS,
            retention_per_account: DEFAULT_RETENTION_PER_ACCOUNT,
            schedule: Schedule::default(),
            auto_check_updates: false,
            update_interval_hours: 24,
            mirror_prefix: String::new(),
            skip_detect_confirm: false,
            manual_restore_original: false,
        }
    }
}
impl Config {
    /// Only persisted state and imported backups may contain the retired selector.
    pub fn strip_legacy_mode(value: &mut serde_json::Value) -> bool {
        let Some(fields) = value.as_object_mut() else {
            return false;
        };
        fields.remove("audioProbe");
        // Do not turn a legacy WS subscription into a new metered rule.
        fields.remove("triggerWs");
        // v3.0.0 observed passively without spending tokens. Never enable
        // metered rechecks just because the legacy observer was enabled.
        if let Some(p) = fields.get_mut("passive").and_then(|p| p.as_object_mut())
            && (p.contains_key("mode")
                || p.contains_key("degradedThreshold")
                || p.contains_key("restrictOnDegraded"))
        {
            let sample_only = p.remove("mode").is_some_and(|v| v == "top_p");
            p.remove("degradedThreshold");
            p.remove("restrictOnDegraded");
            p.insert("enabled".into(), false.into());
            p.entry("rules").or_insert_with(|| {
                serde_json::json!(crate::passive::Settings::upgrade(sample_only).rules)
            });
        }
        if let Some(plans) = fields.get_mut("schedules").and_then(|v| v.as_array_mut()) {
            for plan in plans {
                if let Some(d) = plan.get_mut("detection").and_then(|v| v.as_object_mut()) {
                    d.remove("audioProbe");
                }
            }
        }
        let retired = match fields.get("detectionMode").and_then(|v| v.as_str()) {
            Some("fingerprint") => false,
            Some("effort_injection") => true,
            _ => return false,
        };
        fields.remove("detectionMode");
        retired
    }

    pub fn passive_settings(&self) -> crate::passive::Settings {
        let mut settings = self.passive.clone().unwrap_or_default();
        settings.enabled &= !self.trigger_paused;
        settings
    }

    pub fn migrate_passive(&mut self, had_settings: bool) {
        // Only pre-3.0 configurations need the original one-time migration.
        if had_settings {
            return;
        }
        let global = self.detection.retire_legacy_top_p();
        if global {
            // Preserve configured triggers for review.
            self.trigger_paused = self.passive.as_ref().is_some_and(|p| p.enabled)
                || !self.trigger_error_codes.is_empty();
            self.auto_restore = false;
            self.move_before_detection = false;
            self.schedule.enabled = false;
        }
        let mut migrated = global;
        for plan in &mut self.schedules {
            if global
                || plan
                    .legacy_detection
                    .as_mut()
                    .is_some_and(DetectionConfig::retire_legacy_top_p)
            {
                plan.schedule.enabled = false;
                plan.legacy_auto_restore = false;
                migrated = true;
            }
        }
        self.passive = Some(crate::passive::Settings::upgrade(migrated));
    }

    pub fn migrate_schedule(&mut self) {
        let mut review = !self.trigger_pending_group_id.is_empty() || self.trigger_auto_restore;
        if !self.trigger_pending_group_id.is_empty() {
            self.detection.pending_group_id = std::mem::take(&mut self.trigger_pending_group_id);
        }
        self.trigger_auto_restore = false;
        for plan in &mut self.schedules {
            self.review_schedule_actions |= plan.legacy_detection.take().is_some();
            review |= std::mem::take(&mut plan.legacy_auto_restore);
        }
        if review {
            self.review_test_group = true;
            self.move_before_detection = false;
            self.auto_restore = false;
        }
        if self.schedules.is_empty() && self.schedule != Schedule::default() {
            self.schedules.push(Plan {
                id: "legacy".into(),
                name: "默认定时计划".into(),
                priority: 0,
                schedule: std::mem::take(&mut self.schedule),
                legacy_detection: None,
                legacy_auto_restore: false,
            });
        }
    }
    pub fn validate(&self, model_ids: &[String]) -> Result<(), String> {
        self.validate_detection(model_ids)?;
        self.validate_schedule(&self.schedule)?;
        if !self.schedules.is_empty() && self.schedule != Schedule::default() {
            return Err("不能同时提交旧计划与多计划".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        for p in &self.schedules {
            if p.id.is_empty()
                || p.id.len() > 64
                || !p
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                || !ids.insert(&p.id)
            {
                return Err("定时计划 ID 无效或重复".into());
            }
            if p.name.trim().is_empty()
                || p.name.chars().count() > 64
                || p.name.chars().any(char::is_control)
            {
                return Err("计划名称应为 1–64 个字符".into());
            }
            self.validate_schedule(&p.schedule)
                .map_err(|e| format!("{}：{e}", p.name))?;
        }
        Ok(())
    }
    fn validate_detection(&self, model_ids: &[String]) -> Result<(), String> {
        if self.target_group_id.len() > 128
            || self.target_group_id.chars().any(char::is_whitespace)
            || self.target_group_id.chars().any(char::is_control)
            || (self.auto_move_group && self.target_group_id.is_empty())
        {
            return Err("开启降智移组前请选择目标分组".into());
        }
        if (self.move_before_detection && self.pending_group_id.is_empty())
            || self.pending_group_id.len() > 128
            || self
                .pending_group_id
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err("请选择有效的待测试分组".into());
        }
        let normal = self.normal_groups();
        if self.auto_restore && !self.move_before_detection {
            return Err("自动移回需要先启用检测前移入待测试分组".into());
        }
        if self.auto_restore
            && !self.restore_original
            && (normal.is_empty()
                || normal.contains(&self.pending_group_id)
                || normal.contains(&self.target_group_id))
        {
            return Err(
                "自动移回需要选择待测试分组和正常分组，正常分组须与待测试、降智目标分组不同".into(),
            );
        }
        if normal.len() > 100
            || normal.iter().any(|id| {
                id.is_empty()
                    || id.len() > 128
                    || id.chars().any(|c| c.is_whitespace() || c.is_control())
            })
        {
            return Err("正常分组无效".into());
        }
        if self.request_model.trim().is_empty()
            || self.request_model.len() > 128
            || self.key_id.len() > 128
        {
            return Err("请求模型或Key无效".into());
        }
        if self
            .temperature
            .is_some_and(|v| !v.is_finite() || !(0.0..=2.0).contains(&v))
        {
            return Err("temperature须为0至2或留空".into());
        }
        if !["", "none", "minimal", "low", "medium", "high", "xhigh"]
            .contains(&self.reasoning_effort.as_str())
        {
            return Err("推理强度无效".into());
        }
        if !(512..=16384).contains(&self.max_output_tokens) {
            return Err("输出上限须为512至16384".into());
        }
        if !self.low_confidence_percent.is_finite()
            || !self.degraded_percent.is_finite()
            || !(0.0..=100.0).contains(&self.low_confidence_percent)
            || !(0.0..=100.0).contains(&self.degraded_percent)
            || self.low_confidence_percent > self.degraded_percent
        {
            return Err("概率阈值须为0至100，低置信度阈值不能高于降智阈值".into());
        }
        if !(1..=5).contains(&self.confirmation_rounds)
            || self.low_confidence_retries > 5
            || self.retry_delay_seconds > 3600
        {
            return Err("确认轮数须为1至5，低置信度复测预算0至5，等待至多3600秒".into());
        }
        if !(1..=100).contains(&self.retention_per_account) {
            return Err("每个账户保留的检测记录数须为1至100".into());
        }
        if self.failure_retries > 99 {
            return Err("失败后重试次数须为0至99".into());
        }
        if !(1..=3).contains(&self.challenges_per_round) {
            return Err("每轮挑战数须为1至3".into());
        }
        if !(1..=16).contains(&self.max_concurrency) {
            return Err("并行检测数须为1至16".into());
        }
        if let Some(p) = &self.passive {
            p.validate()?;
            if p.enabled && self.key_id.is_empty() {
                return Err("启用被动检测前请选择主动检测的计量 Key".into());
            }
            validate_scope("被动检测", &p.plans, &p.groups)?;
        }
        if self.methods().len() > 3
            || self
                .methods()
                .iter()
                .enumerate()
                .any(|(i, method)| self.methods()[..i].contains(method))
        {
            return Err("检测方法最多三种，且不可重复".into());
        }
        if (self.uses_fingerprint()
            && self.degrade_rule == DegradeRule::DegradedModel
            && self.degraded_models.is_empty())
            || self.degraded_models.len() > 128
            || self.aliases.len() > 64
        {
            return Err("请配置1至128个降级模型，别名最多64条".into());
        }
        if self.trigger_error_codes.len() > 32
            || self.trigger_error_codes.iter().any(|code| !code.is_valid())
        {
            return Err("请求日志触发支持 100–599 的 HTTP 状态码或上游错误码，最多 32 项".into());
        }
        if self.trigger_cooldown_minutes > 1440 {
            return Err("日志触发冷却时间须为0至1440分钟".into());
        }
        validate_scope("日志触发", &self.trigger_plans, &self.trigger_groups)?;
        if self.uses_fingerprint() {
            let mut referenced = self.degraded_models.iter().chain(self.aliases.values());
            if let Some(missing) = referenced.find(|m| !model_ids.contains(m)) {
                return Err(format!("当前指纹库不存在模型：{missing}"));
            }
            if self.degrade_rule == DegradeRule::TargetMismatch {
                let target = self.canonical(&self.request_model);
                if !model_ids.iter().any(|m| m == target) {
                    return Err(format!(
                        "按目标模型判定时，请求模型须在当前指纹库内：{target} 不在库中，请在别名中映射到库内模型"
                    ));
                }
            }
        }
        if self.aliases.keys().any(|k| k.is_empty() || k.len() > 128) {
            return Err("别名名称无效".into());
        }
        if !(1..=720).contains(&self.update_interval_hours) {
            return Err("更新检查间隔须为1至720小时".into());
        }
        if !self.mirror_prefix.is_empty() {
            let u = url::Url::parse(&self.mirror_prefix).map_err(|_| "镜像前缀须为HTTPS地址")?;
            if u.scheme() != "https"
                || !u.username().is_empty()
                || u.password().is_some()
                || u.query().is_some()
                || u.fragment().is_some()
            {
                return Err("镜像前缀须为无认证、查询或片段的HTTPS地址".into());
            }
        }
        Ok(())
    }
    fn validate_schedule(&self, s: &Schedule) -> Result<(), String> {
        if !["interval", "daily"].contains(&s.kind.as_str())
            || !["filter", "ids"].contains(&s.scope.as_str())
            || !(1..=43200).contains(&s.interval_minutes)
            || s.account_ids.len() > 1000
        {
            return Err("定时方式、范围或间隔无效".into());
        }
        s.timezone.parse::<Tz>().map_err(|_| "IANA时区无效")?;
        parse_time(&s.time)?;
        if s.enabled && self.key_id.is_empty() {
            return Err("开启定时检测前请选择计量Key".into());
        }
        if s.enabled && s.scope == "ids" && s.account_ids.is_empty() {
            return Err("请指定定时检测账户".into());
        }
        validate_scope("定时", &s.filter.plans, &s.filter.groups)
    }
    pub fn canonical<'a>(&'a self, model: &'a str) -> &'a str {
        self.aliases.get(model).map(String::as_str).unwrap_or(model)
    }
}

fn parse_time(time: &str) -> Result<(u32, u32), String> {
    let (h, m) = time.split_once(':').ok_or("每日时间须为HH:MM")?;
    let (h, m): (u32, u32) = (
        h.parse().map_err(|_| "时间无效")?,
        m.parse().map_err(|_| "时间无效")?,
    );
    if h > 23 || m > 59 {
        return Err("时间无效".into());
    }
    Ok((h, m))
}
pub fn next_due(s: &Schedule, after_ms: u64) -> u64 {
    if s.kind == "interval" {
        return after_ms + u64::from(s.interval_minutes) * 60000;
    }
    let tz = s.timezone.parse::<Tz>().unwrap_or(chrono_tz::UTC);
    let after = chrono::DateTime::from_timestamp_millis(after_ms as i64).unwrap_or_else(Utc::now);
    let local = after.with_timezone(&tz);
    let (h, m) = parse_time(&s.time).unwrap_or((3, 0));
    // Iterate instants, not wall times: skipped DST minutes run at the first valid minute after them.
    let mut cursor =
        after.with_second(0).unwrap().with_nanosecond(0).unwrap() + Duration::minutes(1);
    for _ in 0..3000 {
        let t = cursor.with_timezone(&tz);
        if (t.date_naive() == local.date_naive() && (local.hour(), local.minute()) < (h, m)
            || t.date_naive() > local.date_naive())
            && (t.hour(), t.minute()) >= (h, m)
        {
            return cursor.timestamp_millis() as u64;
        }
        cursor += Duration::minutes(1);
    }
    after_ms + 86400000
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub name: String,
    pub email: Option<String>,
    pub provider: String,
    pub enabled: bool,
    pub status: String,
    pub plan_type: Option<String>,
    pub groups: Vec<Group>,
    pub supported: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule_duty: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
}
impl Account {
    pub fn schedule_blocked(&self) -> bool {
        matches!(
            self.schedule_duty.as_deref(),
            Some("offDuty" | "quotaReached")
        )
    }
    pub fn matches_scope(&self, plans: &[String], groups: &[String]) -> bool {
        let plan = self
            .plan_type
            .as_deref()
            .filter(|p| !p.is_empty())
            .unwrap_or("unknown");
        (plans.is_empty() || plans.iter().any(|p| plan.eq_ignore_ascii_case(p)))
            && (groups.is_empty()
                || groups.iter().any(|id| {
                    if id == "__ungrouped__" {
                        self.groups.is_empty()
                    } else {
                        self.groups.iter().any(|g| g.id == *id)
                    }
                }))
    }

    pub fn matches(&self, f: &Filter) -> bool {
        self.matches_scope(
            selections(&f.plans, &f.plan),
            selections(&f.groups, &f.group),
        ) && (f.status.is_empty()
            || if f.status == "disabled" {
                !self.enabled
            } else {
                self.enabled && self.status == f.status
            })
            && (f.keyword.trim().is_empty()
                || format!(
                    "{} {} {}",
                    self.name,
                    self.email.as_deref().unwrap_or(""),
                    self.id
                )
                .to_lowercase()
                .contains(&f.keyword.trim().to_lowercase()))
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub authentication_kind: String,
    pub upstream_user_id: Option<String>,
    pub upstream_account_id: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Challenge {
    pub id: String,
    pub prompt: String,
    #[serde(rename = "expected_count")]
    pub expected_count: u32,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub numbers: Vec<u32>,
    pub expected_count: u32,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Candidate {
    pub model: String,
    pub label: String,
    pub family: String,
    /// Calibrated closed-set probability; `None` for a ranking-only (partial) round.
    pub probability: Option<f64>,
    /// lm-detector ranking score; absent in records scored by the former ModelTrace engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Family {
    pub family: String,
    pub display_name: String,
    pub probability: f64,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Score {
    pub prediction: String,
    /// Calibrated probability of the top candidate; `None` when fewer than three replies were scored.
    pub probability: Option<f64>,
    pub results: Vec<Candidate>,
    pub families: serde_json::Value,
    /// lm-detector decision: scored, partial, unscorable or not_model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ranking_score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_outputs: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioSignal {
    Unsupported,
    TooShort,
    Accepted,
    NotDetected,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Round {
    pub number: u32,
    pub verdict: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<AudioSignal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<DetectionMethod>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirmation: bool,
    pub score: Option<Score>,
    pub finished_at: u64,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    pub request_id: Option<String>,
    pub at: u64,
    pub error: Option<String>,
    #[serde(default)]
    pub diagnostics: Option<ProbeDiagnostics>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeFailure {
    pub classification: Option<String>,
    pub code: Option<String>,
    pub retry_after_ms: Option<u64>,
    pub http_status: Option<u16>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeDiagnostics {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<AudioSignal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<DetectionMethod>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f64>,
    pub kind: String,
    pub elapsed_ms: u64,
    pub received_bytes: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_bytes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_bytes: Option<usize>,
    #[serde(default)]
    pub partial: bool,
    pub budget_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_budget_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_window: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<ProbeFailure>,
}
/// 收到的结果先持久化；校验和评分可以在后续回调重放，不重发模型请求。
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeOutcome {
    pub challenge_id: String,
    pub expected_count: u32,
    pub attempt: u32,
    pub at: u64,
    pub request_id: Option<String>,
    pub text: Option<String>,
    pub error: Option<String>,
    pub permanent: bool,
    pub diagnostics: ProbeDiagnostics,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanSnapshot {
    pub id: String,
    pub name: String,
    // Only jobs already submitted by older versions carry a plan-specific rule.
    #[serde(
        default,
        rename = "autoRestore",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub legacy_auto_restore: bool,
    pub original_groups: Vec<String>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    /// A job snapshot has no passive settings to distinguish it from a pre-3.0 job.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active_top_p: bool,
    pub account_id: String,
    pub account_name: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<PlanSnapshot>,
    pub status: String,
    pub verdict: String,
    pub message: String,
    pub created_at: u64,
    pub finished_at: Option<u64>,
    pub next_at: u64,
    pub config: Config,
    pub bank_hash: Option<String>,
    pub bank_commit: Option<String>,
    pub engine_commit: String,
    pub identity: Option<Identity>,
    pub rounds: Vec<Round>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub method_results: Vec<MethodResult>,
    pub samples: Vec<Sample>,
    pub challenges: Vec<Challenge>,
    pub attempts: Vec<Attempt>,
    pub round_attempts: u32,
    pub consecutive: u32,
    pub low_retries_used: u32,
    pub pending_probe: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_outcome: Option<ProbeOutcome>,
    pub disable_state: String,
    #[serde(default)]
    pub disable_error: Option<String>,
    #[serde(default = "no_action")]
    pub group_state: String,
    #[serde(default)]
    pub group_error: Option<String>,
    #[serde(default)]
    pub trigger_group_verified: bool,
    /// None means no trusted snapshot. An empty list means ungrouped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_group_ids: Option<Vec<String>>,
    /// Log entry or passive observation that enqueued this job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<TriggerSource>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MethodResult {
    pub method: DetectionMethod,
    pub verdict: String,
    pub confirmation: bool,
    pub message: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerSource {
    pub code: TriggerCode,
    pub request_id: Option<String>,
    pub message: Option<String>,
    pub observed_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TriggerCode {
    Http(u16),
    Upstream(String),
}

impl TriggerCode {
    pub fn upstream(code: &str) -> Option<Self> {
        Self::valid_upstream(code).then(|| Self::Upstream(code.to_owned()))
    }

    fn is_valid(&self) -> bool {
        match self {
            Self::Http(code) => (100..=599).contains(code),
            Self::Upstream(code) => Self::valid_upstream(code),
        }
    }

    fn valid_upstream(code: &str) -> bool {
        code.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && code.len() <= 96
            && code
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
    }
}

impl std::fmt::Display for TriggerCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Http(code) => write!(f, "{code}"),
            Self::Upstream(code) => f.write_str(code),
        }
    }
}

fn no_action() -> String {
    "none".into()
}
impl Job {
    pub fn has_method_workflow(&self) -> bool {
        self.config.methods().len() > 1 || self.config.confirmation_method.is_some()
    }

    pub fn confirming_method(&self) -> bool {
        self.method_results.len() == self.config.methods().len()
            && self.config.confirmation_method.is_some()
    }

    pub fn current_method(&self) -> DetectionMethod {
        self.config
            .methods()
            .get(self.method_results.len())
            .copied()
            .or(self.config.confirmation_method)
            .unwrap_or(self.config.methods()[0])
    }

    pub fn has_primary_hit(&self) -> bool {
        self.method_results
            .iter()
            .any(|result| !result.confirmation && result.verdict == "degraded")
    }

    pub fn method_verdict(&self) -> &'static str {
        if self.has_primary_hit() {
            if self.config.confirmation_method.is_none()
                || self
                    .method_results
                    .iter()
                    .any(|result| result.confirmation && result.verdict == "degraded")
            {
                "degraded"
            } else {
                "inconclusive"
            }
        } else if self
            .method_results
            .iter()
            .all(|result| result.verdict == "no_match")
        {
            "no_match"
        } else {
            "inconclusive"
        }
    }

    pub fn from_stored(mut value: serde_json::Value, now: u64) -> serde_json::Result<Self> {
        let retired = value
            .get_mut("config")
            .is_some_and(Config::strip_legacy_mode);
        let mut job: Self = serde_json::from_value(value)?;
        // Preserve the submitted log job's snapshot. Instance migration must
        // never copy this opt-in to a new job.
        if job.source == "error_code" && !job.config.trigger_pending_group_id.is_empty() {
            job.config.detection.pending_group_id =
                std::mem::take(&mut job.config.trigger_pending_group_id);
            job.config.move_before_detection = true;
            job.config.detection.auto_restore = job.config.trigger_auto_restore;
        }
        // Passive settings belong to the instance, never to an active probe.
        // Config's new-instance default must not change a restored snapshot.
        job.config.passive = None;
        if retired
            || job.config.reasoning_effort == "disabled"
            || (!job.active_top_p && job.config.uses_top_p())
        {
            if job.active() {
                job.finish(
                    "interrupted",
                    "inconclusive",
                    "旧版检测已停止，请重新进行模型指纹检测",
                    now,
                );
            }
            if job.actions_pending() {
                for state in [&mut job.disable_state, &mut job.group_state] {
                    if matches!(state.as_str(), "pending" | "attempting") {
                        *state = "cancelled".into();
                    }
                }
                job.action_message();
                job.message.push_str("；旧版检测的待处理操作已取消");
            }
        }
        Ok(job)
    }

    pub fn can_disable(&self) -> bool {
        self.verdict == "degraded"
            || (self.status == "failed"
                && matches!(
                    self.config.request_rejected_action,
                    RequestRejectedAction::Disable
                )
                && self.attempts.last().is_some_and(|a| {
                    a.diagnostics
                        .as_ref()
                        .is_some_and(|d| d.kind == "account_auth_failed")
                }))
    }
    pub fn actions_pending(&self) -> bool {
        [&self.disable_state, &self.group_state]
            .iter()
            .any(|s| ["pending", "attempting"].contains(&s.as_str()))
    }
    pub fn should_restore_group(&self) -> bool {
        ((self.trigger_group_verified && self.config.auto_restore)
            || (self.source == "schedule"
                && self.plan.as_ref().is_some_and(|p| p.legacy_auto_restore)))
            && self.status == "completed"
            && self.verdict == "no_match"
    }
    pub fn action_message(&mut self) {
        let restore = self.should_restore_group();
        let mut parts = vec![if self.status == "failed" {
            format!(
                "检测失败：{}",
                self.attempts
                    .last()
                    .and_then(|a| a.error.as_deref())
                    .unwrap_or("请求被拒绝")
            )
        } else if restore {
            "未降智".to_string()
        } else {
            "已确认降智".to_string()
        }];
        let (waiting, moved, failed) = if restore && self.config.restore_original {
            ("等待移回原分组", "已移回原分组", "移回原分组失败")
        } else if restore {
            ("等待移回正常分组", "已移回正常分组", "移回正常分组失败")
        } else {
            ("等待移入指定分组", "已移入指定分组", "移组失败")
        };
        for (state, pending, done, failed, error) in [
            (
                &self.disable_state,
                "等待关闭调度",
                "已关闭账户调度",
                "关闭调度失败",
                &self.disable_error,
            ),
            (&self.group_state, waiting, moved, failed, &self.group_error),
        ] {
            match state.as_str() {
                "pending" | "attempting" => parts.push(pending.into()),
                "disabled" | "moved" => parts.push(done.into()),
                "failed" => parts.push(format!(
                    "{failed}：{}",
                    error.as_deref().unwrap_or("请检查宿主状态后重试")
                )),
                _ => {}
            }
        }
        self.message = parts.join("；");
    }
    pub fn active(&self) -> bool {
        ["queued", "running"].contains(&self.status.as_str())
    }
    pub fn waiting_for_retry(&self) -> bool {
        self.active()
            && self.round_attempts > 0
            && !self.pending_probe
            && self.pending_outcome.is_none()
            && self.attempts.last().is_some_and(|a| a.error.is_some())
    }
    pub fn finish(&mut self, status: &str, verdict: &str, message: impl Into<String>, now: u64) {
        self.status = status.into();
        self.verdict = verdict.into();
        self.message = message.into();
        self.finished_at = Some(now);
        self.pending_probe = false;
        self.pending_outcome = None;
        self.samples.clear();
        self.challenges.clear();
    }
    pub fn finish_detection(&mut self, verdict: &str, message: impl Into<String>, now: u64) {
        self.finish("completed", verdict, message, now);
        if verdict == "degraded" {
            if self.config.auto_disable {
                self.disable_state = "pending".into();
            }
            if self.config.auto_move_group {
                self.group_state = "pending".into();
            }
            self.action_message();
        } else if self.should_restore_group() {
            self.group_state = "pending".into();
            self.action_message();
        }
    }
    /// Whether every challenge of the current round has a validated sample.
    pub fn round_ready(&self) -> bool {
        !self.challenges.is_empty() && self.samples.len() >= self.challenges.len()
    }
    pub fn confirm_hit(&mut self, hit: bool) -> &'static str {
        if !hit {
            self.consecutive = 0;
            return "no_match";
        }
        self.consecutive += 1;
        if self.consecutive >= self.config.confirmation_rounds {
            "degraded"
        } else {
            "suspected"
        }
    }
    pub fn classify(&mut self, score: &Score) -> &'static str {
        // No ranking (not like a model reply / unscorable): retest within the low-confidence budget.
        if score.results.is_empty() || score.prediction.is_empty() {
            self.consecutive = 0;
            return "low_confidence";
        }
        let cfg = &self.config;
        let degraded_top = match cfg.degrade_rule {
            DegradeRule::DegradedModel => {
                let exempt = cfg
                    .degraded_models
                    .iter()
                    .any(|m| m == cfg.canonical(&cfg.request_model));
                !exempt && cfg.degraded_models.contains(&score.prediction)
            }
            DegradeRule::TargetMismatch => score.prediction != cfg.canonical(&cfg.request_model),
        };
        let Some(probability) = score.probability else {
            // Ranking-only round (fewer than three replies): upstream gives no confidence, so the
            // top candidate and the consecutive-round confirmation decide alone.
            return self.confirm_hit(degraded_top);
        };
        if probability * 100.0 < cfg.low_confidence_percent {
            self.consecutive = 0;
            return "low_confidence";
        }
        if probability * 100.0 < cfg.degraded_percent {
            self.consecutive = 0;
            return "inconclusive";
        }
        self.confirm_hit(degraded_top)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    pub fn job() -> Job {
        serde_json::from_value(serde_json::json!({"id":"j","accountId":"a","accountName":"a","source":"manual","status":"running","verdict":"","message":"","createdAt":0,"finishedAt":null,"nextAt":0,"config":Config::default(),"bankHash":null,"bankCommit":null,"engineCommit":"x","identity":null,"rounds":[],"samples":[],"challenges":[],"attempts":[],"roundAttempts":0,"consecutive":0,"lowRetriesUsed":0,"pendingProbe":false,"disableState":"none"})).unwrap()
    }
    fn score(model: &str, p: f64) -> Score {
        Score {
            probability: Some(p),
            ..ranking(model)
        }
    }
    fn ranking(model: &str) -> Score {
        Score {
            prediction: model.into(),
            probability: None,
            results: vec![Candidate {
                model: model.into(),
                label: model.into(),
                family: "x".into(),
                probability: None,
                score: Some(1.0),
            }],
            families: serde_json::json!([]),
            decision: None,
            ranking_score: None,
            used_outputs: None,
            method: None,
            reason: None,
        }
    }
    #[test]
    fn ranking_only_rounds_use_top_candidate_and_confirmation() {
        let mut j = job();
        j.config.confirmation_rounds = 2;
        assert_eq!(j.classify(&ranking("gpt-5.6-luna")), "suspected");
        assert_eq!(j.classify(&ranking("gpt-5.6-luna")), "degraded");
        assert_eq!(j.classify(&ranking("gpt-6-sol")), "no_match");
        assert_eq!(j.consecutive, 0);
        let mut empty = ranking("");
        empty.results.clear();
        assert_eq!(j.classify(&empty), "low_confidence");
    }
    #[test]
    fn target_mismatch_rule() {
        let mut j = job();
        j.config.degrade_rule = DegradeRule::TargetMismatch;
        j.config.request_model = "my-sol".into();
        j.config.aliases.insert("my-sol".into(), "gpt-6-sol".into());
        j.config.degraded_models.clear();
        assert_eq!(j.classify(&ranking("gpt-6-sol")), "no_match");
        assert_eq!(j.classify(&ranking("claude-haiku-4.5")), "degraded");
        assert_eq!(j.classify(&score("gpt-6-sol", 0.95)), "no_match");
        assert_eq!(j.classify(&score("gpt-5.6-luna", 0.95)), "degraded");
        assert_eq!(j.classify(&score("gpt-5.6-luna", 0.5)), "inconclusive");
        let ids = vec!["gpt-6-sol".to_string()];
        assert!(j.config.validate(&ids).is_ok());
        j.config.aliases.clear();
        assert!(j.config.validate(&ids).unwrap_err().contains("my-sol"));
        j.config.degrade_rule = DegradeRule::DegradedModel;
        assert!(j.config.validate(&ids).is_err()); // the degraded-model rule needs a list
    }
    #[test]
    fn legacy_scores_still_parse() {
        let s: Score = serde_json::from_value(serde_json::json!({"prediction":"a","probability":0.5,"results":[{"model":"a","label":"a","family":"f","probability":0.5}],"families":[]})).unwrap();
        assert_eq!(s.probability, Some(0.5));
        assert_eq!(s.results[0].probability, Some(0.5));
        let mut cfg = serde_json::to_value(Config::default()).unwrap();
        for key in [
            "challengesPerRound",
            "degradeRule",
            "normalGroupId",
            "detectionMethod",
        ] {
            cfg.as_object_mut().unwrap().remove(key);
        }
        let cfg = serde_json::from_value::<Config>(cfg).unwrap();
        assert_eq!(cfg.challenges_per_round, 1);
        assert_eq!(cfg.degrade_rule, DegradeRule::DegradedModel);
        assert_eq!(cfg.detection_method, DetectionMethod::Fingerprint);
        assert!(cfg.normal_group_id.is_empty());
    }
    #[test]
    fn thresholds_and_confirmation() {
        let mut j = job();
        j.config.low_confidence_percent = 60.0;
        j.config.degraded_percent = 80.0;
        j.config.confirmation_rounds = 3;
        assert_eq!(j.classify(&score("gpt-5.6-luna", 0.599)), "low_confidence");
        assert_eq!(j.classify(&score("gpt-5.6-luna", 0.60)), "inconclusive");
        assert_eq!(j.classify(&score("gpt-5.6-luna", 0.80)), "suspected");
        assert_eq!(j.classify(&score("gpt-5.6-luna", 0.90)), "suspected");
        assert_eq!(j.classify(&score("gpt-5.6-luna", 0.95)), "degraded");
        assert_eq!(j.classify(&score("gpt-6-sol", 0.95)), "no_match");
        assert_eq!(j.consecutive, 0);
    }
    #[test]
    fn request_log_error_codes_are_bounded() {
        let mut cfg = Config::default();
        let models = vec!["gpt-5.6-luna".to_string(), "gpt-6.1-sol".to_string()];
        cfg.trigger_error_codes =
            serde_json::from_value(serde_json::json!([503, "server_is_overloaded"])).unwrap();
        assert!(cfg.validate(&models).is_ok());
        cfg.trigger_error_codes = vec![TriggerCode::Upstream("invalid code".into())];
        assert!(cfg.validate(&models).is_err());
        cfg.trigger_error_codes = vec![TriggerCode::Http(99)];
        assert!(cfg.validate(&models).is_err());
        cfg.trigger_error_codes = vec![TriggerCode::Http(600)];
        assert!(cfg.validate(&models).is_err());
        cfg.trigger_error_codes = vec![TriggerCode::Http(503)];
        cfg.trigger_cooldown_minutes = 1441;
        assert!(cfg.validate(&models).is_err());
        cfg.trigger_cooldown_minutes = 0;
        assert!(cfg.validate(&models).is_ok());
    }
    #[test]
    fn audio_detection_does_not_require_fingerprint_models() {
        let cfg = Config {
            detection: DetectionConfig {
                detection_method: DetectionMethod::Audio,
                degraded_models: vec![],
                degrade_rule: DegradeRule::TargetMismatch,
                ..DetectionConfig::default()
            },
            ..Config::default()
        };
        assert!(cfg.validate(&[]).is_ok());
    }
    #[test]
    fn configs_saved_before_trigger_cooldown_get_default() {
        let mut value = serde_json::to_value(Config::default()).unwrap();
        value
            .as_object_mut()
            .unwrap()
            .remove("triggerCooldownMinutes");
        let cfg: Config = serde_json::from_value(value).unwrap();
        assert_eq!(cfg.trigger_cooldown_minutes, 30);
    }
    #[test]
    fn failure_retry_settings_validate_and_default_for_old_configs() {
        let mut value = serde_json::to_value(Config::default()).unwrap();
        for field in ["failureRetries", "requestRejectedAction"] {
            value.as_object_mut().unwrap().remove(field);
        }
        let mut cfg: Config = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(cfg.failure_retries, 4);
        assert!(matches!(
            cfg.request_rejected_action,
            RequestRejectedAction::Continue
        ));
        let models = vec!["gpt-5.6-luna".to_string()];
        for retries in [0, 99] {
            cfg.failure_retries = retries;
            assert!(cfg.validate(&models).is_ok());
        }
        cfg.failure_retries = 100;
        assert!(cfg.validate(&models).is_err());
        for retries in [serde_json::json!(-1), serde_json::json!(1.5)] {
            value["failureRetries"] = retries;
            assert!(serde_json::from_value::<Config>(value.clone()).is_err());
        }
        value["failureRetries"] = serde_json::json!(0);
        value["requestRejectedAction"] = serde_json::json!("unknown");
        assert!(serde_json::from_value::<Config>(value).is_err());
    }
    #[test]
    fn v14_defaults_and_legacy_records() {
        let mut j = job(); // A 1.3 record without group/action error fields.
        assert_eq!(j.group_state, "none");
        assert!(!j.actions_pending());
        assert_eq!(j.config.low_confidence_retries, 1);
        assert_eq!(j.config.retry_delay_seconds, 10);
        assert_eq!(j.config.retention_days, HISTORY_RETENTION_DAYS);
        assert_eq!(
            j.config.retention_per_account,
            DEFAULT_RETENTION_PER_ACCOUNT
        );
        assert!(!j.config.auto_move_group);
        assert_eq!(j.classify(&score("gpt-5.6-luna", 0.199)), "low_confidence");
        assert_eq!(j.classify(&score("gpt-5.6-luna", 0.20)), "inconclusive");
        assert_eq!(j.classify(&score("gpt-5.6-luna", 0.899)), "inconclusive");
        assert_eq!(j.classify(&score("gpt-5.6-luna", 0.90)), "degraded");
    }
    #[test]
    fn request_alias_exemption() {
        let mut j = job();
        j.config
            .aliases
            .insert("my-luna".into(), "gpt-5.6-luna".into());
        j.config.request_model = "my-luna".into();
        assert_eq!(j.classify(&score("gpt-5.6-luna", 1.0)), "no_match");
    }
    #[test]
    fn legacy_scope_and_reordered_selections_keep_the_same_schedule() {
        let cfg: Config = serde_json::from_value(serde_json::json!({
            "schedule": {"filter": {"group": "g1", "plan": "pro"}}
        }))
        .unwrap();
        assert!(cfg.trigger_plans.is_empty() && cfg.trigger_groups.is_empty());
        let mut schedule = Schedule::default();
        schedule.filter.groups = vec!["g1".into()];
        schedule.filter.plans = vec!["pro".into()];
        assert_eq!(cfg.schedule.normalized(), schedule.normalized());
        schedule.filter.groups.push("__ungrouped__".into());
        assert_ne!(cfg.schedule.normalized(), schedule.normalized());
        let mut reordered = schedule.clone();
        reordered.filter.groups.reverse();
        assert_eq!(schedule.normalized(), reordered.normalized());
    }

    #[test]
    fn invalid_scope_selections_are_rejected() {
        let models = ["gpt-5.6-luna".into()];
        let mut cfg = Config::default();
        cfg.trigger_plans.push(" ".into());
        assert!(
            cfg.validate(&models)
                .unwrap_err()
                .contains("日志触发订阅类型")
        );
        cfg.trigger_plans.clear();
        cfg.trigger_groups.push("".into());
        assert!(cfg.validate(&models).unwrap_err().contains("日志触发分组"));
        cfg.trigger_groups.clear();
        cfg.schedule.filter.groups.push("g".repeat(129));
        assert!(cfg.validate(&models).unwrap_err().contains("定时分组"));
    }

    #[test]
    fn schedule_plan_filter_supports_multiple_and_legacy_plan() {
        let account = Account {
            id: "a".into(),
            name: "a".into(),
            email: None,
            provider: "openai".into(),
            enabled: true,
            status: "normal".into(),
            plan_type: Some("pro".into()),
            groups: vec![],
            supported: true,
            schedule_duty: None,
        };
        let mut f = Filter::default();
        assert!(account.matches(&f));
        f.plan = "plus".into();
        assert!(!account.matches(&f));
        f.plan = "PRO".into();
        assert!(account.matches(&f));
        f.plans = vec!["free".into(), "pro".into()];
        assert!(account.matches(&f));
        f.plan = "plus".into();
        assert!(account.matches(&f)); // Multi-select values replace the legacy single value.
        f.plans = vec!["free".into()];
        assert!(!account.matches(&f));
        let mut c = Config::default();
        c.schedule.filter.plans = vec!["".into()];
        assert!(
            c.validate(&["gpt-5.6-luna".into()])
                .unwrap_err()
                .contains("定时订阅类型")
        );
    }
    #[test]
    fn daily_dst_and_interval() {
        let s = Schedule::default();
        assert_eq!(next_due(&s, 1000), 86401000);
        let s = Schedule {
            kind: "daily".into(),
            timezone: "America/Los_Angeles".into(),
            time: "02:30".into(),
            ..s
        };
        let now = Utc
            .with_ymd_and_hms(2026, 3, 8, 9, 0, 0)
            .unwrap()
            .timestamp_millis() as u64;
        assert_eq!(
            next_due(&s, now),
            Utc.with_ymd_and_hms(2026, 3, 8, 10, 0, 0)
                .unwrap()
                .timestamp_millis() as u64
        );
        let s = Schedule {
            time: "01:30".into(),
            ..s
        };
        let now = Utc
            .with_ymd_and_hms(2026, 11, 1, 8, 30, 0)
            .unwrap()
            .timestamp_millis() as u64;
        assert_eq!(
            next_due(&s, now),
            Utc.with_ymd_and_hms(2026, 11, 2, 9, 30, 0)
                .unwrap()
                .timestamp_millis() as u64
        );
    }

    #[test]
    fn skip_detect_confirm_is_omitted_when_off() {
        let off = serde_json::to_value(Config::default()).unwrap();
        assert!(off.get("skipDetectConfirm").is_none());
        assert!(
            !serde_json::from_value::<Config>(off)
                .unwrap()
                .skip_detect_confirm
        );
        let on = serde_json::to_value(Config {
            skip_detect_confirm: true,
            ..Config::default()
        })
        .unwrap();
        assert_eq!(on["skipDetectConfirm"], true);
        assert!(
            serde_json::from_value::<Config>(on)
                .unwrap()
                .skip_detect_confirm
        );
    }
}
