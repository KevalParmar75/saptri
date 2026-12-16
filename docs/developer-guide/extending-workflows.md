# Extending Workflows

Saptri supports three extension levels—from zero-code project configuration up to Rust orchestration changes.

## Level 1: Project Instructions & Policy (`RESEARCH.md` + `saptri.toml`)

- Add domain rules, source quality filters, and output structure expectations in `<workspace>/RESEARCH.md` (loaded automatically into the system prompt at session start).
- Adjust `max_turns`, `max_tool_calls`, `search_providers`, `session_token_budget`, `fallback_provider`/`fallback_model`, and `[tool_policies]` in `<workspace>/saptri.toml`.

## Level 2: External Tools via MCP (`saptri-mcp`)

Attach any stdio MCP server without modifying Rust code:

```toml
[mcp_servers.docs]
command = "python"
args = ["my_mcp_server.py"]
enabled = true
default_policy = "ask"
```

At startup (or via `/mcp add`), `McpManager` performs MCP `initialize` + `tools/list` + `resources/list` and registers every tool as `mcp__<server>__<tool>` under `[tool_policies]` control.

## Level 3: Rust Runtime Hooks (`crates/runtime/src/lib.rs`)

- **Custom loop / stopping rules**: Modify `run_turn` in `crates/runtime/src/lib.rs` (for example per-domain source quotas or post-turn self-critique passes).
- **Custom verification checks**: Extend `AgentRuntime::verify_session_findings` (for example enforcing primary-domain matches or temporal freshness checks on `SourceRecord::fetched_at`).
- **Custom report templates**: Extend `AgentRuntime::generate_structured_report` or expose an additional endpoint on `saptri-server` (`crates/server/src/lib.rs`).
