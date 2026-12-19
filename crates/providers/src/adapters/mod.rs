pub mod anthropic;
pub mod gemini;
pub mod nvidia_nim;
pub mod openai_chat;
pub mod openai_responses;
pub mod sse;

use crate::types::{CompletionRequest, CompletionResponse, RetryPolicy, StreamEvent};
use async_trait::async_trait;
use rand::Rng;
use saptri_core::{ModelDescriptor, ProviderConfig, ResearchError, Result};
use saptri_vault::redact_text;
use secrecy::{ExposeSecret, SecretString};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Semaphore};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Default, Clone)]
pub struct ProviderRateSnapshot {
    pub cooldown_until: Option<Instant>,
    pub next_allowed: Option<Instant>,
    pub remaining_tokens: Option<u64>,
    pub remaining_requests: Option<u64>,
}

/// Shared, provider-aware rate-limit & concurrency tracker.
#[derive(Clone, Default)]
pub struct RateLimitTracker {
    states: Arc<Mutex<HashMap<String, ProviderRateSnapshot>>>,
    semaphores: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
    default_concurrency: usize,
    rpm_limit: Option<u32>,
}

impl RateLimitTracker {
    pub fn new(default_concurrency: usize) -> Self {
        Self::with_limits(default_concurrency, None)
    }

    pub fn with_limits(default_concurrency: usize, rpm_limit: Option<u32>) -> Self {
        Self {
            states: Arc::new(Mutex::new(HashMap::new())),
            semaphores: Arc::new(Mutex::new(HashMap::new())),
            default_concurrency: default_concurrency.max(1),
            rpm_limit: rpm_limit.filter(|&r| r > 0),
        }
    }

    /// Reserves the next paced request slot for `provider_id` honoring `rpm_limit`,
    /// `remaining_requests` headers, and active 429 cooldowns.
    pub async fn wait_for_slot(
        &self,
        provider_id: &str,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let base_interval = self
            .rpm_limit
            .map(|rpm| Duration::from_secs_f64(60.0 / rpm as f64));

        let wait_until = {
            let mut map = self.states.lock().expect("ratelimit mutex");
            let entry = map.entry(provider_id.to_string()).or_default();
            let now = Instant::now();
            let mut start_at = entry.cooldown_until.filter(|t| *t > now).unwrap_or(now);

            if let Some(interval) = base_interval {
                let effective = if entry.remaining_requests.is_some_and(|r| r <= 3) {
                    interval.max(Duration::from_secs(3))
                } else {
                    interval
                };
                if let Some(next) = entry.next_allowed {
                    if next > start_at {
                        start_at = next;
                    }
                }
                entry.next_allowed = Some(start_at + effective);
            }

            (start_at > now).then_some(start_at)
        };

        if let Some(target) = wait_until {
            tokio::select! {
                _ = tokio::time::sleep_until(tokio::time::Instant::from_std(target)) => {}
                _ = cancel.cancelled() => return Err(ResearchError::Cancelled),
            }
        }
        Ok(())
    }

    pub fn semaphore_for(&self, provider_id: &str) -> Arc<Semaphore> {
        let mut map = self.semaphores.lock().expect("ratelimit mutex");
        Arc::clone(
            map.entry(provider_id.to_string())
                .or_insert_with(|| Arc::new(Semaphore::new(self.default_concurrency))),
        )
    }

    pub fn cooldown_remaining(&self, provider_id: &str) -> Option<Duration> {
        let map = self.states.lock().expect("ratelimit mutex");
        let state = map.get(provider_id)?;
        let until = state.cooldown_until?;
        let now = Instant::now();
        if until > now {
            Some(until - now)
        } else {
            None
        }
    }

    pub fn record_cooldown(&self, provider_id: &str, delay: Duration) {
        let mut map = self.states.lock().expect("ratelimit mutex");
        let entry = map.entry(provider_id.to_string()).or_default();
        let target = Instant::now() + delay;
        if entry.cooldown_until.map(|u| target > u).unwrap_or(true) {
            entry.cooldown_until = Some(target);
        }
    }

    pub fn update_from_headers(&self, provider_id: &str, headers: &reqwest::header::HeaderMap) {
        let rem_tokens = headers
            .get("x-ratelimit-remaining-tokens")
            .or_else(|| headers.get("anthropic-ratelimit-tokens-remaining"))
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok());

        let rem_reqs = headers
            .get("x-ratelimit-remaining-requests")
            .or_else(|| headers.get("anthropic-ratelimit-requests-remaining"))
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok());

        let mut map = self.states.lock().expect("ratelimit mutex");
        let entry = map.entry(provider_id.to_string()).or_default();
        if rem_tokens.is_some() {
            entry.remaining_tokens = rem_tokens;
        }
        if rem_reqs.is_some() {
            entry.remaining_requests = rem_reqs;
        }
    }

    pub fn snapshot(&self, provider_id: &str) -> Option<ProviderRateSnapshot> {
        let map = self.states.lock().expect("ratelimit mutex");
        map.get(provider_id).cloned()
    }
}

#[derive(Clone)]
pub struct ProviderCallContext {
    pub config: ProviderConfig,
    pub api_key: Option<SecretString>,
    pub client: reqwest::Client,
    pub retry: RetryPolicy,
    pub rate_limiter: RateLimitTracker,
}

impl ProviderCallContext {
    pub fn sanitize_error(&self, text: &str) -> String {
        if let Some(ref key) = self.api_key {
            redact_text(text, &[key])
        } else {
            text.to_string()
        }
    }

    pub fn bearer_header(&self) -> Result<String> {
        let key = self.api_key.as_ref().ok_or_else(|| {
            ResearchError::Config(format!(
                "missing API key for provider '{}' (configure via /connect or env var)",
                self.config.id
            ))
        })?;
        Ok(format!("Bearer {}", key.expose_secret()))
    }
}

#[async_trait]
pub trait ModelProvider: Send + Sync {
    async fn test_credentials(
        &self,
        ctx: &ProviderCallContext,
        cancel: CancellationToken,
    ) -> Result<String>;

    async fn discover_models(
        &self,
        ctx: &ProviderCallContext,
        cancel: CancellationToken,
    ) -> Result<Vec<ModelDescriptor>>;

    async fn stream_complete(
        &self,
        ctx: &ProviderCallContext,
        req: &CompletionRequest,
        tx: mpsc::Sender<Result<StreamEvent>>,
        cancel: CancellationToken,
    ) -> Result<CompletionResponse>;
}

/// Parses `Retry-After` or Go-style `x-ratelimit-reset-*` header values (`"5"`, `"6.5s"`, `"1m2s"`, `"500ms"`).
pub fn parse_retry_duration(raw: &str) -> Option<Duration> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    if let Ok(secs) = s.parse::<f64>() {
        if secs.is_finite() && secs >= 0.0 {
            return Some(Duration::from_secs_f64(secs));
        }
    }
    // Parse composite duration like "1m12.5s" or "500ms"
    let mut total_ms = 0f64;
    let mut num_buf = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() || c == '.' {
            num_buf.push(c);
            continue;
        }
        if num_buf.is_empty() {
            continue;
        }
        let val: f64 = num_buf.parse().ok()?;
        num_buf.clear();
        if c == 'm' && chars.peek() == Some(&'s') {
            chars.next();
            total_ms += val;
        } else if c == 'm' {
            total_ms += val * 60_000.0;
        } else if c == 's' {
            total_ms += val * 1000.0;
        } else if c == 'h' {
            total_ms += val * 3_600_000.0;
        }
    }
    if total_ms > 0.0 {
        Some(Duration::from_millis(total_ms.ceil() as u64))
    } else {
        None
    }
}

fn extract_retry_delay_from_headers(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    if let Some(ra) = headers.get("retry-after").and_then(|v| v.to_str().ok()) {
        if let Some(d) = parse_retry_duration(ra) {
            return Some(d);
        }
    }
    for key in [
        "x-ratelimit-reset-tokens",
        "x-ratelimit-reset-requests",
        "anthropic-ratelimit-tokens-reset",
    ] {
        if let Some(val) = headers.get(key).and_then(|v| v.to_str().ok()) {
            if let Some(d) = parse_retry_duration(val) {
                return Some(d);
            }
        }
    }
    None
}

fn with_jitter(base: Duration, max_cap: Duration) -> Duration {
    let factor: f64 = rand::thread_rng().gen_range(0.75..=1.25);
    let jittered = Duration::from_secs_f64((base.as_secs_f64() * factor).max(0.1));
    jittered.min(max_cap)
}

pub(crate) async fn send_with_retry<F, Fut>(
    ctx: &ProviderCallContext,
    cancel: &CancellationToken,
    mut build_and_send: F,
) -> Result<reqwest::Response>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = std::result::Result<reqwest::Response, reqwest::Error>>,
{
    let sem = ctx.rate_limiter.semaphore_for(&ctx.config.id);
    let _permit = tokio::select! {
        _ = cancel.cancelled() => return Err(ResearchError::Cancelled),
        p = sem.acquire() => p.map_err(|_| ResearchError::Cancelled)?,
    };

    let mut attempt = 0usize;
    let mut backoff = ctx.retry.initial_backoff;

    loop {
        if cancel.is_cancelled() {
            return Err(ResearchError::Cancelled);
        }

        if let Some(wait) = ctx.rate_limiter.cooldown_remaining(&ctx.config.id) {
            let capped_wait = wait.min(ctx.retry.max_backoff);
            tokio::select! {
                _ = cancel.cancelled() => return Err(ResearchError::Cancelled),
                _ = tokio::time::sleep(capped_wait) => {}
            }
        }

        let res = tokio::select! {
            _ = cancel.cancelled() => return Err(ResearchError::Cancelled),
            r = build_and_send() => r,
        };

        match res {
            Ok(resp) => {
                ctx.rate_limiter
                    .update_from_headers(&ctx.config.id, resp.headers());
                let status = resp.status();
                if status.is_success() {
                    return Ok(resp);
                }

                let code = status.as_u16();
                let header_delay = extract_retry_delay_from_headers(resp.headers());
                let retryable = code == 429 || code == 408 || code >= 500;
                let raw_body = resp.text().await.unwrap_or_default();
                let safe_body = ctx.sanitize_error(&raw_body);
                let trimmed_body: String = safe_body.chars().take(500).collect();

                if retryable && attempt < ctx.retry.max_retries {
                    attempt += 1;
                    let delay = match (code, header_delay) {
                        (429, Some(hd)) => hd.min(ctx.retry.max_backoff),
                        _ => with_jitter(backoff, ctx.retry.max_backoff),
                    };
                    if code == 429 {
                        ctx.rate_limiter.record_cooldown(&ctx.config.id, delay);
                    }
                    tokio::select! {
                        _ = cancel.cancelled() => return Err(ResearchError::Cancelled),
                        _ = tokio::time::sleep(delay) => {}
                    }
                    backoff = (backoff * 2).min(ctx.retry.max_backoff);
                    continue;
                }

                if code == 429 {
                    let retry_secs = header_delay.map(|d| d.as_secs().max(1));
                    return Err(ResearchError::RateLimited {
                        provider: ctx.config.id.clone(),
                        retry_after_secs: retry_secs,
                        message: trimmed_body,
                    });
                }

                return Err(ResearchError::Provider {
                    provider: ctx.config.id.clone(),
                    message: format!("HTTP {code}: {trimmed_body}"),
                    status: Some(code),
                    retryable,
                });
            }
            Err(err) => {
                let retryable = err.is_timeout() || err.is_connect() || err.is_request();
                let mut detail = err.to_string();
                let mut src = std::error::Error::source(&err);
                while let Some(cause) = src {
                    detail.push_str(&format!(": {cause}"));
                    src = cause.source();
                }
                let safe_msg = ctx.sanitize_error(&detail);
                if retryable && attempt < ctx.retry.max_retries {
                    attempt += 1;
                    let delay = with_jitter(backoff, ctx.retry.max_backoff);
                    tokio::select! {
                        _ = cancel.cancelled() => return Err(ResearchError::Cancelled),
                        _ = tokio::time::sleep(delay) => {}
                    }
                    backoff = (backoff * 2).min(ctx.retry.max_backoff);
                    continue;
                }
                return Err(ResearchError::Provider {
                    provider: ctx.config.id.clone(),
                    message: safe_msg,
                    status: None,
                    retryable,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_retry_after_and_rate_limit_durations() {
        assert_eq!(parse_retry_duration("5"), Some(Duration::from_secs(5)));
        assert_eq!(
            parse_retry_duration("6.5s"),
            Some(Duration::from_millis(6500))
        );
        assert_eq!(
            parse_retry_duration("1m12s"),
            Some(Duration::from_secs(72))
        );
        assert_eq!(
            parse_retry_duration("500ms"),
            Some(Duration::from_millis(500))
        );
        assert_eq!(parse_retry_duration(""), None);
    }

    #[tokio::test]
    async fn wait_for_slot_paces_requests_by_rpm_and_respects_cancel() {
        // 600 RPM => 100ms spacing between slots
        let tracker = RateLimitTracker::with_limits(2, Some(600));
        let cancel = CancellationToken::new();

        let t0 = Instant::now();
        tracker.wait_for_slot("p1", &cancel).await.unwrap();
        tracker.wait_for_slot("p1", &cancel).await.unwrap();
        assert!(t0.elapsed() >= Duration::from_millis(85));

        // Pre-cancelled token aborts immediately
        let cancelled = CancellationToken::new();
        cancelled.cancel();
        let err = tracker.wait_for_slot("p1", &cancelled).await.unwrap_err();
        assert!(matches!(err, ResearchError::Cancelled));
    }
}
