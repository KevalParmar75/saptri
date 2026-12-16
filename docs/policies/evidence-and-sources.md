# Evidence and Source Policy

## Provenance & Timestamping

- Every search result (`SearchResultItem`) records `source_provider` and UTC `retrieved_at`.
- Every persisted `SourceRecord` records `url`, `title`, `snippet`, UTC `fetched_at`, and structured `metadata` (including `requested_url`, `canonical_url`, `redirected`, `http_status`, `partial`, and `warning`).

## Deduplication & Tier Separation

- **Search Result Deduplication**: `deduplicate_search_results` removes duplicate results by `canonicalize_url` (normalizing scheme/host, removing `www.`, fragments, trailing slashes, and tracking parameters).
- **Session Source Deduplication**: `SqliteStore::add_source` avoids duplicate rows per session using trailing-slash-trimmed URLs.
- **Tier Separation**: Reference backends (`wikipedia`, `hn_algolia`) are excluded from general web searches (`scope = "web"`) by default (`include_reference_fallbacks = false`) so encyclopedic stubs never masquerade as commercial/primary web sources.

## Verification Honesty

- Automated `/verify` (`verify_session_findings`) confirms that a finding's `evidence` strings match a persisted `SourceRecord` URL/ID or workspace file, and flags unsupported rankings.
- Saptri does **not** perform external semantic fact-checking or automated syndication-tree detection (distinguishing primary sources from syndicated copies remains an agent reasoning instruction + user review responsibility).
- Never represent `weak_citation` or `unverified` findings as verified facts.
