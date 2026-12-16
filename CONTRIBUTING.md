# Contributing to Saptri

Thank you for your interest in contributing to **Saptri**. This repository follows a **Rust-first, BYOK, evidence-first** architecture.

## Core Architectural Rules

Before opening a pull request, please review [Operational Specification](docs/specifications/operational-specification.md) and these project boundaries:

1. **Rust owns the core runtime**: Orchestration, model gateway, vault, SQLite state, tool policies, verification, and CLI/TUI live in `crates/*`. Do not move core control flow into Python.
2. **No hardcoded secrets or proprietary keys**: Never commit `.env` files, API keys, `.saptri/`, or real credentials in tests or fixtures.
3. **Preserve documentation & capability honesty**: Never advertise unsupported model features, pricing, or unimplemented policies as working capabilities. Use `ModelCapabilities` validation where applicable.
4. **Tests use deterministic mocks**: Automated tests must not depend on live external LLM or search endpoints. Mark any live-network check `#[ignore]`.

## Development Setup

See [Development Setup](docs/developer-guide/development-setup.md) for full details. On Windows with the repo-local toolchain:

```powershell
# Run full workspace tests (outside network-restricted sandboxes so localhost mocks can bind)
powershell -ExecutionPolicy Bypass -File .\scripts\cargo.ps1 test --workspace --offline

# Build debug or release CLI binary
powershell -ExecutionPolicy Bypass -File .\scripts\cargo.ps1 build --release --bin saptri --offline
```

On macOS/Linux with standard `cargo`:

```sh
cargo test --workspace
cargo build --release --bin saptri
```

## Making Changes

- **Adding a model, search, or crawl provider**: See [Provider Development](docs/providers/provider-development.md).
- **Adding a tool**: See [Adding Tools](docs/developer-guide/adding-tools.md). Every tool MUST declare an explicit `ToolApprovalPolicy` and never expose credentials from `CredentialVault` or sensitive env vars.
- **UI changes**: Keep the TUI event-driven via `UiEvent` ([crates/cli/src/ui/events.rs](crates/cli/src/ui/events.rs)) without coupling runtime execution to Ratatui widgets.

## Pull Request Checklist

1. Code compiles cleanly with zero new compiler warnings.
2. Relevant unit and integration tests pass (`cargo test --workspace`), including new regression tests for your change.
3. Documentation in `README.md` or `docs/` is updated if CLI commands, config keys, providers, or contracts changed.
4. No secrets, personal session databases, or generated `reports/` artifacts are staged.

## Code of Conduct

All contributors are expected to abide by our [Code of Conduct](CODE_OF_CONDUCT.md).
