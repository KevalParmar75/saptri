# First Research Run Walkthrough

This guide walks through what actually happens under the hood during a complete `saptri` research session.

## Step 1: Start in a Dedicated Workspace

Create or change into a project directory so session state (`.saptri/saptri.db`), config (`saptri.toml`), optional custom instructions (`RESEARCH.md`), and output reports (`reports/`) stay scoped to your topic:

```sh
mkdir my-research
cd my-research
saptri
```

## Step 2: Check Your Active Model & Mode

On the Welcome screen:
- Verify the active model badge below the prompt composer (for example `Research · gemini-2.5-flash (1M) · Google Gemini`).
- Press **`F4`** (or **`Ctrl+M`** / **`Alt+M`**) if you want to switch providers or models.
- Press **`F6`** (or **`Shift+Tab`** / **`Alt+T`**) to switch to **`Deep Research`** mode, or leave it in **`Research`** mode and use `/research <topic>`.

## Step 3: Submit Your Research Topic

Submit:
```text
/research Investigate the Rust async HTTP client ecosystem (`reqwest`, `hyper`, `ureq`) with primary repo links and trade-offs.
```

What Saptri executes:
1. Updates session title in SQLite from the prompt and moves to the Active Chat screen.
2. Because `/research` (or `Deep Research` mode) is active and the model supports `tool_calling`, `AgentRuntime::generate_plan` creates a 3–6 step `ResearchPlan`, saves it to SQLite, and emits `PlanUpdated`.
3. `AgentRuntime::run_turn` enters its bounded turn loop (default `max_turns = 16`, `max_tool_calls = 40`).

## Step 4: Watch Search, Fetching & Approvals

In the right **Research Activity** pane (toggle anytime with **`F2`**, scroll or expand with click / **`Tab`** + **`Enter`**):
- **`web_search`** runs automatically (`ToolApprovalPolicy::Allow` by default) against DuckDuckGo and Mojeek, returning `SUCCESS`, `PARTIAL`, `EMPTY`, or `ERROR` along with per-provider diagnostics.
- When the model requests **`fetch_webpage`**, an approval modal opens showing the exact URL and arguments:
  - Press **`y`** to approve that single fetch.
  - Press **`a`** to approve `fetch_webpage` for the remainder of the session (`fetch_webpage` is not marked `is_sensitive()`).
  - Press **`n`** or **`Esc`** to deny it (`ToolOutput` returns a denial error to the model, and `ToolExecutionRecord` logs `user:denied`).
- Every fetched page is wrapped in `<untrusted_external_source>` tags before reaching the model, and saved automatically in the session `sources` table.
- As the model records claims with `record_finding`, `RecordFindingTool` normalizes `claim_type` and automatically downgrades empty-evidence `verified_fact` claims to `unverified_hypothesis`.

## Step 5: Verify Claims and Export a Report

After the assistant finishes its synthesis:
- Run `/sources` to view collected URLs and recorded findings.
- Run `/verify` to run `AgentRuntime::verify_session_findings`, which checks each finding's citations against saved sources and flags unsupported ranking/metric claims (`unsupported_ranking`).
- Run `/report async_http_report.md` (or `/export` to include the full transcript) to write the Markdown report to `reports/`.

For help interpreting each section of the output report, see [Understanding Reports](../user-guide/understanding-reports.md).
