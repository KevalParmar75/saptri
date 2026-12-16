# Agent Execution Policy

## Harness Ownership

- `AgentRuntime` owns planning, tool authorization, concurrency bounds, budgets, checkpoints, and termination. Models provide reasoning and tool requests only.

## Loop Prevention & Bounded Execution

To prevent infinite retries or uncontrolled token burn:
- **Turn Limit**: Hard cap `max_turns` (default `16`).
- **Tool Call Limit**: Hard cap `max_tool_calls` per run (default `40`).
- **Duplicate Query Blocking**: Exact and near-duplicate `web_search` queries (Jaccard `>= 0.75`) are blocked; `3` consecutive duplicate blocks pause `web_search` for the rest of the run.
- **Search Streak Stop**: When `consecutive_search_issues > search_retry_limit` (default `2`), `force_synthesis_no_tools` disables further tools and instructs the model to diagnose failures and synthesize only verified findings.
- **Optional Session Budgets**: `session_token_budget` and `session_time_budget_secs` halt execution cleanly with `SessionStatus::Paused` and `ResearchError::BudgetExceeded`.

## Transparency & Termination

- Every tool attempt—approved, denied, skipped, or errored—is recorded in `tool_executions` and emitted via `RuntimeEvent::ToolObserved`.
- Agents MUST NOT swallow tool errors; non-zero failures (`is_error: true`, `ERROR`, `EMPTY`) are returned verbatim in `ToolResult` messages.
- Cancellation via `Ctrl+C` (`CancellationToken`) sets `SessionStatus::Cancelled` cleanly after persisting completed messages and checkpoints.
