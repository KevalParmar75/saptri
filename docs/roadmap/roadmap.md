# Saptri Roadmap

Reflects actual milestone progress audited in the repository versus remaining engineering work.

## Completed Foundation (`v0.1.0`)

- **Core Runtime & BYOK**: 9-crate Rust workspace, AES-256-GCM encrypted vault, `/connect` wizard, 13 provider profiles, 5 wire adapters (including Gemini `thoughtSignature` preservation & NIM fallbacks).
- **Search, Fetching & Reliability**: Zero-key search router (`duckduckgo`, `mojeek`, `searxng`, `wikipedia`, `hn_algolia`), `DirectHttpCrawler` + co-located `obscura` escalation, rate-limit header tracking + jittered backoff + fallback model, duplicate-query and search-retry guards.
- **Verification & Persistence**: SQLite 8-table schema, turn checkpoints, crash recovery (`/recover`), typed `claim_type` findings, `/verify`, `/report`, `/export`, `/history`, stdio MCP client.
- **Terminal UX & Distribution**: `ratatui` TUI (Welcome + active split workspace, `Saptri` wordmark, mouse & IDE-safe F-key shortcuts), `saptri doctor`, `install.ps1` / `install.sh`, and `scripts/package-release.ps1`.

## Short-Term Open-Source & Security Hardening

1. **Add `.github/workflows/release.yml`** to build and publish all-in-one archives (`saptri` + `obscura`) + `SHA256SUMS` for Windows, Linux (`x86_64`/`aarch64`), and macOS (`x86_64`/`aarch64`).
2. **Harden `saptri serve` & SSRF**: Require bearer token auth + strict localhost CORS on `saptri serve`, and block private/metadata IP ranges (e.g., `169.254.169.254`, RFC-1918) in `DirectHttpCrawler` unless explicitly opted in.
3. **Native CSS `selector` + `robots.txt` check** in `DirectHttpCrawler` (closing parity with the optional dev Scrapling worker).

## Longer-Term Architecture Extensions

- **Distinct `Deep Research` budgets & sub-query fan-out** (`DeepResearch` expanding turn/tool budgets automatically).
- **Replaceable Crawlee worker** (`CrawlProvider` / `crawl_worker_command` documentation + reference JS worker).
- **Optional PostgreSQL storage backend** behind a `StorageBackend` trait for multi-user deployments.
- **Package manager distribution** (Homebrew formula, Scoop/Winget manifest).
