# System Design

Saptri's design is built around four structural invariants observed across the codebase:

## 1. Strict Rust Ownership of Control & State

All orchestration (`AgentRuntime`), HTTP provider calls (`ModelGateway`), SQLite persistence (`SqliteStore`), tool authorization (`ToolApprovalPolicy`), and UI rendering live in Rust crates. External capabilities—headless browser rendering (`obscura`), optional Python scraping (`workers/scrapling/worker.py`), and MCP servers (`saptri-mcp`)—run as **isolated child processes** with explicit I/O boundaries and scrubbed environments.

## 2. Credential & Workspace Isolation

- **Per-user global config/vault** (`$SAPTRI_HOME` or OS config dir `io.saptri.Saptri`):
  - `providers.json` stores endpoint URLs, protocol selection, and model metadata (never API keys).
  - `users/<user_id>/credentials.vault.json` stores AES-256-GCM ciphertexts bound via associated data (`AAD = "{user_id}:{provider_id}"`).
- **Per-workspace research state** (`<workspace>`):
  - `saptri.toml` and optional `RESEARCH.md`.
  - `.saptri/saptri.db`.
  - `reports/*.md` for exported Markdown reports and agent-written research notes.

Workspace tools enforce lexical & canonical containment inside `workspace_root` (`resolve_workspace_path`) and deny access to `.vault`, `.env`, `.saptri`, `.toolchain`, and `credentials` paths.

## 3. Replaceable Crawling & Zero-Key Search

`ToolRegistry` programs against the `CrawlProvider` and `SearchBackend` traits (`crates/tools`):
- By default (`WorkerConfig::BuiltinHttp`), Rust handles HTTP fetches via `DirectHttpCrawler` and automatically escalates to a co-located `obscura` binary (`discover_obscura_binary()`) on HTTP `403`/`429`/`503` blocks, `mode = "stealth"`, or thin JS SPA shells.
- If a contributor runs inside a repo checkout with `.venv` and `workers/scrapling/worker.py` (or configures `crawl_worker_command`), `WorkerConfig::discover` selects `SubprocessWorkerCrawler` over newline-delimited JSON stdin/stdout.

## 4. Provider-Independent Persistence

SQLite stores provider-neutral `Message` structs (`Role` + `Vec<ContentBlock>` + opaque `provider_metadata: Option<Value>`), allowing mid-session provider/model switching via `/model` or explicit rate-limit fallback without breaking conversation history. Provider adapters (`crates/providers/src/adapters/*`) serialize history and preserve provider-specific continuation state (such as Gemini `thoughtSignature` tokens).

## Architectural Gaps Identified in Audit

1. **Optional HTTP Server (`saptri serve`)**: Currently has `CorsLayer` (`AllowAny`) and no authentication token/session layer (`crates/server/src/lib.rs`). Intended strictly for localhost (`127.0.0.1`).
2. **Storage Backends**: Only SQLite (`rusqlite`) is implemented; PostgreSQL support is not implemented.
3. **Structured Output Enforcement**: `JsonSchemaOutput` capability checks exist in `ModelCapabilities`, but `generate_plan` currently prompts for JSON prose and uses `extract_json_block` fallback rather than passing `structured_output`.
