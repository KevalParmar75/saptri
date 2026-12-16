use async_trait::async_trait;
use chrono::Utc;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchStatus {
    Success,
    Empty,
    Partial,
    Error,
}

impl SearchStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Success => "SUCCESS",
            Self::Empty => "EMPTY",
            Self::Partial => "PARTIAL",
            Self::Error => "ERROR",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchProviderTier {
    /// Free zero-key general web search engines (DuckDuckGo, Mojeek, self-hosted SearXNG, custom).
    Web,
    /// Specialized reference/encyclopedia/forum sources (Wikipedia, HN Algolia).
    Reference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchScope {
    GeneralWeb,
    Reference,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchErrorKind {
    NotConfigured,
    AuthFailed,
    RateLimited,
    ProviderError,
    Timeout,
    InvalidResponse,
    ParseError,
}

impl SearchErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotConfigured => "not_configured",
            Self::AuthFailed => "auth_failed",
            Self::RateLimited => "rate_limited",
            Self::ProviderError => "provider_error",
            Self::Timeout => "timeout",
            Self::InvalidResponse => "invalid_response",
            Self::ParseError => "parse_error",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "not_configured" => Self::NotConfigured,
            "auth_failed" => Self::AuthFailed,
            "rate_limited" => Self::RateLimited,
            "timeout" => Self::Timeout,
            "invalid_response" => Self::InvalidResponse,
            "parse_error" => Self::ParseError,
            _ => Self::ProviderError,
        }
    }

    pub fn is_retryable(self) -> bool {
        matches!(self, Self::Timeout | Self::ProviderError)
    }
}

#[derive(Debug, Clone)]
pub struct SearchError {
    pub kind: SearchErrorKind,
    pub message: String,
    pub http_status: Option<u16>,
}

impl SearchError {
    pub fn new(kind: SearchErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            http_status: None,
        }
    }

    pub fn with_status(kind: SearchErrorKind, status: u16, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            http_status: Some(status),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SearchResultItem {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub source_provider: String,
    pub retrieved_at: String,
}

impl SearchResultItem {
    pub fn new(
        title: impl Into<String>,
        url: impl Into<String>,
        snippet: impl Into<String>,
        source_provider: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            url: url.into(),
            snippet: snippet.into(),
            source_provider: source_provider.into(),
            retrieved_at: Utc::now().to_rfc3339(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SearchDiagnostic {
    pub provider: String,
    pub outcome: String,
    pub detail: String,
    pub results_count: usize,
}

#[derive(Debug, Clone)]
pub enum SearchOutcome {
    Success {
        providers: Vec<String>,
        results: Vec<SearchResultItem>,
        diagnostics: Vec<SearchDiagnostic>,
    },
    Partial {
        providers: Vec<String>,
        results: Vec<SearchResultItem>,
        diagnostics: Vec<SearchDiagnostic>,
    },
    Empty {
        providers: Vec<String>,
        diagnostics: Vec<SearchDiagnostic>,
    },
    Error {
        diagnostics: Vec<SearchDiagnostic>,
    },
}

impl SearchOutcome {
    pub fn status(&self) -> SearchStatus {
        match self {
            Self::Success { .. } => SearchStatus::Success,
            Self::Partial { .. } => SearchStatus::Partial,
            Self::Empty { .. } => SearchStatus::Empty,
            Self::Error { .. } => SearchStatus::Error,
        }
    }

    pub fn diagnostics(&self) -> &[SearchDiagnostic] {
        match self {
            Self::Success { diagnostics, .. }
            | Self::Partial { diagnostics, .. }
            | Self::Empty { diagnostics, .. }
            | Self::Error { diagnostics } => diagnostics,
        }
    }

    pub fn providers_used(&self) -> &[String] {
        match self {
            Self::Success { providers, .. }
            | Self::Partial { providers, .. }
            | Self::Empty { providers, .. } => providers,
            Self::Error { .. } => &[],
        }
    }

    pub fn format_diagnostics(&self) -> String {
        self.diagnostics()
            .iter()
            .map(|d| {
                format!(
                    "- {}: {} (results={}) - {}",
                    d.provider, d.outcome, d.results_count, d.detail
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub fn canonicalize_url(raw: &str) -> String {
    let trimmed = raw.trim();
    let Ok(mut parsed) = url::Url::parse(trimmed) else {
        return trimmed.trim_end_matches('/').to_ascii_lowercase();
    };
    let scheme = parsed.scheme().to_ascii_lowercase();
    let _ = parsed.set_scheme(&scheme);
    parsed.set_fragment(None);

    let mut pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| {
            let kl = k.to_ascii_lowercase();
            !(kl.starts_with("utm_")
                || matches!(
                    kl.as_str(),
                    "fbclid" | "gclid" | "mc_cid" | "mc_eid" | "igshid" | "ref" | "ref_src"
                ))
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if pairs.is_empty() {
        parsed.set_query(None);
    } else {
        pairs.sort();
        parsed.query_pairs_mut().clear().extend_pairs(pairs);
    }

    if let Some(host) = parsed.host_str().map(|h| h.to_ascii_lowercase()) {
        let clean_host = host.strip_prefix("www.").unwrap_or(&host).to_string();
        let _ = parsed.set_host(Some(&clean_host));
    }

    let path = parsed.path().to_string();
    if path.len() > 1 && path.ends_with('/') {
        let trimmed_path = path.trim_end_matches('/').to_string();
        parsed.set_path(&trimmed_path);
    }
    parsed.to_string()
}

pub fn deduplicate_search_results(
    items: Vec<SearchResultItem>,
    max_results: usize,
) -> Vec<SearchResultItem> {
    let mut seen = HashSet::new();
    let mut deduped = Vec::new();
    for item in items {
        let key = canonicalize_url(&item.url);
        if key.is_empty() || !seen.insert(key) {
            continue;
        }
        deduped.push(item);
        if deduped.len() >= max_results {
            break;
        }
    }
    deduped
}

#[async_trait]
pub trait SearchBackend: Send + Sync {
    fn id(&self) -> &str;
    fn tier(&self) -> SearchProviderTier {
        match self.id() {
            "wikipedia" | "hn_algolia" => SearchProviderTier::Reference,
            _ => SearchProviderTier::Web,
        }
    }
    fn is_configured(&self) -> bool {
        true
    }
    async fn search(
        &self,
        query: &str,
        max_results: usize,
    ) -> std::result::Result<Vec<SearchResultItem>, SearchError>;
}

#[derive(Debug, Clone)]
pub struct SearchRequestOptions {
    pub preferred_provider: Option<String>,
    pub scope: SearchScope,
    pub include_reference_fallbacks: bool,
    pub max_provider_retries: usize,
    pub disabled_providers: HashSet<String>,
}

impl Default for SearchRequestOptions {
    fn default() -> Self {
        Self {
            preferred_provider: None,
            scope: SearchScope::GeneralWeb,
            include_reference_fallbacks: false,
            max_provider_retries: 0,
            disabled_providers: HashSet::new(),
        }
    }
}

pub struct SearchRouter {
    backends: Vec<Arc<dyn SearchBackend>>,
    default_include_reference_fallbacks: bool,
    default_max_provider_retries: usize,
}

impl SearchRouter {
    pub fn new(backends: Vec<Arc<dyn SearchBackend>>) -> Self {
        Self {
            backends,
            default_include_reference_fallbacks: false,
            default_max_provider_retries: 0,
        }
    }

    pub fn with_config(
        backends: Vec<Arc<dyn SearchBackend>>,
        include_reference_fallbacks: bool,
        max_provider_retries: usize,
    ) -> Self {
        Self {
            backends,
            default_include_reference_fallbacks: include_reference_fallbacks,
            default_max_provider_retries: max_provider_retries,
        }
    }

    pub fn backend_status_summary(&self) -> Vec<(String, SearchProviderTier, bool)> {
        self.backends
            .iter()
            .map(|b| (b.id().to_string(), b.tier(), b.is_configured()))
            .collect()
    }

    pub async fn search(&self, query: &str, max_results: usize) -> SearchOutcome {
        self.search_with_options(
            query,
            max_results,
            SearchRequestOptions {
                include_reference_fallbacks: self.default_include_reference_fallbacks,
                max_provider_retries: self.default_max_provider_retries,
                ..Default::default()
            },
        )
        .await
    }

    pub async fn search_with_options(
        &self,
        query: &str,
        max_results: usize,
        opts: SearchRequestOptions,
    ) -> SearchOutcome {
        let mut diagnostics = Vec::new();
        let mut collected_results = Vec::new();
        let mut succeeded_providers = Vec::new();
        let mut operational_failures = 0usize;
        let mut empty_providers = Vec::new();

        for backend in &self.backends {
            let id = backend.id().to_string();

            if opts.disabled_providers.contains(&id) {
                diagnostics.push(SearchDiagnostic {
                    provider: id,
                    outcome: "circuit_open".to_string(),
                    detail: "skipped after reaching session per-provider retry limit".to_string(),
                    results_count: 0,
                });
                continue;
            }

            if let Some(ref wanted) = opts.preferred_provider {
                if !id.eq_ignore_ascii_case(wanted.trim()) {
                    continue;
                }
            } else {
                match opts.scope {
                    SearchScope::GeneralWeb => {
                        if backend.tier() == SearchProviderTier::Reference
                            && !opts.include_reference_fallbacks
                        {
                            diagnostics.push(SearchDiagnostic {
                                provider: id,
                                outcome: "excluded_reference_tier".to_string(),
                                detail: "reference-only provider excluded from general web search (use scope='reference' or provider='wikipedia'/'hn_algolia' explicitly)".to_string(),
                                results_count: 0,
                            });
                            continue;
                        }
                    }
                    SearchScope::Reference => {
                        if backend.tier() != SearchProviderTier::Reference {
                            continue;
                        }
                    }
                    SearchScope::All => {}
                }
            }

            if !backend.is_configured() {
                diagnostics.push(SearchDiagnostic {
                    provider: id,
                    outcome: SearchErrorKind::NotConfigured.as_str().to_string(),
                    detail: "endpoint URL not configured".to_string(),
                    results_count: 0,
                });
                continue;
            }

            let attempts = 1 + opts.max_provider_retries;
            let mut last_err: Option<SearchError> = None;
            let mut ok_items: Option<Vec<SearchResultItem>> = None;

            for attempt in 0..attempts {
                match backend.search(query, max_results).await {
                    Ok(items) => {
                        ok_items = Some(items);
                        break;
                    }
                    Err(err) => {
                        let retryable = err.kind.is_retryable() && attempt + 1 < attempts;
                        last_err = Some(err);
                        if retryable {
                            tokio::time::sleep(Duration::from_millis(80 * (attempt as u64 + 1))).await;
                            continue;
                        }
                        break;
                    }
                }
            }

            match ok_items {
                Some(items) => {
                    let count = items.len();
                    if items.is_empty() {
                        diagnostics.push(SearchDiagnostic {
                            provider: id.clone(),
                            outcome: "empty_results".to_string(),
                            detail: "provider responded cleanly (HTTP 200) with 0 results".to_string(),
                            results_count: 0,
                        });
                        empty_providers.push(id);
                    } else {
                        diagnostics.push(SearchDiagnostic {
                            provider: id.clone(),
                            outcome: "success".to_string(),
                            detail: format!("returned {count} result(s)"),
                            results_count: count,
                        });
                        succeeded_providers.push(id);
                        collected_results.extend(items);
                    }
                }
                None => {
                    let err = last_err.unwrap_or_else(|| {
                        SearchError::new(SearchErrorKind::ProviderError, "unknown failure")
                    });
                    if err.kind != SearchErrorKind::NotConfigured {
                        operational_failures += 1;
                    }
                    diagnostics.push(SearchDiagnostic {
                        provider: id,
                        outcome: err.kind.as_str().to_string(),
                        detail: err.message,
                        results_count: 0,
                    });
                }
            }
        }

        let deduped = deduplicate_search_results(collected_results, max_results);
        if !deduped.is_empty() {
            if operational_failures > 0 {
                SearchOutcome::Partial {
                    providers: succeeded_providers,
                    results: deduped,
                    diagnostics,
                }
            } else {
                SearchOutcome::Success {
                    providers: succeeded_providers,
                    results: deduped,
                    diagnostics,
                }
            }
        } else if !empty_providers.is_empty() && operational_failures == 0 {
            SearchOutcome::Empty {
                providers: empty_providers,
                diagnostics,
            }
        } else {
            SearchOutcome::Error { diagnostics }
        }
    }
}

fn build_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

fn classify_http_failure(status: u16, body: &str) -> SearchError {
    let preview: String = body.chars().take(240).collect();
    let kind = if status == 401 || status == 403 {
        SearchErrorKind::AuthFailed
    } else if status == 429 || status == 202 {
        SearchErrorKind::RateLimited
    } else {
        SearchErrorKind::ProviderError
    };
    SearchError::with_status(kind, status, format!("HTTP {status}: {preview}"))
}

fn classify_reqwest_error(err: &reqwest::Error) -> SearchError {
    if err.is_timeout() {
        SearchError::new(SearchErrorKind::Timeout, format!("request timed out: {err}"))
    } else {
        SearchError::new(SearchErrorKind::ProviderError, format!("network error: {err}"))
    }
}

/// Free, zero-API-key Mojeek HTML web search backend.
pub struct MojeekSearchBackend {
    pub endpoint: String,
    client: reqwest::Client,
}

impl Default for MojeekSearchBackend {
    fn default() -> Self {
        Self {
            endpoint: "https://www.mojeek.com/search".to_string(),
            client: build_http_client(),
        }
    }
}

impl MojeekSearchBackend {
    pub fn with_endpoint(endpoint: impl Into<String>) -> Self {
        Self {
            endpoint: endpoint.into(),
            client: build_http_client(),
        }
    }
}

#[async_trait]
impl SearchBackend for MojeekSearchBackend {
    fn id(&self) -> &str {
        "mojeek"
    }

    async fn search(
        &self,
        query: &str,
        max_results: usize,
    ) -> std::result::Result<Vec<SearchResultItem>, SearchError> {
        let resp = self
            .client
            .get(&self.endpoint)
            .header("Accept", "text/html,application/xhtml+xml")
            .header("Accept-Language", "en-US,en;q=0.9")
            .query(&[("q", query)])
            .send()
            .await
            .map_err(|e| classify_reqwest_error(&e))?;

        let status = resp.status().as_u16();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| SearchError::new(SearchErrorKind::InvalidResponse, e.to_string()))?;
        let body = String::from_utf8_lossy(&bytes);
        if status >= 400 || status == 202 {
            return Err(classify_http_failure(status, &body));
        }

        let lower = body.to_ascii_lowercase();
        if lower.contains("verify you are human")
            || lower.contains("cf-browser-verification")
            || lower.contains("captcha")
        {
            return Err(SearchError::with_status(
                SearchErrorKind::RateLimited,
                status,
                "Mojeek returned anti-bot challenge",
            ));
        }
        if !lower.contains("<html") && !lower.contains("results") {
            return Err(SearchError::new(
                SearchErrorKind::InvalidResponse,
                "unexpected non-HTML response from Mojeek",
            ));
        }

        Ok(parse_mojeek_html(&body, max_results))
    }
}

/// Optional free self-hosted SearXNG backend (only active if `SEARXNG_URL` or `searxng_url` is set).
pub struct SearxngSearchBackend {
    pub base_url: Option<String>,
    client: reqwest::Client,
}

impl SearxngSearchBackend {
    pub fn new(configured_url: Option<String>) -> Self {
        let url = configured_url
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                std::env::var("SEARXNG_URL")
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            });
        Self {
            base_url: url,
            client: build_http_client(),
        }
    }

    pub fn with_endpoint(base_url: impl Into<String>) -> Self {
        Self {
            base_url: Some(base_url.into()),
            client: build_http_client(),
        }
    }
}

#[async_trait]
impl SearchBackend for SearxngSearchBackend {
    fn id(&self) -> &str {
        "searxng"
    }

    fn is_configured(&self) -> bool {
        self.base_url.is_some()
    }

    async fn search(
        &self,
        query: &str,
        max_results: usize,
    ) -> std::result::Result<Vec<SearchResultItem>, SearchError> {
        let Some(ref base) = self.base_url else {
            return Err(SearchError::new(
                SearchErrorKind::NotConfigured,
                "SEARXNG_URL not configured",
            ));
        };
        let url = format!("{}/search", base.trim_end_matches('/'));
        let resp = self
            .client
            .get(&url)
            .query(&[("q", query), ("format", "json")])
            .send()
            .await
            .map_err(|e| classify_reqwest_error(&e))?;

        let status = resp.status().as_u16();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| SearchError::new(SearchErrorKind::InvalidResponse, e.to_string()))?;
        let body = String::from_utf8_lossy(&bytes);
        if status >= 400 || status == 202 {
            return Err(classify_http_failure(status, &body));
        }

        let val: Value = serde_json::from_str(&body)
            .map_err(|e| SearchError::new(SearchErrorKind::ParseError, format!("invalid JSON: {e}")))?;
        let arr = val
            .get("results")
            .and_then(|v| v.as_array())
            .ok_or_else(|| {
                SearchError::new(
                    SearchErrorKind::InvalidResponse,
                    "missing 'results' array in SearXNG response",
                )
            })?;

        Ok(arr
            .iter()
            .take(max_results)
            .filter_map(|item| {
                let title = item.get("title")?.as_str()?.trim();
                let url = item.get("url")?.as_str()?.trim();
                if url.is_empty() {
                    return None;
                }
                let snippet: String = item
                    .get("content")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .chars()
                    .take(400)
                    .collect();
                Some(SearchResultItem::new(title, url, snippet, "searxng"))
            })
            .collect())
    }
}

pub struct WikipediaSearchBackend {
    pub endpoint: String,
    client: reqwest::Client,
}

impl Default for WikipediaSearchBackend {
    fn default() -> Self {
        Self {
            endpoint: "https://en.wikipedia.org/w/api.php".to_string(),
            client: build_http_client(),
        }
    }
}

impl WikipediaSearchBackend {
    pub fn with_endpoint(endpoint: impl Into<String>) -> Self {
        Self {
            endpoint: endpoint.into(),
            client: build_http_client(),
        }
    }
}

#[async_trait]
impl SearchBackend for WikipediaSearchBackend {
    fn id(&self) -> &str {
        "wikipedia"
    }

    async fn search(
        &self,
        query: &str,
        max_results: usize,
    ) -> std::result::Result<Vec<SearchResultItem>, SearchError> {
        let resp = self
            .client
            .get(&self.endpoint)
            .query(&[
                ("action", "query"),
                ("list", "search"),
                ("srsearch", query),
                ("format", "json"),
                ("srlimit", &max_results.to_string()),
            ])
            .send()
            .await
            .map_err(|e| classify_reqwest_error(&e))?;

        let status = resp.status().as_u16();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| SearchError::new(SearchErrorKind::InvalidResponse, e.to_string()))?;
        let body = String::from_utf8_lossy(&bytes);
        if status >= 400 {
            return Err(classify_http_failure(status, &body));
        }

        let val: Value = serde_json::from_str(&body)
            .map_err(|e| SearchError::new(SearchErrorKind::ParseError, format!("invalid JSON: {e}")))?;
        let arr = val
            .pointer("/query/search")
            .and_then(|v| v.as_array())
            .ok_or_else(|| {
                SearchError::new(
                    SearchErrorKind::InvalidResponse,
                    "missing 'query.search' array in Wikipedia response",
                )
            })?;

        Ok(arr
            .iter()
            .take(max_results)
            .filter_map(|item| {
                let title = item.get("title")?.as_str()?.trim().to_string();
                let slug = title.replace(' ', "_");
                let encoded_slug: String =
                    url::form_urlencoded::byte_serialize(slug.as_bytes()).collect();
                let raw_snip = item
                    .get("snippet")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let clean_snip = raw_snip
                    .replace("<span class=\"searchmatch\">", "")
                    .replace("</span>", "");
                Some(SearchResultItem::new(
                    format!("{title} — Wikipedia"),
                    format!("https://en.wikipedia.org/wiki/{encoded_slug}"),
                    clean_snip.chars().take(400).collect::<String>(),
                    "wikipedia",
                ))
            })
            .collect())
    }
}

pub struct HnAlgoliaSearchBackend {
    pub endpoint: String,
    client: reqwest::Client,
}

impl Default for HnAlgoliaSearchBackend {
    fn default() -> Self {
        Self {
            endpoint: "https://hn.algolia.com/api/v1/search".to_string(),
            client: build_http_client(),
        }
    }
}

impl HnAlgoliaSearchBackend {
    pub fn with_endpoint(endpoint: impl Into<String>) -> Self {
        Self {
            endpoint: endpoint.into(),
            client: build_http_client(),
        }
    }
}

#[async_trait]
impl SearchBackend for HnAlgoliaSearchBackend {
    fn id(&self) -> &str {
        "hn_algolia"
    }

    async fn search(
        &self,
        query: &str,
        max_results: usize,
    ) -> std::result::Result<Vec<SearchResultItem>, SearchError> {
        let resp = self
            .client
            .get(&self.endpoint)
            .query(&[("query", query), ("hitsPerPage", &max_results.to_string())])
            .send()
            .await
            .map_err(|e| classify_reqwest_error(&e))?;

        let status = resp.status().as_u16();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| SearchError::new(SearchErrorKind::InvalidResponse, e.to_string()))?;
        let body = String::from_utf8_lossy(&bytes);
        if status >= 400 {
            return Err(classify_http_failure(status, &body));
        }

        let val: Value = serde_json::from_str(&body)
            .map_err(|e| SearchError::new(SearchErrorKind::ParseError, format!("invalid JSON: {e}")))?;
        let hits = val
            .get("hits")
            .and_then(|v| v.as_array())
            .ok_or_else(|| {
                SearchError::new(
                    SearchErrorKind::InvalidResponse,
                    "missing 'hits' array in HN Algolia response",
                )
            })?;

        Ok(hits
            .iter()
            .filter_map(|item| {
                let title = item
                    .get("title")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())?;
                let url = item
                    .get("url")
                    .and_then(|v| v.as_str())
                    .filter(|s| s.starts_with("http"))
                    .map(String::from)
                    .or_else(|| {
                        item.get("objectID")
                            .and_then(|v| v.as_str())
                            .map(|id| format!("https://news.ycombinator.com/item?id={id}"))
                    })?;
                let points = item.get("points").and_then(|v| v.as_u64()).unwrap_or(0);
                let comments = item
                    .get("num_comments")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                Some(SearchResultItem::new(
                    title,
                    url,
                    format!("HN discussion ({points} points, {comments} comments)"),
                    "hn_algolia",
                ))
            })
            .take(max_results)
            .collect())
    }
}

pub fn parse_mojeek_html(html: &str, max_results: usize) -> Vec<SearchResultItem> {
    let mut results = Vec::new();
    // Mojeek result items contain <a class="title" ...> or <a class="ob" ...> inside <ul class="results-standard">
    for marker in ["class=\"title\"", "class=\"ob\""] {
        for chunk in html.split(marker).skip(1) {
            if results.len() >= max_results {
                break;
            }
            let href = chunk
                .split("href=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .unwrap_or_default()
                .trim()
                .to_string();
            let title_raw = chunk
                .split('>')
                .nth(1)
                .and_then(|s| s.split("</a>").next())
                .unwrap_or_default();
            let title = strip_tags_simple(title_raw);
            let snippet_raw = chunk
                .split("class=\"s\"")
                .nth(1)
                .and_then(|s| s.split('>').nth(1))
                .and_then(|s| s.split("</p>").next())
                .unwrap_or_default();
            let snippet = strip_tags_simple(snippet_raw);

            if (href.starts_with("http://") || href.starts_with("https://"))
                && !title.is_empty()
                && !results.iter().any(|r: &SearchResultItem| r.url == href)
            {
                results.push(SearchResultItem::new(title, href, snippet, "mojeek"));
            }
        }
        if !results.is_empty() {
            break;
        }
    }
    results
}

fn strip_tags_simple(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    let mut last_space = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                if !last_space {
                    out.push(' ');
                    last_space = true;
                }
            }
            c if !in_tag => {
                if c.is_whitespace() {
                    if !last_space {
                        out.push(' ');
                        last_space = true;
                    }
                } else {
                    out.push(c);
                    last_space = false;
                }
            }
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .trim()
        .to_string()
}
