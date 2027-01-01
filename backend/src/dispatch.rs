//! Adaptive request window and backoff, adapted from manyou116/cpr-jzjc.
use crate::domain::{Config, ProbeDiagnostics};
use gateway_plugin_sdk::call::queues::QueueSnapshot;

/// A snapshot is advisory, never an admission decision. Account pools and
/// Key counts can describe the same traffic, so do not sum them.
pub fn queue_limit(limit: usize, snapshot: &QueueSnapshot) -> usize {
    let mut high_load = false;
    for counts in snapshot.client_keys.iter().map(|key| key.counts).chain(
        snapshot
            .accounts
            .iter()
            .flat_map(|a| [a.ordinary, a.reserved]),
    ) {
        if counts.waiting.is_some_and(|n| n > 0) {
            return 1;
        }
        high_load |= counts.in_flight.is_some_and(|n| n >= limit);
    }
    if high_load { (limit / 2).max(1) } else { limit }
}

#[derive(Default)]
pub struct Dispatch {
    window: usize,
    successes: usize,
    resume_growth_at: u64,
}

impl Dispatch {
    pub fn limit(&self, cfg: &Config) -> usize {
        let ceiling = cfg.max_concurrency.clamp(1, 16) as usize;
        if !cfg.adaptive_concurrency {
            return ceiling;
        }
        ceiling.min(if self.window == 0 { 4 } else { self.window })
    }

    pub fn observe(&mut self, cfg: &Config, diag: &ProbeDiagnostics, ok: bool, now: u64) {
        if !cfg.adaptive_concurrency {
            return;
        }
        let current = self.limit(cfg);
        // An isolated account quota should not slow the entire pool.
        if diag.failure.as_ref().is_some_and(|f| {
            f.code.as_deref() == Some("insufficient_quota")
                || f.classification.as_deref() == Some("no_available_provider")
        }) {
            return;
        }
        if congested(diag) {
            self.window = (current / 2).max(1).min(cfg.max_concurrency as usize);
            self.successes = 0;
            self.resume_growth_at = now.saturating_add(15_000);
        } else if ok && now >= self.resume_growth_at {
            self.successes += 1;
            if self.successes >= current {
                self.window = (current + 4).min(cfg.max_concurrency as usize);
                self.successes = 0;
            }
        }
    }
}

fn congested(d: &ProbeDiagnostics) -> bool {
    matches!(
        d.kind.as_str(),
        "request_timeout" | "host_budget_timeout" | "key_limited" | "queue_busy"
    ) || d.failure.as_ref().is_some_and(|f| {
        matches!(f.http_status, Some(429 | 503))
            || matches!(
                f.code.as_deref(),
                Some("server_is_overloaded" | "rate_limit_exceeded" | "rate_limit")
            )
            || matches!(
                f.classification.as_deref(),
                Some("rate_limited" | "upstream_capacity_unavailable")
            )
            || f.retry_after_ms.is_some()
    })
}

pub fn retry_ms(d: &ProbeDiagnostics, base: u32, id: &str) -> u64 {
    let delay = u64::from(base) * 1000;
    if !congested(d) {
        return delay;
    }
    let hint = d
        .failure
        .as_ref()
        .and_then(|f| f.retry_after_ms)
        .unwrap_or_default();
    let jitter = id.bytes().fold(0u64, |h, b| (h * 31 + u64::from(b)) % 3000);
    hint.max(delay.max(15_000).saturating_add(jitter))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adaptive_limit_and_server_delay() {
        let mut pool = Dispatch::default();
        let mut cfg = Config {
            detection: crate::domain::DetectionConfig {
                adaptive_concurrency: true,
                max_concurrency: 16,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut d: ProbeDiagnostics = serde_json::from_value(
            serde_json::json!({"kind":"completed","elapsedMs":1,"receivedBytes":2}),
        )
        .unwrap();
        assert_eq!(pool.limit(&cfg), 4);
        for _ in 0..24 {
            pool.observe(&cfg, &d, true, 0);
        }
        assert_eq!(pool.limit(&cfg), 16);
        d.failure = Some(
            serde_json::from_value(serde_json::json!({"httpStatus":429,"retryAfterMs":78000}))
                .unwrap(),
        );
        assert_eq!(retry_ms(&d, 0, "abc"), 78000);
        for target in [8, 4, 2, 1] {
            pool.observe(&cfg, &d, false, 100);
            assert_eq!(pool.limit(&cfg), target);
        }
        d.failure = None;
        for _ in 0..8 {
            pool.observe(&cfg, &d, true, 200);
        }
        assert_eq!(pool.limit(&cfg), 1);
        cfg.max_concurrency = 1;
        assert_eq!(pool.limit(&cfg), 1);
    }
}
