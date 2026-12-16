# Performance & Resource Management

This document describes only the resource controls and bottlenecks directly observable in the current codebase—with no unmeasured benchmark claims.

## Concurrency & Network Controls Implemented

- **Bounded Provider Concurrency**: `RateLimitTracker` maintains a per-provider `tokio::sync::Semaphore` initialized to `max_provider_concurrency` (default `2`).
- **Bounded Tool Concurrency**: `AgentRuntime::run_turn` executes approved tool calls through `futures::stream::iter(...).buffered(max_concurrency)` gated by a `Semaphore` of size `max_tool_concurrency` (default `4`).
- **HTTP Connection Pooling & Timeouts**:
  - `ModelGateway` builds a shared `reqwest::Client` (`pool_max_idle_per_host = 8`, `connect_timeout = 20s`, request timeout `request_timeout_secs`, default `120s`).
  - `DirectHttpCrawler` shares a `reqwest::Client` (`25s` timeout) and enforces `MAX_FETCH_BYTES = 2 MiB`.
  - Search HTTP backends (`MojeekSearchBackend`, `SearxngSearchBackend`, `WikipediaSearchBackend`, `HnAlgoliaSearchBackend`) use `20s` timeouts.
- **Context Compaction**: Limits prompt size in memory (`max_context_messages = 12`, `max_tool_result_chars = 4000`, older tool outputs clipped to `320` chars, outer trim bound `max_context_tokens * 3`).

## Observed Practical Bottlenecks

1. **Headless Browser Escalation (`obscura`)**: Invoking `obscura --stealth --dump html` spawns a headless Chromium process per escalated search/page (`28s` timeout) and is significantly slower and heavier than direct HTTP fetches (`DirectHttpCrawler`).
2. **HTML Extraction**: `DirectHttpCrawler` uses linear string scanning/stripping in Rust (`strip_html_tags`, `extract_html_headings`, `extract_html_links`), which is fast on `< 2 MiB` pages, though lacking full DOM CSS selector filtering (supported only when the optional Scrapling worker is active).
3. **Sequential SQLite Mutex**: `SqliteStore` guards a single `rusqlite::Connection` behind `Arc<Mutex<Connection>>` with WAL mode—fast for single-user CLI/TUI workloads, not designed for high-concurrency multi-tenant HTTP traffic.
4. **No Performance Benchmarks Yet**: No automated latency or throughput benchmarks exist in the repository today.
