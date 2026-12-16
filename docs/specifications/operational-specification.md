# Saptri Operational Specification

This document is the authoritative behavioral contract for **Saptri**. It defines both the **normative rules (`MUST`, `SHOULD`, `MAY`)** governing runtime behavior and the **current implementation boundary** as audited in the repository.

The key words **"MUST"**, **"MUST NOT"**, **"REQUIRED"**, **"SHALL"**, **"SHALL NOT"**, **"SHOULD"**, **"SHOULD NOT"**, **"RECOMMENDED"**, **"MAY"**, and **"OPTIONAL"** in this document are to be interpreted as described in RFC 2119.

---

## 1. Project Purpose and Scope

- Saptri **MUST** operate as a local-first, Rust-owned, model-agnostic, Bring-Your-Own-Key (BYOK) autonomous research runtime with a first-class CLI/TUI (`saptri`), encrypted local credential storage, persistent research state, and evidence-backed reporting.
- Saptri **MUST NOT** depend on a proprietary hosted Saptri API key, centrally hosted LLM proxy, or model-vendor agent framework.
- **Current Scope**: CLI/TUI, plain REPL, single-shot execution (`saptri ask`), local SQLite persistence, stdio MCP client, and optional local HTTP/SSE server (`saptri serve`). Multi-user cloud hosting and PostgreSQL persistence remain **PLANNED**.

## 2. Core Architectural Principles

1. **Rust Control Plane**: Agent orchestration, model gateway, credential vault, state persistence, tool scheduling, permission checks, and verification **MUST** be implemented in Rust (`crates/*`).
2. **Isolated External Workers**: Python workers (such as `workers/scrapling/worker.py`) and external tools (such as `obscura` and MCP servers) **MUST** remain isolated behind structured process protocols and **MUST NOT** introduce runtime Python dependencies into end-user native installs.
3. **Model-Agnostic Continuity**: Conversation history and evidence **MUST** be persisted in provider-independent schemas so users can switch providers/models mid-session without rebuilding state.
4. **Honest Capability & Cost Reporting**: Unsupported model features **MUST** be explicitly rejected or explained rather than silently producing broken requests; token costs **MUST NOT** be fabricated when verified pricing is unavailable.

## 3. Component Responsibilities

| Component | Mandatory Ownership |
| --- | --- |
| `saptri-core` | Domain schemas, error taxonomy (`ResearchError`), BYOK provider metadata, workspace config loading, untrusted-source tagging |
| `saptri-vault` | Encrypted-at-rest credential persistence (`AES-256-GCM`) and secret redaction |
| `saptri-providers` | Protocol serialization, SSE normalization, rate-limit tracking, backoff/retries, capability checks |
| `saptri-storage` | Durable SQLite persistence (`sessions`, `messages`, `checkpoints`, `tool_executions`, `sources`, `findings`, `plans`, `usage_logs`) |
| `saptri-tools` | Built-in workspace/evidence/search/fetch tools, search routing, URL canonicalization, `CrawlProvider` implementations |
| `saptri-mcp` | External stdio MCP discovery/invocation, env scrubbing, untrusted wrapping |
| `saptri-runtime` | Execution loop, planning, approval mediation, compaction, recovery, verification, report generation |
| `saptri-cli` / `saptri-server` | Terminal UI/REPL, subcommands, and optional localhost HTTP/SSE interface |

## 4. Agent Responsibilities

- **Existing Implementation (`AgentRuntime`)**:
  - Single ReAct-style execution loop (`run_turn`) plus optional pre-turn planner (`generate_plan`).
  - Injects core epistemic rules, `RESEARCH.md` instructions, and SQLite Persistent Research Context (active plan + last 12 sources + last 12 findings).
- **Normative Rules**:
  - An agent **MUST** ground factual claims in observed tool output, saved workspace files, or retrieved sources.
  - An agent **MUST** distinguish `verified_fact`, `self_reported`, `third_party_estimate`, `interpretation`, and `unverified_hypothesis`.
  - An agent **MUST NOT** invent company names, rankings, market share, revenue, customer counts, or unverifiable performance metrics.
  - When evidence is insufficient to justify a requested ranking or comparison, the agent **MUST** disclose those gaps transparently.

## 5. Tool Invocation Contracts

- Every tool **MUST** implement `Tool` (`name`, `description`, `input_schema`, `default_policy`, `execute`) and **SHOULD** implement `execute_observed` returning structured `ObservedToolOutput`.
- Every tool **MUST** declare an explicit `ToolApprovalPolicy` (`Allow`, `Ask`, or `Deny`), overridden by `[tool_policies]` in `saptri.toml`.
- Tools marked `is_sensitive() == true` (currently `write_research_note`) **MUST** require explicit per-call confirmation when set to `Ask` and **MUST NOT** be bypassed by session-wide approval (`ApproveForSession`).
- External search, fetch, and MCP tool outputs **MUST** be wrapped with `wrap_untrusted_source()` before returning to the model.

## 6. Input and Output Expectations

- **Inputs**: CLI arguments, TUI/REPL prompts, slash commands, `saptri.toml`, `RESEARCH.md`, and BYOK provider configs.
- **Outputs**:
  - Streaming tokens and structured lifecycle events (`RuntimeEvent` / `UiEvent` / HTTP SSE).
  - SQLite-persisted `SourceRecord`, `FindingRecord`, `ResearchPlan`, `ToolExecutionRecord`, and `UsageRecord`.
  - Markdown reports in `<workspace>/reports/*.md`.
- Output paths written by `write_research_note` **MUST** sanitize filenames (`Path::file_name`) and write only inside `<workspace>/reports/`.

## 7. State Management Requirements

- SQLite **MUST** run with `PRAGMA foreign_keys = ON` and WAL mode enabled.
- Assistant turns **MUST** be checkpointed (`post_model` and `post_tools`).
- Provider-specific continuation tokens (such as Gemini `thoughtSignature` and part structures) **MUST** be preserved opaquely in `Message::provider_metadata` across tool turns and persistence reloads.
- `recover_session` **MUST** repair dangling `ContentBlock::ToolUse` calls with synthetic error `ToolResult` entries before resuming execution.
- Empty placeholder sessions (`New Research Session` with zero messages/artifacts) **SHOULD** be pruned cleanly so UI session bars remain uncluttered.

## 8. Research Execution Lifecycle

1. **Session Init / Resume**: Load workspace (`saptri.toml`, `RESEARCH.md`), open SQLite, prune empty placeholders (on fresh start).
2. **Optional Planning**: In `Deep Research` mode or `/research`, generate and save a 3–6 step `ResearchPlan` (when `tool_calling` is supported).
3. **Turn Iteration (`1..=max_turns`)**: Check cancellation & budgets -> compact context -> invoke `ModelGateway` -> checkpoint `post_model` -> execute approved tool calls sequentially/bounded -> checkpoint `post_tools`.
4. **Termination**: Return text synthesis when no tool calls remain, pause cleanly on budget/turn exhaustion, or emit `Cancelled`/`Failed`.
5. **Post-Run Audit**: Support `/verify` (`VerificationReport`) and `/report` / `/export`.

## 9. Evidence Handling

- `web_search` **MUST** normalize results with `title`, `url`, `snippet`, `source_provider`, and `retrieved_at` UTC timestamp, deduplicated via `canonicalize_url`.
- `web_search` **MUST** report explicit status (`SUCCESS`, `PARTIAL`, `EMPTY`, `ERROR`) and **MUST NOT** silently substitute reference results (`wikipedia`, `hn_algolia`) for general web queries unless configured (`include_reference_fallbacks = true` or `scope` = `reference`/`all`).
- `fetch_webpage` **MUST** record canonical/redirected URLs, HTTP status, metadata, `partial` status on truncation/lossy UTF-8, and **MUST** auto-save successful fetches to `sources`.
- `record_finding` **MUST** automatically downgrade `verified_fact` claims with empty evidence lists to `unverified_hypothesis`.

## 10. Verification Expectations

- `AgentRuntime::verify_session_findings` **MUST** classify every finding as `corroborated`, `weak_citation`, `unverified`, or `unsupported_ranking`.
- **Current Limitation**: Automated verification checks citation matching against saved `SourceRecord` URLs/IDs or existing workspace paths and flags ranking/superlative patterns (`has_unsupported_ranking_or_metric`); it does **not** perform external semantic fact-checking.

## 11. Failure Handling

- Model adapters **MUST** redact active API keys from all HTTP errors before propagating messages.
- HTTP `429` and transient `5xx`/network errors **SHOULD** honor `Retry-After` / rate-limit headers and retry with jittered exponential backoff up to `RetryPolicy::max_retries`.
- Failed URLs in `fetch_webpage` **MUST** be cached per session (`failed_urls`) and skipped unless `force = true`.
- Non-retryable or exhausted failures **MUST** surface transparently in `ToolExecutionRecord`, `RuntimeEvent::Warning`, or `SessionStatus::Failed`.

## 12. Retry and Stopping Conditions

- **HTTP / Provider Retries**: Bounded at `RetryPolicy::max_retries = 4` (plus at most 1 optional explicit fallback model switch per turn on `ResearchError::RateLimited`).
- **Search Provider Retries**: Bounded per backend by `max_search_provider_retries` (default `2` in `saptri.toml`).
- **Duplicate Query Guard**: Near-duplicate `web_search` queries (Jaccard `>= 0.75`) are blocked immediately; `3` consecutive duplicate-query blocks disable `web_search` for the rest of the run while keeping `fetch_webpage` and recording tools enabled.
- **Consecutive Search Error/Empty Limit**: When `consecutive_search_issues > search_retry_limit` (default `2`), `force_synthesis_no_tools` halts further searches and forces a final gap-transparent synthesis turn.
- **Empty Synthesis Guard**: At most `1` recovery prompt (`retried_empty_synthesis`) is sent if a tool-less synthesis turn produces empty text.

## 13. Resource and Execution Limits

Defaults in `ProjectConfig` (`crates/core/src/workspace.rs`) and `crates/tools/src/lib.rs`:
- `max_turns`: `16` (min `1`)
- `max_tool_concurrency`: `4` (bounded by `tokio::sync::Semaphore`)
- `max_tool_calls`: `40` per run
- `max_provider_concurrency`: `2` per provider ID
- `request_timeout_secs`: `120s` (`max(10)`) for LLM requests; `20s` search HTTP; `25s` direct fetch; `28s` Obscura headless fetch; `45s` Scrapling worker
- `MAX_FETCH_BYTES`: `2 MiB` (`2,097,152` bytes); `fetch_webpage` text clipped to `12,000` chars; `read_workspace_file` clipped to `24,000` chars
- `max_context_messages`: `12` (`max(4)`), `max_tool_result_chars`: `4000` (`max(400)`)
- Optional hard caps: `session_token_budget` and `session_time_budget_secs`

## 14. Security Requirements

- Secrets **MUST NOT** be logged, persisted in `providers.json`, stored unredacted in `tool_executions`, or passed to child workers/MCP servers.
- Workspace filesystem reads **MUST** remain strictly contained inside canonical `workspace_root` and block `.vault`, `.env`, `.saptri`, `.toolchain`, and `credentials`.
- Untrusted web/MCP outputs **MUST** be enclosed in `<untrusted_external_source>` tags.
- **Gap (Normative vs Current)**: Network deployments **MUST** require authentication and origin restrictions on HTTP APIs; currently `saptri serve` implements `CorsLayer::Any` with no auth middleware and **MUST NOT** be bound to untrusted interfaces. Direct HTTP fetching does not yet implement RFC-1918/private-IP SSRF blocking outside the `Ask` approval gate.

## 15. Acceptance Criteria for Successful Research

A research run is considered compliant with this specification only when:
1. User credentials remain unexposed outside HTTPS calls to the selected LLM provider.
2. Search/fetch operations return real observed data or honest diagnostics (`EMPTY`/`ERROR`) without fabrication.
3. All tool approvals and budget limits were enforced and logged in `tool_executions`.
4. Usage totals reflect observed provider usage once per model turn.
5. Recorded claims carry accurate `claim_type` labels, preserved source URLs, and transparent disclosure of conflicting or missing evidence.
