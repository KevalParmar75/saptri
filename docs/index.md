# Saptri Documentation

Welcome to the documentation for **Saptri** (`saptri`)—a Rust-first, model-agnostic, Bring-Your-Own-Key (BYOK) autonomous research runtime.

> [!NOTE]
> Every document in this suite reflects the **actual implementation inspected in `crates/*`, `scripts/*`, `install.*`, and `workers/*`**. Planned or unimplemented capabilities are explicitly labeled rather than presented as working features.

## Quick Navigation

- **Getting Started**
  - [Prerequisites](getting-started/prerequisites.md)
  - [Installation](getting-started/installation.md)
  - [Quickstart](getting-started/quickstart.md)
  - [First Research Run](getting-started/first-research-run.md)
- **Architecture**
  - [Architecture Overview](architecture/overview.md)
  - [System Design](architecture/system-design.md)
  - [Execution Flow](architecture/execution-flow.md)
  - [Agent Architecture](architecture/agent-architecture.md)
  - [Orchestration](architecture/orchestration.md)
  - [State Management](architecture/state-management.md)
  - [Memory System](architecture/memory-system.md)
  - [Data Flow](architecture/data-flow.md)
- **User Guide**
  - [CLI & TUI Reference](user-guide/cli-reference.md)
  - [Running Research](user-guide/running-research.md)
  - [Sessions & History](user-guide/sessions.md)
  - [Understanding Reports](user-guide/understanding-reports.md)
  - [Research & Fetch Modes](user-guide/research-modes.md)
  - [Configuration](user-guide/configuration.md)
- **Providers & Fetching**
  - [Provider Abstraction Overview](providers/overview.md)
  - [LLM Providers](providers/llm-providers.md)
  - [Search Providers](providers/search-providers.md)
  - [Browser & Fetching](providers/browser-and-fetching.md)
  - [Provider Development](providers/provider-development.md)
- **Developer Guide**
  - [Development Setup](developer-guide/development-setup.md)
  - [Adding Agents](developer-guide/adding-agents.md)
  - [Adding Tools](developer-guide/adding-tools.md)
  - [Extending Workflows](developer-guide/extending-workflows.md)
  - [Testing](developer-guide/testing.md)
  - [Debugging](developer-guide/debugging.md)
- **Specifications**
  - [Operational Specification](specifications/operational-specification.md) *(Authoritative Behavioral Contract)*
  - [Agent Contracts](specifications/agent-contracts.md)
  - [Tool Contracts](specifications/tool-contracts.md)
  - [Evidence Schema](specifications/evidence-schema.md)
  - [Output Schema](specifications/output-schema.md)
  - [Configuration Schema](specifications/configuration-schema.md)
- **Policies**
  - [Research Integrity](policies/research-integrity.md)
  - [Evidence & Sources](policies/evidence-and-sources.md)
  - [Agent Execution](policies/agent-execution.md)
  - [Failure Handling](policies/failure-handling.md)
  - [Security](policies/security.md)
  - [Privacy & Data Retention](policies/privacy-and-data-retention.md)
  - [Web Crawling](policies/web-crawling.md)
- **Operations & Roadmap**
  - [Troubleshooting](operations/troubleshooting.md)
  - [Logging & Monitoring](operations/logging-and-monitoring.md)
  - [Performance](operations/performance.md)
  - [Known Limitations](operations/known-limitations.md)
  - [Roadmap](roadmap/roadmap.md)

## Implementation Status Matrix

| Capability | Status | Notes / Code Basis |
| --- | --- | --- |
| 9-crate Rust workspace & CLI (`saptri`) | **IMPLEMENTED** | `Cargo.toml`, `crates/cli/src/main.rs` |
| Interactive Ratatui TUI (Welcome, Chat, Activity, Plan, Dialogs) | **IMPLEMENTED** | `crates/cli/src/ui/*`, `crossterm`, `ratatui` |
| Plain sequential REPL & single-shot `saptri ask` | **IMPLEMENTED** | `crates/cli/src/main.rs` (`--plain`, `ask`) |
| BYOK Vault (AES-256-GCM, per-user isolation, redaction) | **IMPLEMENTED** | `crates/vault/src/lib.rs` |
| 13 `ProviderKind` profiles & 5 `ApiProtocol` adapters | **IMPLEMENTED** | `crates/core/src/provider.rs`, `crates/providers/src/adapters/*` |
| Gemini `thoughtSignature` preservation & NVIDIA NIM fallback | **IMPLEMENTED** | `adapters/gemini.rs`, `adapters/nvidia_nim.rs` |
| Zero-key Web Search (`duckduckgo`, `mojeek`, `wikipedia`, `hn_algolia`, `searxng`) | **IMPLEMENTED** | `crates/tools/src/search.rs`, `crates/tools/src/lib.rs` |
| HTTP fetching + Obscura headless Chromium escalation | **IMPLEMENTED** | `DirectHttpCrawler`, `fetch_via_obscura` in `crates/tools/src/lib.rs` |
| Optional Python Scrapling worker (dev `.venv`) | **IMPLEMENTED** | `workers/scrapling/worker.py`, `SubprocessWorkerCrawler` |
| Structured plan, evidence, verification & Markdown reports | **IMPLEMENTED** | `AgentRuntime` in `crates/runtime/src/lib.rs` |
| SQLite persistence, checkpoints & dangling-tool recovery | **IMPLEMENTED** | `SqliteStore` in `crates/storage/src/lib.rs`, `recover_session` |
| MCP stdio JSON-RPC client | **IMPLEMENTED** | `crates/mcp/src/lib.rs` |
| `saptri doctor` & local installers (`install.ps1`, `install.sh`) | **IMPLEMENTED** | `crates/cli/src/main.rs`, `install.ps1`, `install.sh` |
| Tool approval workflow (`allow`, `ask`, `deny`, `sensitive`) | **IMPLEMENTED** | `ToolApprovalPolicy`, `TuiApprovalHandler` |
| Rate-limit header tracking, jittered backoff & explicit fallback | **IMPLEMENTED** | `RateLimitTracker`, `ModelGateway`, `run_turn` |
| Local Axum HTTP/SSE server & HTML dashboard (`saptri serve`) | **PARTIALLY IMPLEMENTED** | Functional API/dashboard; lacks auth middleware & uses `CorsLayer::Any` |
| Model `ModelCapabilities` heuristics | **PARTIALLY IMPLEMENTED** | Pattern-matched defaults (`ModelCapabilityRegistry::infer`), not live capability discovery |
| `json_schema` structured outputs on `CompletionRequest` | **PARTIALLY IMPLEMENTED** | Capability flag & validation exist; `AgentRuntime` planner parses raw JSON text without passing `structured_output` |
| `Deep Research` mode (`ResearchMode::DeepResearch`) | **PARTIALLY IMPLEMENTED** | Pre-generates a 3–6 step plan; uses same `max_turns` & tool budgets as standard mode |
| GitHub Actions release CI (`.github/workflows/release.yml`) | **PLANNED** | Packaging scripts exist (`scripts/package-release.ps1`); CI workflow not yet added |
| Repository `LICENSE` | **IMPLEMENTED** | Apache License, Version 2.0 (`LICENSE`, `Cargo.toml`) |
