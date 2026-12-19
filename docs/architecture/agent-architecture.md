# Agent Architecture

Saptri implements an autonomous **Lead agent** (`AgentRuntime::run_turn` in [crates/runtime/src/lib.rs](../../crates/runtime/src/lib.rs)), a stateless **planning helper call** (`AgentRuntime::generate_plan`), and **Lead-decided isolated subagents** (`spawn_subagent` → `AgentRuntime::run_subagent`).

## Core Runtime Roles

### 1. Primary Research Agent (`AgentRuntime::run_turn`)

- **Control Pattern**: Multi-turn ReAct-style tool loop (`for turn in 1..=max_turns`, default `16`).
- **System Prompt Construction (`build_system_prompt_with_tools`)**:
  - Core epistemic rules (evidence-first workflow, `claim_type` taxonomy, prohibition on inventing metrics/rankings, `<untrusted_external_source>` warning, and guidance on when to delegate via `spawn_subagent`).
  - Injects `current_time_context()` (local date, time, timezone offset, weekday/month, and current year) so all connected models default to the current year for time-sensitive searches.
  - Appends project `RESEARCH.md` instructions if present in `ResearchWorkspace`.
  - Injects **Persistent Research Context** loaded from SQLite (`load_plan`, up to 12 most recent `sources`, up to 12 most recent `findings`) so follow-up turns preserve earlier research context without pasting unbounded raw transcripts.
- **No-Tools Synthesis Mode**: If a selected model does not advertise `tool_calling` capability (per `ModelCapabilityRegistry`), or if `force_synthesis_no_tools` triggers, Saptri strips tool definitions and applies stricter synthesis rules prohibiting inline tool tokens (`<|message_model|>`, `<|content_invoke_tool_json|>`).

### 2. Structured Planner (`AgentRuntime::generate_plan`)

- Triggered when running `/research <topic>`, `/plan <goal>`, or submitting a prompt while TUI **`Deep Research`** mode is active (`ui.research_mode == ResearchMode::DeepResearch`)—provided the active model supports `tool_calling`.
- Sends a single non-tool streaming completion (`temperature = 0.2`, `max_tokens = 1024`) asking for a 3–6 step JSON plan.
- Uses `extract_json_block` and falls back to a single default investigation step if the model outputs malformed JSON.

### 3. Isolated Subagents (`spawn_subagent` → `AgentRuntime::run_subagent`)

- Exposed to the Lead model when `max_subagents > 0` and the active model supports `tool_calling`.
- Runs each delegated task with an isolated ephemeral message history (never pollutes the parent conversation table), tight caps (`subagent_max_turns = 5`, `subagent_max_tool_calls = 10`), and **no recursive nesting** (`spawn_subagent` is excluded from subagent tools).
- Shares the parent's SQLite `session_id` (so recorded sources/findings persist directly) and a shared `Arc<Mutex<Vec<String>>>` `seen_search_queries` guard.

### 4. Deterministic Verification (`AgentRuntime::verify_session_findings`)

- Runs purely in Rust (no LLM call) against SQLite `findings` and `sources`.
- Classifies each finding as `corroborated`, `weak_citation`, `unverified`, or `unsupported_ranking`.

## Research Modes in Practice

| Mode | Trigger | Actual Behavior Difference |
| --- | --- | --- |
| `Research` | Default TUI mode (`F6` / `Shift+Tab` toggles) | Runs `AgentRuntime::run_turn` directly; model can still call all tools including `web_search` and `fetch_webpage`. |
| `Deep Research` | TUI `Deep Research` mode or `/research <topic>` | Calls `generate_plan()` first to create & display an Active Research Plan, then wraps the prompt in the 6-step verification instructions before running `run_turn`. |

> [!NOTE]
> `Deep Research` does **not** currently alter `max_turns`, `max_tool_calls`, or search depth automatically; those limits come from `saptri.toml` / `ProjectConfig` defaults.
