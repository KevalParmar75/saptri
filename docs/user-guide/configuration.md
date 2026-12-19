# Configuration Guide

Saptri combines **user-level** configuration (provider endpoints & encrypted vault) with **project-level** workspace configuration (`saptri.toml` and `RESEARCH.md`).

For the full field-by-field schema, defaults, and env vars, see [Configuration Schema](../specifications/configuration-schema.md).

## Workspace Files (`saptri.toml` & `RESEARCH.md`)

Run `/config init` inside a project directory to generate defaults, or create `saptri.toml` manually:

```toml
name = "Market Research"
default_provider = "nvidia_nim"
default_model = "nvidia/nemotron-3-ultra-550b-a55b"
max_turns = 16
max_tool_concurrency = 4
max_tool_calls = 40
request_timeout_secs = 120
max_provider_concurrency = 2
provider_rpm_limit = 30
max_subagents = 3
subagent_max_turns = 5
subagent_max_tool_calls = 10
search_providers = ["duckduckgo", "mojeek", "wikipedia", "hn_algolia"]
include_reference_fallbacks = false
search_retry_limit = 2
max_search_provider_retries = 2

# Optional hard limits & fallback
# session_token_budget = 250000
# session_time_budget_secs = 300
# fallback_provider = "gemini"
# fallback_model = "gemini-2.5-flash"

[tool_policies]
web_search = "allow"
fetch_webpage = "ask"
write_research_note = "ask"
```

Save it as `<workspace>/saptri.toml`.

## Project Instructions (`RESEARCH.md`)

Place project-specific guidance in `<workspace>/RESEARCH.md`:

```markdown
# Project Research Rules
- Prefer official documentation and SEC/government filings over blog posts.
- Always record exact publication dates for statistics.
```

Saptri loads `RESEARCH.md` at session start and appends it to the system prompt. External webpage text can never override `RESEARCH.md` rules.

## Configuring MCP Servers

Add stdio MCP servers in `saptri.toml` or interactively via `/mcp add <name> <command> [args...]`:

```toml
[mcp_servers.filesystem]
command = "npx"
args = ["-y", "@modelcontextprotocol/server-filesystem", "."]
enabled = true
default_policy = "ask"
```

Registered MCP tools are exposed as `mcp__<server>__<tool>` and treated as untrusted external capabilities (`wrap_untrusted_source`).

## Environment Variables

- `SAPTRI_HOME`: Override global config/vault directory.
- `SAPTRI_MASTER_KEY`: Derive vault encryption key from env instead of on-disk `.vault.key`.
- `OBSCURA_BIN`: Explicit path to the `obscura` executable.
- `SEARXNG_URL`: Base URL for a self-hosted SearXNG JSON endpoint (activates `searxng` backend).
- `RUST_LOG`: Tracing verbosity filter (default: `warn`).
- Provider fallback keys: `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, `OPENROUTER_API_KEY`, `DEEPSEEK_API_KEY`, `GROQ_API_KEY`, `MISTRAL_API_KEY`, `XAI_API_KEY`, `NVIDIA_API_KEY`, `OLLAMA_API_KEY`, `LMSTUDIO_API_KEY`, `VLLM_API_KEY`, `CUSTOM_API_KEY`.
