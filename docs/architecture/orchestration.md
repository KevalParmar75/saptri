# Orchestration & Loop Controls

`AgentRuntime::run_turn` ([crates/runtime/src/lib.rs](../../crates/runtime/src/lib.rs)) owns turn scheduling, tool concurrency, budget enforcement, and early-stop guards independently of the model provider.

## Turn-Level Guards

Before each model call, `run_turn` checks in order:
1. **Cancellation**: `cancel.is_cancelled()` -> updates session status to `Cancelled`, emits `RuntimeEvent::Cancelled`, returns `ResearchError::Cancelled`.
2. **Time Budget** (`session_time_budget_secs`, optional): If elapsed wall-clock seconds >= limit -> updates session status to `Paused` and returns `ResearchError::BudgetExceeded`.
3. **Token Budget** (`session_token_budget`, optional): Queries `SqliteStore::session_token_totals(session_id)`; if `total_tokens >= budget` -> updates status to `Paused` and returns `ResearchError::BudgetExceeded`.

## Rate-Limit Recovery, RPM Pacing & Model Fallback

- Inside `ModelGateway` (`crates/providers/src/gateway.rs`, `crates/providers/src/adapters/mod.rs`), `stream_complete` calls `RateLimitTracker::wait_for_slot` to pace outbound requests per provider using `provider_rpm_limit` (default `30` RPM → 1 slot every `2.0s`), slowing down further when `remaining_requests <= 3` and aborting cleanly on cancellation.
- `send_with_retry` enforces per-provider concurrency (`RateLimitTracker::semaphore_for`, default `max_provider_concurrency = 2`), honors shared provider cooldowns, parses `Retry-After` / `x-ratelimit-reset-*` / `anthropic-ratelimit-*` headers, and retries retryable errors up to `RetryPolicy::max_retries` (`4`) with jittered exponential backoff (`0.8s` initial, `30s` cap).
- If `execute_model_turn` still fails with `ResearchError::RateLimited` and **both** `fallback_provider` and `fallback_model` are configured in `saptri.toml`, `run_turn` updates the session's active model in SQLite and retries that turn once on the fallback model.

## Date/Time Context & Lead-Decided Subagents (`spawn_subagent`)

- `current_time_context()` injects the local date, time, timezone offset, weekday/month, and current year into both `build_system_prompt_with_tools` and `generate_plan` so all connected models default to the current year for time-sensitive searches.
- When `max_subagents > 0` and the active model supports tool calling, the Lead model receives `spawn_subagent` (`role`, `task`, optional `context`). Simple questions are answered directly; independent multi-angle research can be delegated up to `max_subagents` (default `3`) per `run_turn`.
- Each subagent (`AgentRuntime::run_subagent`) runs with an **isolated ephemeral message history** (does not pollute parent chat history), tight caps (`subagent_max_turns = 5`, `subagent_max_tool_calls = 10`), **no recursive nesting** (`spawn_subagent` is excluded from subagent tools), the **same SQLite `session_id`** for saving verified sources/findings, and a **shared `Arc<Mutex<Vec<String>>>` `seen_search_queries` guard** so parent and sibling subagents never repeat duplicate queries. Token usage and tool executions are recorded against the parent session.

## Sequential Approval + Bounded Parallel Tool Execution

When the model emits tool calls (`ContentBlock::ToolUse`):
1. **Sequential Pre-Flight Checks** (no parallel race conditions on budgets or prompts):
   - **`max_tool_calls` budget** (default `40` per run): Exceeding calls are blocked with `budget:max_tool_calls` and set `force_synthesis_no_tools = true`.
   - **Near-duplicate query guard (`web_search`)**: `find_near_duplicate_query` checks exact equality and Jaccard token overlap (`>= 0.75` for 2+ non-stopword tokens) against `seen_search_queries` in the run. Matching queries are blocked (`guard:duplicate_query`).
   - **Search retry limit (`web_search`)**: If `consecutive_search_issues > search_retry_limit` (default `2`), `force_synthesis_no_tools = true` and `web_search` is blocked (`guard:search_retry_limit`).
   - **Approval Policy**: Evaluated via `ToolApprovalPolicy` (`Allow`, `Ask`, `Deny`), honoring session-scoped approvals for non-sensitive tools (`!is_sensitive()`).
2. **Bounded Concurrent Execution**:
   - Approved calls run via `futures::stream::iter(...).buffered(max_concurrency)` gated by a `tokio::sync::Semaphore` (`max_tool_concurrency`, default `4`).
   - Every tool run records a `ToolExecutionRecord` in SQLite (with redacted arguments, `provider_used`, `status`, `duration_ms`, `result_count`, `error_detail`).

## Search Streak Recovery & Empty-Synthesis Retry

- If `consecutive_duplicate_queries >= 3`, `disable_web_search_only` disables only `web_search` while leaving `fetch_webpage`, `record_source`, and `record_finding` active.
- If `web_search` returns `SUCCESS` or `PARTIAL`, both `consecutive_search_issues` and `consecutive_duplicate_queries` reset to `0`.
- If `web_search` returns `EMPTY` or `ERROR`, `consecutive_search_issues` increments; exceeding `search_retry_limit` forces a final no-tools synthesis turn.
- If the model finishes with empty text when `tools_defs.is_empty()` (for instance after tool limits), Saptri appends one explicit prompt nagging for plain Markdown prose synthesis (`retried_empty_synthesis` ensures this happens at most once).
