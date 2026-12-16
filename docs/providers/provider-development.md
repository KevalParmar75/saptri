# Provider Development Guide

This guide shows how to add a new LLM provider, protocol adapter, search backend, or crawl worker using the actual repository traits.

## 1. Adding an LLM Provider Profile (`ProviderKind`)

If the new vendor uses an OpenAI-compatible, Responses, Anthropic, or Gemini API:
1. Add the enum variant to `ProviderKind` in [crates/core/src/provider.rs](../../crates/core/src/provider.rs) and update `all()`, `id_str()`, `display_name()`, `from_str_loose()`, `default_base_url()`, `default_protocol()`, `default_env_var()`, and `requires_api_key()`.
2. Add capability inference rules in `ModelCapabilityRegistry::infer` ([crates/providers/src/capabilities.rs](../../crates/providers/src/capabilities.rs)) and pricing entries (only verified public rates) in `estimate_cost_usd` ([crates/providers/src/types.rs](../../crates/providers/src/types.rs)).
3. Add its fallback env var to `SENSITIVE_ENV_KEYS` in [crates/mcp/src/lib.rs](../../crates/mcp/src/lib.rs) and `scrub_sensitive_env` / `SubprocessWorkerCrawler` in [crates/tools/src/lib.rs](../../crates/tools/src/lib.rs).
4. Add unit tests verifying capability inference and `/connect` selection.

## 2. Adding a New Wire Protocol (`ApiProtocol` + `ModelProvider`)

If a provider needs a custom request/response format:
1. Add a variant to `ApiProtocol` in `crates/core/src/provider.rs`.
2. Create an adapter module under `crates/providers/src/adapters/` implementing `ModelProvider`:
   - `test_credentials(&self, ctx, cancel) -> Result<String>`
   - `discover_models(&self, ctx, cancel) -> Result<Vec<ModelDescriptor>>`
   - `stream_complete(&self, ctx, req, tx, cancel) -> Result<CompletionResponse>`
3. Use `send_with_retry` (`crates/providers/src/adapters/mod.rs`) for HTTP retries/rate-limit headers, `ctx.sanitize_error(...)` before returning error text, and `consume_sse_stream` (`sse.rs`) for streaming.
4. Register the new adapter dispatch inside `ModelGateway::adapter_for` ([crates/providers/src/gateway.rs](../../crates/providers/src/gateway.rs)).

## 3. Adding a Zero-Key `SearchBackend`

1. Implement `SearchBackend` in `crates/tools/src/search.rs`:
```rust
#[async_trait]
impl SearchBackend for MySearchBackend {
    fn id(&self) -> &str { "my_engine" }
    fn tier(&self) -> SearchProviderTier { SearchProviderTier::Web } // or Reference
    fn is_configured(&self) -> bool { true }
    async fn search(&self, query: &str, max_results: usize) -> Result<Vec<SearchResultItem>, SearchError> {
        // Classify HTTP errors via classify_http_failure / classify_reqwest_error.
        // Never return synthetic fallback hits on failure.
        todo!()
    }
}
```
2. Wire its ID into `build_search_router_with_config` in `crates/tools/src/lib.rs`.
3. Add deterministic mock HTTP tests in `crates/tools/tests/search_and_fetch.rs` covering `SUCCESS`, `EMPTY`, and `ERROR`.

## 4. Swapping `CrawlProvider` (e.g., Crawlee Worker)

You can plug in an external worker process (such as a Node/Crawlee worker) without editing Rust code by setting `crawl_worker_command` in `saptri.toml`, provided it speaks the newline-delimited JSON stdin/stdout protocol (`{"action":"health"}`, `{"action":"fetch","url":...,"mode":...}`, `{"action":"search","engine":...,"query":...,"max_results":...}`), or implement `CrawlProvider` directly in `crates/tools/src/lib.rs`.
