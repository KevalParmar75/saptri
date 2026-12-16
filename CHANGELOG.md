# Changelog

All notable changes to **Saptri** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and crate versions currently share `0.1.0` in [Cargo.toml](Cargo.toml).

## [Unreleased]

### Changed
- Fixed duplicate `New session` tabs in the welcome screen by pruning empty placeholder sessions (`SqliteStore::prune_empty_sessions`) and reusing an active empty session on `F7` / `Ctrl+N` / `/new`.
- Added universal non-conflicting F-key and `Alt` keyboard shortcut aliases (`F3`/`Alt+P`, `F4`/`Alt+M`, `F6`/`Alt+T`, `F7`/`Alt+N`, `F8`, `F9`) and Windows Terminal Win32 Input Mode (`?9001h`) alongside Unix keyboard enhancement flags.
- Added `saptri doctor` CLI subcommand, co-located `obscura/` binary discovery, `install.ps1`, `install.sh`, and `scripts/package-release.ps1` for self-contained Python-free end-user distribution.
- Switched default search infrastructure to zero-API-key providers (`duckduckgo`, `mojeek`, optional self-hosted `searxng`, plus reference backends `wikipedia` and `hn_algolia`) and integrated optional `obscura` headless Chromium fallback.
- Added comprehensive open-source documentation suite under `docs/`, `examples/`, and root governance files.

## [0.1.0] — Initial Vertical Implementation

### Added
- 9-crate modular Rust workspace (`core`, `vault`, `providers`, `storage`, `tools`, `mcp`, `runtime`, `server`, `cli`).
- BYOK encrypted-at-rest credential vault (`aes-gcm`, per-user isolation, secret redaction) and `/connect` wizard supporting 13 provider kinds and 5 API protocols (including Gemini `thoughtSignature` preservation and NVIDIA NIM parameter fallback).
- Provider-aware `ModelGateway` with rate-limit header tracking (`Retry-After`, `x-ratelimit-*`), exponential backoff with jitter, bounded concurrency, and optional explicit fallback model.
- SQLite persistence (`rusqlite` bundled) for sessions, messages, checkpoints, tool execution telemetry, deduplicated sources, typed findings (`claim_type`), plans, token usage logs, and history search.
- Evidence-oriented runtime (`AgentRuntime`) with approval policies (`allow`, `ask`, `deny`), duplicate-query detection, search retry limits, context compaction, claim verification (`VerificationReport`), and Markdown report export.
- Interactive Ratatui terminal UI with Welcome screen, split conversation/activity/plan view, Node Link thinking animation, mouse wheel/click navigation, approval modal, and command palette.
- Isolated stdio JSON-RPC MCP client (`saptri-mcp`), optional Axum HTTP/SSE dashboard (`saptri serve`), and optional dev-only Python Scrapling worker (`workers/scrapling/worker.py`).
