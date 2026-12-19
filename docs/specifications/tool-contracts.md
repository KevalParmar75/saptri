# Tool Contracts

Defines every built-in tool registered by `ToolRegistry` ([crates/tools/src/lib.rs](../../crates/tools/src/lib.rs)).

## Built-In Tools

| Tool Name | Default Policy | Sensitive | Required Args | Optional Args |
| --- | --- | --- | --- | --- |
| `list_workspace_files` | `Allow` | No | — | `subdir` |
| `read_workspace_file` | `Allow` | No | `path` | — |
| `write_research_note` | `Ask` | **Yes** | `filename`, `content` | — |
| `generate_report` | `Ask` | **Yes** | `title`, `sections[]` | `filename`, `formats[]` (`pdf`\|`docx`\|`md`), `subtitle`, `author`, `date`, `executive_summary`, `sources[]` |
| `record_source` | `Allow` | No | `url`, `title`, `snippet` | — |
| `record_finding` | `Allow` | No | `claim`, `evidence[]`, `confidence` | `claim_type` |
| `update_plan_step` | `Allow` | No | `step_number` (>=1), `status` | — |
| `web_search` | `Allow` | No | `query` | `max_results` (1..15), `provider`, `scope` (`web`\|`reference`\|`all`) |
| `fetch_webpage` | `Ask` | No | `url` | `mode` (`fast`\|`stealth`), `selector`, `force` (bool) |
| `spawn_subagent` *(runtime-owned, Lead only)* | `runtime:subagent` | No | `task` | `role`, `context` |

## Output & Observability Contract (`ObservedToolOutput`)

Every observed tool invocation records a `ToolExecutionRecord` containing:
- `status`: `SUCCESS`, `PARTIAL`, `EMPTY`, `ERROR`, `policy:deny`, `user:denied`, `budget:max_tool_calls`, `guard:duplicate_query`, `guard:search_retry_limit`, `guard:max_subagents`, or `guard:invalid_args`.
- `provider_used`: e.g., `"duckduckgo, mojeek"` or `"direct_http"` / `"scrapling_worker"`.
- `duration_ms`: Elapsed wall-clock execution time in milliseconds.
- `result_count`: Integer count (`0` on error/empty).
- `error_detail`: Diagnostic detail on failures or partial warnings.

## MCP Bridged Tools (`mcp__<server>__<tool>`)

- `default_policy`: Inherits `McpServerConfig::default_policy` (defaults to `"ask"`), overridable via `[tool_policies]`.
- `is_sensitive()`: Always `false` unless configured as `"deny"`/`"ask"` via policy.
- Output content is always wrapped in `wrap_untrusted_source("mcp:<server>:<tool>", text)`.
