# State Management

Saptri persists all execution state locally in a workspace-scoped SQLite database (`<workspace>/.saptri/saptri.db`) via `SqliteStore` ([crates/storage/src/lib.rs](../../crates/storage/src/lib.rs)).

## Database Configuration & Schema

`SqliteStore::open` configures:
- `PRAGMA journal_mode = WAL;`
- `PRAGMA foreign_keys = ON;`

### Tables (`SqliteStore::migrate`)

1. **`sessions`**: `id` (UUID), `title`, `workspace_dir`, `provider_id`, `model_id`, `status` (`active`, `paused`, `completed`, `cancelled`, `failed`), `created_at`, `updated_at`.
2. **`messages`**: `id`, `session_id` (cascade), `seq` (monotonically incremented per session), `role` (`system`, `user`, `assistant`, `tool`), `blocks_json`, `provider_id`, `model_id`, `usage_json`, `provider_metadata_json`, `created_at`.
3. **`tool_executions`**: `id`, `session_id` (cascade), `tool_name`, `args_json` (secret fields redacted), `status`, `output`, `approved_by`, `provider_used`, `duration_ms`, `result_count`, `error_detail`, `created_at`.
4. **`sources`**: `id`, `session_id` (cascade), `url`, `title`, `snippet`, `fetched_at`, `metadata_json`. Deduplicated per session by trimmed trailing-slash URL normalization in `add_source`.
5. **`findings`**: `id`, `session_id` (cascade), `claim`, `evidence_json`, `confidence`, `claim_type`, `created_at`.
6. **`plans`**: `session_id` (PK, cascade), `plan_json`, `updated_at`.
7. **`usage_logs`**: `id`, `session_id` (cascade), `turn_id`, `provider_id`, `model_id`, `input_tokens`, `output_tokens`, `total_tokens`, `estimated_cost_usd`, `recorded_at`.
8. **`checkpoints`**: `id`, `session_id` (cascade), `turn`, `phase` (`post_model` or `post_tools`), `state_json`, `created_at`.

## Session Lifecycle, Checkpointing & Recovery

```mermaid
stateDiagram-v2
    [*] --> Active: New session or /resume
    Active --> Paused: Token or time budget exceeded
    Active --> Cancelled: Ctrl+C or /cancel
    Active --> Failed: Unrecoverable provider error
    Active --> Active: Turn checkpoints (post_model -> post_tools)
    Paused --> Active: /recover or new turn
    Cancelled --> Active: /recover or new turn
    Failed --> Active: /recover
```

- **Checkpoints**: Saved twice per turn—immediately after receiving the assistant response (`post_model`) and immediately after appending tool results (`post_tools`).
- **Dangling Tool Repair (`AgentRuntime::recover_session`)**: If a session crashed or was interrupted right after `post_model` (so the last stored message is `Role::Assistant` containing `ContentBlock::ToolUse` without matching `ToolResult` blocks), `recover_session` appends synthetic `Role::Tool` `ToolResult { is_error: true }` messages for every unfulfilled call ID so conversation history remains valid across strict APIs (Anthropic, OpenAI, Gemini) when resumed.
- **Placeholder Pruning (`SqliteStore::prune_empty_sessions`)**: Automatically deletes stale `"New Research Session"` rows that have zero messages, sources, findings, tool runs, or plans so repeated startups do not clutter session tabs.
