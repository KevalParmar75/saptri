# Research & Fetch Modes

Saptri has two distinct "mode" concepts—one for **planning behavior**, and one for **webpage fetching**.

## 1. Agent Modes (`Research` vs `Deep Research`)

Toggle on the Welcome screen or active session via **`F6`**, **`Shift+Tab`**, **`Alt+T`**, or clicking the mode label in the prompt card:

- **`Research`** *(default)*:
  - Runs `AgentRuntime::run_turn` directly.
  - Suitable for direct technical questions, workspace exploration, single-topic synthesis, or follow-ups.
- **`Deep Research`** *(also triggered explicitly by `/research <topic>`)*:
  - Calls `AgentRuntime::generate_plan` first to persist a 3–6 step `ResearchPlan` (if the active model supports `tool_calling`).
  - Wraps the topic in explicit instructions enforcing candidate discovery, `fetch_webpage` verification, entity classification, `record_source`, `record_finding` with `claim_type`, and plan step tracking (`update_plan_step`).

## 2. Webpage Fetch Modes (`fast` vs `stealth`)

The `fetch_webpage` tool accepts an optional `mode` parameter (`"fast"` or `"stealth"`):

- **`"fast"`** *(default)*:
  - Performs direct HTTP fetch (`DirectHttpCrawler`, 25s timeout) or Scrapling `Fetcher.get` if the dev Python worker is active.
  - Automatically escalates to headless `obscura` (`--stealth --dump html`) if HTTP returns `403`/`429`/`503` (for non-loopback URLs) or if the returned HTML looks like an unrendered JS SPA shell (`is_spa_shell`).
- **`"stealth"`**:
  - Forces headless rendering immediately (via `obscura` when `DirectHttpCrawler` is active, or `StealthyFetcher` when the optional Scrapling worker is active) for JavaScript-heavy sites.
