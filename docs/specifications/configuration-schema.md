# Configuration Schema & Environment Reference

Complete configuration reference verified directly against `ProjectConfig` ([crates/core/src/workspace.rs](../../crates/core/src/workspace.rs)) and runtime lookup code.

## Workspace Configuration (`saptri.toml`)

| Key | Type | Required | Default | Valid Values / Constraints | Security Notes |
| --- | --- | --- | --- | --- | --- |
| `name` | `string` | No | `"Saptri Project"` | Any non-empty display label | Non-sensitive |
| `default_provider` | `string \| null` | No | `None` | Configured provider profile ID (e.g. `"nvidia_nim"`, `"gemini"`) | Never put API keys here |
| `default_model` | `string \| null` | No | `None` | Model ID on `default_provider` | — |
| `max_turns` | `usize` | No | `16` | Integer `>= 1` (`1` enforced floor) | Prevents runaway loops |
| `max_tool_concurrency` | `usize` | No | `4` | Integer `>= 1` | Caps parallel tool semaphore |
| `request_timeout_secs` | `u64` | No | `120` | Seconds (`>= 10` enforced floor) | HTTP timeout for LLM calls |
| `tool_policies` | `table<string, string>` | No | `{}` | Map `<tool_name> = "allow" \| "ask" \| "deny"` | Prefer `"ask"` for write/network/MCP tools |
| `crawl_worker_command` | `string \| null` | No | `None` | Explicit command string (e.g. `"python workers/scrapling/worker.py"`) | Child env scrubbed of API keys |
| `search_providers` | `array<string>` | No | `["duckduckgo", "mojeek", "wikipedia", "hn_algolia"]` | Subset/order of `duckduckgo`, `mojeek`, `searxng`, `wikipedia`, `hn_algolia` | No keys required |
| `searxng_url` | `string \| null` | No | `None` | Base URL (e.g. `"http://127.0.0.1:8888"`) | Use trusted SearXNG instances only |
| `max_provider_concurrency` | `usize` | No | `2` | Integer `>= 1` | Prevents rate-limit spikes |
| `provider_rpm_limit` | `u32 \| null` | No | `Some(30)` | Requests/min per provider (`None` or `0` disables) | Paces outbound LLM calls (`RateLimitTracker::wait_for_slot`) |
| `max_subagents` | `usize` | No | `3` | Integer `>= 0` (`0` disables `spawn_subagent`) | Hard cap on subagents spawned per `run_turn` |
| `subagent_max_turns` | `usize` | No | `5` | Integer `>= 1` | Max LLM turns per subagent |
| `subagent_max_tool_calls` | `usize` | No | `10` | Integer `>= 1` | Max tool calls per subagent |
| `session_token_budget` | `u64 \| null` | No | `None` | Total token limit per run | Hard stop (`BudgetExceeded`) |
| `fallback_provider` | `string \| null` | No | `None` | Provider ID for `RateLimited` fallback | Both provider & model must be set |
| `fallback_model` | `string \| null` | No | `None` | Model ID on `fallback_provider` | — |
| `max_context_messages` | `usize` | No | `12` | Integer (`>= 4` floor) | Full-detail recent message window |
| `max_tool_result_chars` | `usize` | No | `4000` | Integer (`>= 400` floor) | Truncates recent tool outputs in prompt |
| `max_tool_calls` | `usize` | No | `40` | Integer `>= 1` | Hard tool call cap per run |
| `search_retry_limit` | `usize` | No | `2` | Integer `>= 0` | Consecutive search `EMPTY`/`ERROR` allowance before stopping |
| `max_search_provider_retries` | `usize` | No | `2` | Integer `>= 0` | Per-backend transient retries per search call |
| `session_time_budget_secs` | `u64 \| null` | No | `None` | Seconds limit per `run_turn` | Hard wall-clock stop (`BudgetExceeded`) |
| `include_reference_fallbacks` | `bool` | No | `false` | `true` \| `false` | If `true`, includes `wikipedia`/`hn_algolia` in `scope="web"` searches |
| `mcp_servers` | `table<string, McpServerConfig>` | No | `{}` | `{ command, args, env, enabled, default_policy }` | Untrusted external process; keys scrubbed except explicit `cfg.env` |

## Environment Variables

| Variable | Purpose | Default / Behavior | Security Considerations |
| --- | --- | --- | --- |
| `SAPTRI_HOME` | Override global config & vault directory | OS user config dir (`io.saptri.Saptri`) | Protect directory permissions |
| `SAPTRI_MASTER_KEY` | Derive AES-256-GCM master key in memory (`SHA-256`) instead of `.vault.key` | Unset (auto-generates random `.vault.key`) | Scrubbed from child workers & MCP servers |
| `OBSCURA_BIN` | Explicit path to `obscura` executable | Auto-discovered in `obscura/`, `.toolchain/obscura/`, `PATH` | Point only to trusted verified binary |
| `SEARXNG_URL` | Activate self-hosted SearXNG JSON search | Unset unless `searxng_url` in `saptri.toml` | Search queries sent to this URL |
| `RUST_LOG` | `tracing` log level filter | `"warn"` | Keys are redacted from HTTP errors |
| `SAPTRI_REPO` / `SAPTRI_INSTALL_DIR` | Installer overrides (`install.ps1` / `install.sh`) | `KevalParmar75/saptri` / `%LOCALAPPDATA%\Saptri\bin` / `~/.local/bin` | Release assets checked against `SHA256SUMS` |
| Provider keys (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, `OPENROUTER_API_KEY`, `DEEPSEEK_API_KEY`, `GROQ_API_KEY`, `MISTRAL_API_KEY`, `XAI_API_KEY`, `NVIDIA_API_KEY`, `OLLAMA_API_KEY`, `LMSTUDIO_API_KEY`, `VLLM_API_KEY`, `CUSTOM_API_KEY`) | Env fallback if no encrypted vault entry exists | Unset | Encrypted vault preferred over plaintext shell env |
