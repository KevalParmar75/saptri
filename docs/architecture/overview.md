# Architecture Overview

Saptri is organized as a **9-crate Cargo workspace** where Rust owns orchestration, BYOK credentials, model protocol translation, persistence, tool policies, verification, and terminal/HTTP interfaces.

## Cargo Workspace Topology

```mermaid
flowchart TD
    CLI["saptri-cli (CLI, REPL & Ratatui TUI)"] --> Runtime["saptri-runtime (AgentRuntime, Planner, Verifier)"]
    CLI --> Server["saptri-server (Optional Axum HTTP/SSE & HTML UI)"]
    CLI --> Connect["connect.rs (/connect BYOK Wizard)"]
    Server --> Runtime
    Runtime --> Providers["saptri-providers (ModelGateway, Registry, Adapters)"]
    Runtime --> Tools["saptri-tools (SearchRouter, Crawler, Built-ins)"]
    Runtime --> Storage["saptri-storage (SqliteStore)"]
    Runtime --> Vault["saptri-vault (AES-256-GCM CredentialVault)"]
    Providers --> Vault
    Tools --> MCP["saptri-mcp (Stdio JSON-RPC 2.0 Client)"]
    Tools --> Storage
    Tools --> Providers
    Core["saptri-core (Domain Types, Errors, Workspace Config)"]
    CLI --> Core
    Server --> Core
    Runtime --> Core
    Tools --> Core
    MCP --> Core
    Providers --> Core
    Storage --> Core
    Vault --> Core
    Tools -. "Optional subprocess (JSON stdin/stdout)" .-> Scrapling["workers/scrapling/worker.py (Dev .venv)"]
    Tools -. "CLI --stealth --dump html" .-> Obscura["obscura / obscura-worker (Bundled Binary)"]
```

## Crate Responsibilities

| Crate | Path | Responsibility |
| --- | --- | --- |
| `saptri-core` | `crates/core` | Domain structs (`Session`, `Message`, `SourceRecord`, `FindingRecord`, `ResearchPlan`), `ProviderKind` / `ApiProtocol`, `ResearchError`, `ProjectConfig`, `ResearchWorkspace`, `wrap_untrusted_source` |
| `saptri-vault` | `crates/vault` | Per-user AES-256-GCM encrypted API key storage (`CredentialVault`), master key resolution, `redact_text` secret scrubbing |
| `saptri-providers` | `crates/providers` | `ModelProvider` trait, `ModelGateway`, `ProviderRegistry`, `RateLimitTracker`, `ModelCapabilityRegistry`, protocol adapters (`openai_chat`, `openai_responses`, `anthropic`, `gemini`, `nvidia_nim`), SSE parser |
| `saptri-storage` | `crates/storage` | Bundled SQLite store (`SqliteStore`) for 8 relational tables, WAL mode, empty-session pruning, LIKE-based history search |
| `saptri-mcp` | `crates/mcp` | Stdio MCP client (`McpClient`, `McpManager`) with tool discovery, resource reading, secret env scrubbing, and untrusted output wrapping |
| `saptri-tools` | `crates/tools` | `Tool` trait, `ToolRegistry`, 7 built-in tools, `SearchRouter` (zero-key engines), `CrawlProvider` (`DirectHttpCrawler`, Obscura escalation, `SubprocessWorkerCrawler`) |
| `saptri-runtime` | `crates/runtime` | `AgentRuntime` turn loop, `generate_plan`, context compaction, approval checks, checkpointing/recovery, `verify_session_findings`, Markdown report exporter |
| `saptri-server` | `crates/server` | Optional Axum REST + SSE server and single-page inline HTML dashboard (`saptri serve`) |
| `saptri-cli` | `crates/cli` | `clap` CLI entry point, `saptri doctor`, interactive plain REPL, full-screen `ratatui` TUI, and `/connect` wizard |
