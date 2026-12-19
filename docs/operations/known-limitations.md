# Known Limitations & Implementation Gaps

Based on the full repository audit, the following limitations apply to the current `0.1.0` codebase:

## Partially Implemented Features

1. **`saptri serve` HTTP/SSE Server (`crates/server`)**: Functional endpoints and inline HTML dashboard exist, **but** it sets permissive `CorsLayer::Any` and has no authentication middleware. Bind only to `127.0.0.1` on trusted machines.
2. **Model Capability Registry (`crates/providers/src/capabilities.rs`)**: Uses static string-matching heuristics (`ModelCapabilityRegistry::infer`) rather than querying live provider capability metadata.
3. **Structured JSON Schema Output (`json_schema`)**: Adapters serialize `CompletionRequest::structured_output`, **but** `AgentRuntime::generate_plan` currently requests JSON via system prompt text + `extract_json_block` fallback instead of passing `structured_output`.
4. **`Deep Research` Mode (`ResearchMode::DeepResearch`)**: Generates an upfront `ResearchPlan` and appends the 6-step research instructions, but uses the same `max_turns` (`16`) and `max_tool_calls` (`40`) limits as standard mode unless edited in `saptri.toml`.
5. **CSS Selector Extraction (`fetch_webpage` `selector`)**: Honored by the optional Python Scrapling worker (`workers/scrapling/worker.py`), **but ignored** (`FetchOptions` unused) by native `DirectHttpCrawler`.
6. **Multi-Format Reports (`generate_report` vs `/report`)**: The `generate_report` tool supports **PDF**, **DOCX**, **MD**, and `matplotlib` figures via the optional `workers/report/` Python sidecar (falls back cleanly with an install hint if missing); the `/report` slash command still exports Markdown via `export_session_markdown`.

## Missing / Unsupported Features

- **No `robots.txt` Enforcement**: Neither `DirectHttpCrawler`, `obscura`, nor `workers/scrapling/worker.py` fetches or enforces `robots.txt` rules.
- **No Private-IP / SSRF Filtering on Direct HTTP Fetch**: Only Obscura escalation checks `!is_loopback_url`; direct HTTP requests allow any `http`/`https` URL once approved by the user (`Ask` policy).
- **No PostgreSQL Backend**: Only bundled SQLite (`rusqlite`) is implemented.
- **No OAuth Provider Sign-In**: Only API keys (encrypted vault or env var) and keyless local endpoints are implemented.
- **Subagent Scope**: Lead-decided `spawn_subagent` runs isolated, non-recursive subagents against the active provider/model only (no separate `worker_provider` / `worker_model` routing yet).
- **Semantic Fact Verification**: `/verify` checks citation URL/file matching and ranking wording heuristics, not real-world semantic claim truth.
- **Cross-Platform Release CI**: No `.github/workflows/release.yml` exists yet and prebuilt binaries for macOS/Linux have not been compiled in CI.
