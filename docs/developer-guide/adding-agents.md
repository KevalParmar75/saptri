# Adding Agents & Specialized Roles

## Current Status

Today Saptri implements a single orchestration struct (`AgentRuntime` in [crates/runtime/src/lib.rs](../../crates/runtime/src/lib.rs)) with two execution entry points:
- `run_turn` (general multi-turn tool loop)
- `run_research` (calls `generate_plan` then invokes `run_turn` with structured verification instructions)

There is **no built-in multi-agent registry or `Subagent` trait yet** (planned architecture item).

## Recommended Pattern for Adding a Specialized Agent Flow

Keep all agent loops inside `crates/runtime/src/` and compose existing abstractions rather than duplicating provider or storage logic:

1. **Reuse `ModelGateway`, `SqliteStore`, `ToolRegistry`, and `ApprovalHandler`**: Construct specialized flows around `AgentRuntime` (or a new method on `AgentRuntime`) so rate limits, vault redaction, checkpoints, and permissions stay unified.
2. **Scoped Prompts + Tool Filtering**: Restrict `tools_defs` to only the tools required by the role (just as `generate_plan` passes `tools: Vec::new()`, and `disable_web_search_only` filters out `"web_search"`).
3. **Structured Events via `RuntimeEvent`**: Emit new variants through `mpsc::UnboundedSender<RuntimeEvent>` and bridge them in `crates/cli/src/ui/events.rs` (`UiEvent`) so CLI, TUI, and `saptri-server` stay decoupled from runtime internals.
4. **Preserve Cancel & Budget Tokens**: Always accept `CancellationToken`, check `session_token_budget` / `session_time_budget_secs`, and persist checkpoints (`post_model` / `post_tools`) if the new role executes tools.
5. **Write Deterministic Mock Tests**: Implement a mock `ModelProvider` using `ModelGateway::with_override` (pattern in `crates/runtime/tests/audit_pipeline.rs`) to test multi-turn transitions without live network calls.
