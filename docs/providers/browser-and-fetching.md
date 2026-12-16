# Browser & Webpage Fetching

Webpage retrieval implements the `CrawlProvider` trait in [crates/tools/src/lib.rs](../../crates/tools/src/lib.rs).

## Crawler Implementations

### 1. `DirectHttpCrawler` + Bundled `obscura` *(Default for End-User Installs)*

When no external crawl worker is discovered, `ToolRegistry` uses `DirectHttpCrawler`:
1. Validates URL scheme (`http` or `https`) and host.
2. Executes HTTP GET with `reqwest` (`25s` timeout, user-agent `Saptri-Fetcher/0.2`).
3. Enforces a `2 MB` body cap (`MAX_FETCH_BYTES`), marking `partial = true` if truncated or if invalid UTF-8 bytes are lossily decoded.
4. Handles HTTP status `>= 400`:
   - If status is `403`, `429`, or `503` for a non-loopback URL **and** `discover_obscura_binary()` finds `obscura`: escalates to `obscura --stealth --dump html <url>` (`28s` timeout) and parses the rendered DOM if non-CAPTCHA and `>= 140` text chars.
   - Otherwise returns an `HTTP <status>` error.
5. Handles JS SPA shells (`is_spa_shell`) or explicit `mode = "stealth"`:
   - Escalates non-loopback URLs to `obscura --stealth --dump html` if available, keeping the richer rendered text.
6. Extracts `title`, `meta description` / `og:description`, `<link rel="canonical">`, `h1`–`h3` headings (up to 20), visible text (clipped to 12,000 chars), and top 25 resolved HTTP(S) links.

### Obscura Discovery Order (`discover_obscura_binary`)

1. Explicit env var `OBSCURA_BIN` (if file exists).
2. Ancestors (depth 4) of current working directory and `current_exe().parent()`:
   - `<root>/obscura/<bin>` *(standard installed bundle)*
   - `<root>/.toolchain/obscura/<bin>` *(dev checkout)*
   - `<root>/.toolchain/<bin>`
   - `<root>/<bin>`
3. System `PATH`.

### 2. Optional `SubprocessWorkerCrawler` (`workers/scrapling/worker.py`)

If a repo checkout contains `.venv` + `workers/scrapling/worker.py` (or `crawl_worker_command` is set in `saptri.toml`), `WorkerConfig::discover` selects `SubprocessWorkerCrawler`:
- Communicates via newline-delimited JSON over stdin/stdout with scrubbed secrets.
- Supports Scrapling `Fetcher.get(..., stealthy_headers=True)`, CSS `selector` extraction, `StealthyFetcher`, and Obscura escalation if the worker hits thin SPA shells or anti-bot errors.

## Session Failed-URL Cache

`FetchWebpageTool` tracks failed canonical URLs per `session_id` in memory (`failed_urls`). Subsequent requests to the same failed URL in the same session are skipped with `Fetch skipped` unless `force = true` is explicitly passed.
