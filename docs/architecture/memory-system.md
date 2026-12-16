# Memory & Context Management

Saptri does **not** use an embedding/vector database or cross-session user memory injection. Instead, memory operates across three concrete, inspectable SQLite-backed mechanisms:

## 1. Bounded Context Compaction (`AgentRuntime::compact_messages_for_context_with_budget`)

Before every model turn, `AgentRuntime` loads all session messages (`load_messages`) and compacts them cleanly in memory (without mutating SQLite):
- Keeps the latest `max_context_messages` (default `12`, minimum `4`) messages at full tool-output budget (`max_tool_result_chars`, default `4000`, minimum `400`).
- Older tool outputs (`idx < cutoff`) are truncated to `320` chars with a pointer note (`...[compacted <tool> output; persistent evidence saved in session store]`).
- Older plain text messages exceeding `800` chars are truncated to `800` chars.
- If the active model has `max_context_tokens`, an outer trim loop drops oldest conversation entries (dropping `Assistant` + paired `Tool` message atomically in pairs of `2` so tool-call history is never orphaned) while total chars exceed `max_context_tokens * 3` (minimum floor `8000` chars).

## 2. Persistent Research Context (Intra-Session Summary)

Even when older turns or large web fetches are compacted out of the raw message array, `AgentRuntime::build_system_prompt_with_tools` reconstructs a concise **Persistent Research Context** block from SQLite on every turn:
- **Active Research Plan** goal and step statuses (`load_plan`).
- **Up to 12 most recent saved sources** (`list_sources`: title + URL).
- **Up to 12 most recent recorded findings** (`list_findings`: `[claim_type | confidence] claim`).

This ensures follow-up prompts within the same session (for example *"Compare their services and pricing"*) retain verified URLs and findings without blindly re-injecting megabytes of HTML.

## 3. Cross-Session History Search (`SqliteStore::search_history`)

Accessed via `/history [query]` (or `GET /api/history?q=...`):
- Runs SQL `LIKE` pattern matching across `findings` (`claim`), `sources` (`title`, `url`, `snippet`), and `sessions` (`title`).
- When `query` is empty, lists recent sessions cleanly (`WHERE title LIKE '%'`).
- Note: History is **workspace-scoped** (`<workspace>/.saptri/saptri.db`). There is no global semantic search or automatic cross-session recall injected into new sessions' system prompts.
