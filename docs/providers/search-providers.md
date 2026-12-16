# Search Providers

Saptri's search subsystem (`crates/tools/src/search.rs` and `build_search_router_with_config` in `crates/tools/src/lib.rs`) uses **zero-API-key search providers** out of the box, removing earlier Tavily/Brave/Serper dependencies.

## Built-In Backends

| Provider ID | Tier (`SearchProviderTier`) | Mechanism | Configuration |
| --- | --- | --- | --- |
| `duckduckgo` | `Web` | `CrawlProvider::search_engine("duckduckgo", ...)` (HTML + Lite endpoints, plus Obscura stealth browser fallback on anti-bot `202`/`403`/challenge) | Built-in default |
| `mojeek` | `Web` | `MojeekSearchBackend` (`https://www.mojeek.com/search`) or Scrapling worker when `.venv` active | Built-in default |
| `searxng` | `Web` | `SearxngSearchBackend` (`<base>/search?q=...&format=json`) | Activated when `SEARXNG_URL` or `saptri.toml` `searxng_url` is set |
| `wikipedia` | `Reference` | MediaWiki API (`https://en.wikipedia.org/w/api.php`) | Built-in; opt-in via `scope="reference"`/`"all"` or `include_reference_fallbacks = true` |
| `hn_algolia` | `Reference` | Hacker News Algolia API (`https://hn.algolia.com/api/v1/search`) | Built-in; opt-in via `scope="reference"`/`"all"` or `include_reference_fallbacks = true` |

Default `search_providers` in `ProjectConfig`: `["duckduckgo", "mojeek", "wikipedia", "hn_algolia"]`, with `include_reference_fallbacks = false`.

## Scoping & Tier Separation

- **`scope = "web"`** *(default)*: Queries `Web`-tier engines only (`duckduckgo`, `mojeek`, and configured `searxng`). Reference providers (`wikipedia`, `hn_algolia`) are **excluded** unless `include_reference_fallbacks = true`, preventing Wikipedia pages from silently substituting failed commercial web queries.
- **`scope = "reference"`**: Queries only `Reference` backends (`wikipedia`, `hn_algolia`).
- **`scope = "all"`**: Queries all configured backends.
- **`provider = "<id>"`**: Targets a single backend explicitly.

## Explicit Search Outcomes (`SearchStatus`)

`SearchRouter::search_with_options` deduplicates results using `canonicalize_url` (lowercases scheme/host, strips `www.`, strips fragment and tracking parameters `utm_*`, `fbclid`, `gclid`, `mc_cid`, `mc_eid`, `igshid`, `ref`, `ref_src`, sorts query params) and returns one of four statuses:

- **`SUCCESS`**: >= 1 deduplicated result with zero operational backend errors.
- **`PARTIAL`**: >= 1 result from at least one backend while another backend errored.
- **`EMPTY`**: Backends responded cleanly (HTTP 200) with 0 results and zero operational errors.
- **`ERROR`**: Zero results and at least one operational failure (`not_configured`, `auth_failed`, `rate_limited`, `provider_error`, `timeout`, `invalid_response`, `parse_error`). Tool sets `is_error: true`.
