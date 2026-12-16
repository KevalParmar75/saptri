# Agent Contracts

Defines the runtime contracts implemented by `AgentRuntime` ([crates/runtime/src/lib.rs](../../crates/runtime/src/lib.rs)).

## `AgentRuntime` Entry Points

- `run_turn(session_id, user_input, registry, vault, provider_id, model_id, events_tx, cancel) -> Result<String>`
  - Appends `Role::User`, updates active model & status in `SqliteStore`, executes bounded turns `1..=max_turns`, streams `RuntimeEvent`, returns final assistant text.
- `run_research(session_id, topic, registry, vault, provider_id, model_id, events_tx, cancel) -> Result<String>`
  - Generates a `ResearchPlan` (if `caps.tool_calling`) via `generate_plan`, emits `PlanUpdated`, then executes `run_turn` with the 6-step verification prompt.
- `generate_plan(session_id, goal, ...) -> Result<ResearchPlan>`
  - Produces a 3–6 step JSON plan (`tools: []`, `temperature: 0.2`, `max_tokens: 1024`) with fallback step on malformed JSON.
- `recover_session(session_id) -> Result<RecoverySummary>`
  - Repairs unfulfilled trailing `ToolUse` blocks and resets session status to `Active`.
- `verify_session_findings(session_id) -> Result<VerificationReport>`
  - Produces deterministic citation audit counts (`corroborated`, `weak_citation`, `unverified`, `unsupported_ranking`).
- `generate_structured_report(session_id, include_transcript, custom_filename) -> Result<PathBuf>`
  - Writes a formatted Markdown report inside `<workspace>/reports/`.

## `RuntimeEvent` Stream Contract

| Variant | Emitted When | Payload |
| --- | --- | --- |
| `TurnStarted` | Beginning of each loop turn | `turn`, `provider_id`, `model_id` |
| `ModelDelta` | Streamed assistant prose delta | `String` |
| `ReasoningDelta` | Streamed reasoning/thinking delta | `String` |
| `ToolCallStart` | Model begins streaming tool call | `id`, `name` |
| `ToolCallRequested` | Turn emits finalized tool calls | `id`, `name`, `input` |
| `ToolObserved` | Tool execution or denial finishes | `call_id`, `ToolExecutionRecord` |
| `ToolExecutionFinished` | Preview summary of tool result | `id`, `name`, `is_error`, `preview` |
| `PlanUpdated` | Plan saved or step status changed | `ResearchPlan` |
| `SourcesUpdated` | Source count changes | `usize` |
| `Usage` | Once per turn when token counts > 0 | `UsageRecord` |
| `Warning` | Non-fatal fallback, retry, or budget notice | `String` |
| `Completed` | Final turn finishes with no tool calls (or max turns reached) | `turns`, `final_text` |
| `Cancelled` | Cooperative cancellation triggered | — |
