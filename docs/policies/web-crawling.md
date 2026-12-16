# Web Crawling Policy

## Scope & Intent

Saptri's web fetching (`DirectHttpCrawler`, bundled `obscura`, and optional dev `workers/scrapling/worker.py`) is intended strictly for lawful, user-directed research and evidence extraction from accessible webpages.

## Current Technical Controls

- **Explicit User Approval by Default**: `fetch_webpage` defaults to `ToolApprovalPolicy::Ask` so users explicitly authorize external URL fetches (or opt into workspace-level `"allow"`).
- **No Credential / Authentication Bypass**: Saptri never solves CAPTCHAs, attempts credential brute-forcing, or shares user LLM credentials with target websites. If Obscura encounters interactive CAPTCHA markers (`select all squares`, `verify you are human`, `cf-turnstile`, `g-recaptcha`, `hcaptcha`), it treats the page as blocked/unusable.
- **Size & Timeout Caps**: Fetches enforce a `25s` HTTP timeout (`28s` Obscura, `45s` Scrapling) and a `2 MiB` (`2,097,152` bytes) body limit (`MAX_FETCH_BYTES`).
- **Failed URL Caching**: Known failed URLs in a session are skipped unless `force = true`.

## Third-Party Crawling & Search Services Identified

- **DuckDuckGo** (`html.duckduckgo.com` / `lite.duckduckgo.com`) & **Mojeek** (`www.mojeek.com`): Free public search interfaces.
- **Wikipedia** (`en.wikipedia.org/w/api.php`) & **HN Algolia** (`hn.algolia.com/api/v1/search`): Reference APIs.
- **Optional SearXNG**: User-configured `SEARXNG_URL`.
- **Obscura** (`obscura` / `obscura-worker`): Co-located headless browser invoked with `--stealth --dump html` for JS SPAs and soft anti-bot blocks.

## Known Limitation (`robots.txt` Compliance)

- **Important**: `DirectHttpCrawler`, `fetch_via_obscura`, and `workers/scrapling/worker.py` do **NOT** currently fetch or parse `robots.txt` before accessing a URL, nor do they implement per-host crawl-delay throttling beyond `max_tool_concurrency` (`4`).
- Respecting site terms and `robots.txt` rules is currently a **user/operator responsibility** until automated `robots.txt` checking is implemented (see [Roadmap](../roadmap/roadmap.md)).
