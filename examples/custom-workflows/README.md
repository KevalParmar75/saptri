# Custom Workflow (Reference Search, SearXNG & MCP) Example

Demonstrates customizing `search_providers`, enabling reference fallbacks (`wikipedia`, `hn_algolia`), wiring a local SearXNG instance (`searxng_url`), and registering an external stdio MCP server in `saptri.toml`.

## Run

1. Update `[mcp_servers]` paths/commands in `saptri.toml` if enabling an external MCP server (`enabled = true`).
2. Start Saptri:
   ```sh
   saptri -w examples/custom-workflows
   ```
3. Run `/config` to inspect active settings or `/mcp list` to view connected MCP tools.
