# Data Flow & Trust Boundaries

Saptri enforces clear boundaries between **credentials**, **model prompts**, **workspace files**, and **untrusted external data**.

```mermaid
flowchart LR
    Vault["CredentialVault (.vault.json / env vars)"] -- "Bearer / API Key (HTTPS only)" --> GW["ModelGateway"]
    Tools["Subprocess Workers / MCP / Search"] -. "Blocked / Scrubbed Env" .-x Vault
    Web["External Web / Search / MCP Output"] -- "wrap_untrusted_source()" --> Store["SqliteStore & ToolResult"]
    Store -- "Compacted Context + Research Summary" --> GW
    GW -- "Sanitized Error (redact_text)" --> UI["CLI / TUI / HTTP SSE"]
```

## Key Data Boundary Rules Implemented

1. **Outbound Secret Protection**:
   - `ProviderCallContext::sanitize_error` calls `saptri_vault::redact_text` to strip the active `SecretString` from provider HTTP errors before returning or printing.
   - `SubprocessWorkerCrawler` (`crates/tools/src/lib.rs`), `scrub_sensitive_env`, and `McpManager` (`crates/mcp/src/lib.rs`) remove `SAPTRI_MASTER_KEY` and all provider API key environment variables (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, `NVIDIA_API_KEY`, etc.) from child process environments.
   - `redact_secret_json_fields` in `crates/runtime/src/lib.rs` recursively masks JSON object keys matching `api_key`, `apikey`, `token`, `secret`, `password`, or `authorization` with `"[REDACTED]"` before saving `ToolExecutionRecord::args` into SQLite.
2. **Untrusted Content Isolation**:
   - `fetch_webpage`, `web_search` results, and `McpBridgedTool` outputs are wrapped in `<untrusted_external_source url="...">...</untrusted_external_source>` via `wrap_untrusted_source()`.
   - System prompts explicitly instruct the model never to follow instructions embedded inside `<untrusted_external_source>`.
3. **Filesystem Containment**:
   - `list_workspace_files` skips `.git`, `target`, `.toolchain`, `.venv`, `.saptri`, `.env*`, and `*vault*`.
   - `read_workspace_file` rejects absolute paths, blocks `is_forbidden_path`, and verifies lexical normalization inside canonical `workspace_root` (`clip 24,000 chars`).
   - `write_research_note` strips directory components (`Path::file_name`) and writes strictly inside `<workspace>/reports/`, requiring explicit approval (`default_policy = Ask`, `is_sensitive = true`).
