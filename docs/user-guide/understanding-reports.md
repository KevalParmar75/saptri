# Understanding Reports & Citations

Saptri provides four ways to inspect evidence and generate outputs:

- `/sources` — Lists collected URLs (`SourceRecord`) and findings (`FindingRecord`).
- `/verify` — Audits findings against saved session citations (`VerificationReport`).
- `/report [filename.md]` / `/export` — Writes structured Markdown reports into `<workspace>/reports/`.
- **`generate_report` tool** — Generates publication-grade **PDF**, **DOCX**, and/or **Markdown (`.md`)** reports with styled tables, callouts, running headers/footers, page numbers, citations, and high-DPI `matplotlib` charts/diagrams (`bar`, `grouped_bar`, `horizontal_bar`, `line`, `pie`, `scatter`, `diagram`). Uses the optional `workers/report/` Python sidecar (PDF renders via Playwright Chromium with automatic fallback to system Edge/Chrome). Auto-fills today's date, unescapes HTML entities in source titles, and auto-attaches verified session sources when no inline `Tag` + `URL` sources table is present.

## Claim Taxonomy (`claim_type`)

When recording findings via `record_finding`, Saptri enforces one of five epistemic categories:

| `claim_type` | Meaning |
| --- | --- |
| `verified_fact` | Directly corroborated by primary/authoritative sources (automatically downgraded to `unverified_hypothesis` if submitted with zero citations) |
| `self_reported` | Claim published by the entity itself (for example a company's About/Services page) |
| `third_party_estimate` | Directory listing, analyst estimate, or secondary commentary |
| `interpretation` | Analytical conclusion drawn by the model across multiple sources |
| `unverified_hypothesis` | Tentative claim lacking sufficient primary corroboration |

## Verification Statuses (`/verify`)

`AgentRuntime::verify_session_findings` evaluates every recorded finding against `sources` and workspace files:

- **`corroborated`**: Evidence references match one or more saved session URLs (normalized without trailing `/`), source ID prefixes, or existing files in the workspace.
- **`weak_citation`**: Evidence strings were provided, but do not match any saved `SourceRecord` or local file.
- **`unverified`**: No evidence citations recorded.
- **`unsupported_ranking`**: Claim uses superlative/ranking/metric language (e.g., *"best"*, *"top 3"*, *"market share"*, *"revenue"*, *"#1"*, *"leading"*) without a `verified_fact` classification backed by matched sources.

## Incomplete Research & Cost Reporting

- **Token & Cost Header**: Reports list actual input, output, and total tokens recorded in `usage_logs`. USD cost is shown **only** when `estimate_cost_usd` (`crates/providers/src/types.rs`) has verified public pricing for that model; otherwise it prints `N/A (pricing unavailable)`.
- **Tool Observability Section**: Every generated report includes a `Tool Execution Observability` log listing tool name, search/fetch provider used, status (`SUCCESS`, `PARTIAL`, `EMPTY`, `ERROR`), latency in `ms`, result count, and errors so incomplete coverage is transparent.
