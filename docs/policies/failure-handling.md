# Failure Handling Policy

Saptri strictly separates **transport completion** (receiving HTTP 200) from **task success**.

## Standardized Search & Tool Outcomes

Implemented in `SearchStatus` ([crates/tools/src/search.rs](../../crates/tools/src/search.rs)) and `ObservedToolOutput`:

| Status | Meaning | Example |
| --- | --- | --- |
| `SUCCESS` | Completed with useful data and zero operational errors | `web_search` returned >=1 result cleanly; `fetch_webpage` extracted HTML cleanly |
| `PARTIAL` | Succeeded with degraded/incomplete data or partial backend failure | One search engine succeeded while another timed out; `fetch_webpage` truncated >2MB or lossily decoded non-UTF-8 |
| `EMPTY` | Backend responded cleanly (`HTTP 200`) with zero useful results (`is_error: false`) | Search engine returned 0 matching results (explicitly warned as not a successful evidence search) |
| `ERROR` | Operation failed (`is_error: true`) | HTTP 403/429/404, timeout, invalid JSON, anti-bot challenge, blocked duplicate/budget |

## Provider & Crawler Fallback Behavior

- **LLM Rate Limits (`429` / `5xx`)**: `send_with_retry` tracks cooldowns, honors `Retry-After` / `x-ratelimit-reset-*`, retries up to `RetryPolicy::max_retries` (`4`) with jittered backoff, and switches once per turn to `(fallback_provider, fallback_model)` if explicitly configured.
- **Search Backends**: `SearchRouter` records per-provider `SearchDiagnostic` entries across all attempted backends so silent failures never happen.
- **Web Fetching**: `DirectHttpCrawler` escalates `403`/`429`/`503` blocks and JS SPA shells to `obscura` if present; failed URLs are cached per session to avoid wasted repeat requests unless `force = true`.
- **No Silent Substitution**: Failing web searches NEVER silently return Wikipedia/HN results unless explicitly enabled (`scope` or `include_reference_fallbacks = true`).
