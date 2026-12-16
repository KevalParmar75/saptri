# Testing Guide

Saptri enforces deterministic automated tests across all crates using local SQLite tempdirs (`tempfile`) and mocked HTTP / `ModelProvider` implementations.

## Running the Workspace Suite

On Windows with the repo-local toolchain:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\cargo.ps1 test --workspace --offline
```

On Unix:

```sh
cargo test --workspace
```

> [!IMPORTANT]
> If running tests inside a network-restricted sandbox on Windows, tests that bind ephemeral localhost HTTP servers (`crates/runtime/tests/audit_pipeline.rs`, `crates/tools/tests/search_and_fetch.rs`, `crates/server/tests/http_api.rs`) fail with Windows socket error `os error 10013` unless local loopback binding is permitted.

## Test Coverage Breakdown

- **`saptri-cli`** (`15` unit tests): TUI layout/wrapping, markdown rendering, approval async bridge, streaming/expand/cancel, Thinking collapse, shortcut dispatch (`F3`/`F4`/`F6`/`F7`/`Alt`/`Ctrl`/`BackTab`), session hydration, empty session non-duplication, mouse scroll/click.
- **`saptri-runtime`** (`1` unit + `16` integration tests across `audit_pipeline.rs`, `gemini_thought_signatures.rs`, `phase4_phase5.rs`):
  - Tool loop + mid-session provider switching.
  - Approved, session-scoped, sensitive, and denied tool execution.
  - Rate limit (`Retry-After`) + single usage emission + model fallback.
  - Duplicate query pause, search retry halting, budget enforcement, compaction.
  - NVIDIA NIM auth validation & capability checks; Gemini `thoughtSignature` roundtrips & parallel ordering.
  - Dangling tool crash recovery, citation verification, unsupported ranking warnings, MCP policy enforcement.
- **`saptri-tools`** (`4` unit + `9` automated + `2 #[ignore]` live tests in `search_and_fetch.rs`):
  - Workspace path traversal blocking, `.env`/`.vault`/`.saptri` blocking, untrusted wrapping.
  - Obscura binary discovery, DDG parsing, Scrapling worker secret scrubbing & Unicode sanitization.
  - Search `SUCCESS` / `EMPTY` / `PARTIAL` / `ERROR`, canonical URL dedup, redirects, 404s, invalid UTF-8 lossy recovery.
- **`saptri-providers`** (`6` unit tests): Retry header parsing, NIM capability inference, unsupported capability errors, inline tool markup stream filtering, registry persistence.
- **`saptri-storage`** (`2` unit tests): Session persistence/model switch and `prune_empty_sessions`.
- **`saptri-vault`** (`1` unit test): AES-256-GCM encryption/decryption and per-user isolation.
- **`saptri-mcp`** (`1` integration test in `mcp_stdio_roundtrip.rs`): Stdio JSON-RPC roundtrip + key scrubbing.
- **`saptri-server`** (`1` integration test in `http_api.rs`): Health, providers, sessions, verify, history without key leaks.

## Manual Live Integration Tests (`#[ignore]`)

Run explicitly when live internet access is available:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\cargo.ps1 test -p saptri-tools --test search_and_fetch -- --ignored
```
