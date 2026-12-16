# Evidence & Verification Schema

Defined across [crates/core/src/session.rs](../../crates/core/src/session.rs), [crates/tools/src/lib.rs](../../crates/tools/src/lib.rs), and [crates/runtime/src/lib.rs](../../crates/runtime/src/lib.rs).

## `SourceRecord`

| Field | Type | Notes |
| --- | --- | --- |
| `id` | `String` (UUID) | Primary key in `sources` table |
| `session_id` | `String` | Owning session ID |
| `url` | `String` | Normalized without trailing `/` beyond scheme root |
| `title` | `String` | Page `<title>` or fallback URL |
| `snippet` | `String` | Up to 400 characters of extracted text or caller snippet |
| `fetched_at` | `DateTime<Utc>` | Retrieval UTC timestamp |
| `metadata` | `Value` (JSON) | For `fetch_webpage`: `requested_url`, `canonical_url`, `redirected`, `http_status`, `description`, `headings`, `links_count`, `partial`, `warning`. For `record_source`: `{"recorded_by": "agent"}`. |

## `FindingRecord`

| Field | Type | Allowed Values / Rules |
| --- | --- | --- |
| `id` | `String` (UUID) | Primary key in `findings` table |
| `session_id` | `String` | Owning session ID |
| `claim` | `String` | Claim statement |
| `evidence` | `Vec<String>` | URLs, source ID prefixes, or workspace-relative file paths |
| `confidence` | `String` | `"high"`, `"medium"`, or `"low"` |
| `claim_type` | `String` | One of `VALID_CLAIM_TYPES`: `verified_fact`, `self_reported`, `third_party_estimate`, `interpretation`, `unverified_hypothesis` |
| `created_at` | `DateTime<Utc>` | Recording UTC timestamp |

`normalize_claim_type` maps aliases and defaults unrecognized inputs to `unverified_hypothesis`. Any `verified_fact` submitted with empty `evidence` is automatically downgraded to `unverified_hypothesis`.

## `VerificationReport` Evaluation Rules

1. Matches each `evidence` entry against `sources` (`url.trim_end_matches('/')`, `src.id.starts_with(ev)`, or `ev.contains(src.url)`) or an existing file at `<workspace_root>/<ev>`.
2. Flags claims containing ranking/metric indicators (`top 3`, `best`, `leading`, `market share`, `revenue`, `customer count`, `#1`, `ranked`) as **`unsupported_ranking`** whenever matched sources are empty **or** `claim_type != "verified_fact"`.
3. Otherwise marks **`corroborated`** (`!matched.is_empty()`), **`weak_citation`** (non-empty `evidence` without a match), or **`unverified`** (empty `evidence`).
