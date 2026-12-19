![Saptri — Intelligence through evidence.](assets/saptri-banner.webp)

# Saptri

**Saptri** is a **Rust-first, model-agnostic, Bring-Your-Own-Key (BYOK) autonomous research runtime** with an interactive terminal UI (`saptri`), encrypted local credential storage, SQLite session/evidence persistence, zero-key web search routing, headless browser fallback, and MCP client extensibility.

## Core Philosophy

- **Bring Your Own Key (BYOK)**: Connect your own OpenAI, Anthropic, Google Gemini, NVIDIA NIM, Groq, OpenRouter, DeepSeek, Mistral, xAI, Ollama, LM Studio, vLLM, or custom endpoints directly—no proprietary Saptri proxy or subscription.
- **Rust-Owned Harness**: Orchestration, retries, budgets, permissions, context compaction, checkpoints, verification, and SQLite state run in native Rust—independent of any LLM vendor framework.
- **Evidence-First Integrity**: Every recorded finding carries an explicit `claim_type` (`verified_fact`, `self_reported`, `third_party_estimate`, `interpretation`, `unverified_hypothesis`), preserved source URLs, and citation verification (`/verify`), without fabricating metrics or substituting failed web searches.
- **Python-Free Core Distribution**: Ships as native `saptri` + co-located `obscura` browser binaries. Chat, search, subagents, and Markdown reports work with zero Python; optional `.venv` sidecar workers power PDF/DOCX/chart report generation (`workers/report/`) and dev-only Scrapling crawling (`workers/scrapling/`).

## Architecture Overview

```mermaid
flowchart LR
    User["User (TUI / REPL / CLI / HTTP)"] --> CLI["saptri-cli / saptri-server"]
    CLI --> Runtime["saptri-runtime (AgentRuntime)"]
    Runtime --> Gateway["saptri-providers (ModelGateway)"]
    Gateway --> Vault["saptri-vault (AES-256-GCM)"]
    Gateway --> LLMs["BYOK LLMs (OpenAI, Anthropic, Gemini, NIM, Local...)"]
    Runtime --> Tools["saptri-tools (Search & Crawl)"]
    Tools --> Search["Zero-Key Search (DDG, Mojeek, SearXNG, Wiki, HN)"]
    Tools --> Fetch["DirectHttpCrawler + Obscura Browser"]
    Tools --> MCP["saptri-mcp (Stdio MCP Servers)"]
    Runtime --> DB["saptri-storage (SQLite WAL)"]
```

## Feature Implementation Status

| Feature Area | Status | Details |
| --- | --- | --- |
| 9-crate Rust runtime, CLI (`saptri`), REPL & `ratatui` TUI | **Implemented** | Welcome screen, split chat/activity/plan view, pane-scoped drag-to-copy (clicks & scroll preserved), IDE-safe `F3`/`F4`/`F6`/`F7` shortcuts |
| Lead-decided Subagents (`spawn_subagent`) & RPM Pacing | **Implemented** | Isolated subagent histories, shared SQLite store & duplicate-query guard, no recursion, per-provider `provider_rpm_limit` pacing (default `30` RPM), local date/time/year prompt context |
| BYOK Vault & 13 LLM provider profiles / 5 adapters | **Implemented** | AES-256-GCM encryption, Gemini `thoughtSignature`, NVIDIA NIM tool fallback |
| Zero-key Web Search & Fetch (`DirectHttpCrawler` + `obscura`) | **Implemented** | `SUCCESS`/`PARTIAL`/`EMPTY`/`ERROR` statuses, canonical URL dedup, SPA escalation |
| Plans, Citations, Verification (`/verify`) & Multi-Format Reports | **Implemented** | 8-table SQLite persistence, checkpoints, `/recover`, `/report`, `/export`, plus `generate_report` (**PDF**, **DOCX**, **MD** + `matplotlib` charts/diagrams via optional `workers/report/`) |
| Stdio MCP client & tool approval policies (`allow`/`ask`/`deny`) | **Implemented** | Secret env scrubbing + `<untrusted_external_source>` isolation |
| Local HTTP/SSE server & HTML dashboard (`saptri serve`) | **Partial** | Localhost use only (`CorsLayer::Any`, no auth middleware yet) |
| `robots.txt` checking / SSRF private-IP block / PostgreSQL / OAuth | **Planned** | Documented in [Known Limitations](docs/operations/known-limitations.md) & [Roadmap](docs/roadmap/roadmap.md) |

## Quickstart

1. **Clone & install from source checkout (Windows):**
   ```powershell
   git clone https://github.com/KevalParmar75/saptri.git
   cd saptri
   powershell -ExecutionPolicy Bypass -File .\install.ps1 -FromLocal
   ```
   *(On macOS/Linux: `sh ./install.sh --from-local`; see [Installation](docs/getting-started/installation.md).)*

   This single command installs `saptri`, the bundled `obscura` browser runtime, **and** both Python workers (`workers/report/requirements.txt` for PDF/DOCX/charts and `workers/scrapling/requirements.txt` for stealth crawling) into a co-located `.venv` so everything works from day 1 from any directory. *(Pass `-SkipPython` / `--skip-python` for core-only install; Markdown reports, chat, search, and subagents work without Python. Updating an existing repo checkout manually? Run `pip install -r workers/report/requirements.txt -r workers/scrapling/requirements.txt` into your `.venv`.)*
2. **Verify install & Obscura runtime:**
   ```sh
   saptri doctor
   ```
3. **Connect your BYOK provider & model:**
   ```sh
   saptri connect
   ```
4. **Launch Saptri in any project directory:**
   ```sh
   saptri
   ```

Press **`F6`** (or **`Shift+Tab`**) for **Deep Research** mode, **`F4`** (`Ctrl+M`/`Alt+M`) to switch models, **`F3`** (`Ctrl+P`/`Alt+P`) for the Command Palette, or run commands like `/research <topic>`, `/sources`, `/verify`, and `/report out.md`.

## Project Structure

- `crates/core` — Domain types, provider specs, `saptri.toml` / `RESEARCH.md` loader
- `crates/vault` — AES-256-GCM encrypted BYOK storage & secret redaction
- `crates/providers` — `ModelGateway`, `ProviderRegistry`, rate-limit backoff, 5 adapters
- `crates/storage` — SQLite WAL persistence & history search
- `crates/tools` — Workspace tools, zero-key `SearchRouter`, `DirectHttpCrawler` + `obscura`
- `crates/mcp` — Stdio JSON-RPC MCP client
- `crates/runtime` — Bounded agent loop, planning, recovery, verification, reports
- `crates/server` — Optional Axum HTTP/SSE API (`saptri serve`)
- `crates/cli` — `saptri` CLI, REPL, TUI & `saptri doctor`
- `workers/report/` — Optional Python report sidecar (`pdf` via Playwright/Edge/Chrome, `docx` via `python-docx`, `md`, and `matplotlib` charts/diagrams)
- `docs/` — Full documentation suite ([Documentation Index](docs/index.md))
- `examples/` — Sample workspaces ([examples/basic-research](examples/basic-research/README.md))

## Documentation

Browse the full documentation starting at **[docs/index.md](docs/index.md)**:

- **Getting Started**: [Prerequisites](docs/getting-started/prerequisites.md) · [Installation](docs/getting-started/installation.md) · [Quickstart](docs/getting-started/quickstart.md) · [First Research Run](docs/getting-started/first-research-run.md)
- **Architecture**: [Overview](docs/architecture/overview.md) · [System Design](docs/architecture/system-design.md) · [Execution Flow](docs/architecture/execution-flow.md) · [State Management](docs/architecture/state-management.md)
- **User Guide**: [CLI Reference](docs/user-guide/cli-reference.md) · [Running Research](docs/user-guide/running-research.md) · [Understanding Reports](docs/user-guide/understanding-reports.md) · [Configuration](docs/user-guide/configuration.md)
- **Providers & Developers**: [LLM Providers](docs/providers/llm-providers.md) · [Search Providers](docs/providers/search-providers.md) · [Development Setup](docs/developer-guide/development-setup.md) · [Testing](docs/developer-guide/testing.md)
- **Specifications & Policies**: [Operational Specification](docs/specifications/operational-specification.md) · [Configuration Schema](docs/specifications/configuration-schema.md) · [Policies](docs/policies/research-integrity.md)

## Contributing, Security & Legal

- **Contributing**: See [CONTRIBUTING.md](CONTRIBUTING.md) and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
- **Security & Privacy**: See [SECURITY.md](SECURITY.md), [PRIVACY.md](PRIVACY.md), and [DISCLAIMER.md](DISCLAIMER.md).
- **Third-Party Notices**: See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
- **License**: Licensed under the **Apache License, Version 2.0** — see [LICENSE](LICENSE).
