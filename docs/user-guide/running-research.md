# Running Research

## Standard Prompts vs Structured `/research`

- **Ordinary prompt** in **`Research`** mode: Sends your message directly to `AgentRuntime::run_turn` with workspace, search, and recording tools enabled. Great for quick lookups, follow-up questions, or workspace analysis.
- **`/research <topic>`** or **`Deep Research`** mode (`F6` / `Shift+Tab` toggle): Pre-generates a structured 3–6 step `ResearchPlan`, saves it to SQLite, and prompts the model to:
  1. Search with distinct queries (`web_search`).
  2. Verify domains, locations, and details with `fetch_webpage`.
  3. Record deduplicated URLs (`record_source`) and typed claims (`record_finding`).
  4. Track plan progress (`update_plan_step`).
  5. Disclose missing evidence rather than guessing.

## Tool Approvals

By default:
- **Allowed automatically (`Allow`)**: `list_workspace_files`, `read_workspace_file`, `web_search`, `record_source`, `record_finding`, `update_plan_step`.
- **Requires prompt (`Ask`)**: `fetch_webpage`, `write_research_note` (sensitive), and MCP tools (`default_policy = "ask"` unless overridden).

When the approval dialog opens:
- **`y`** — Approve this single call (`ApproveOnce`).
- **`a`** — Approve for the rest of the active session (`ApproveForSession`), ignored for sensitive tools like `write_research_note` which always require per-call confirmation.
- **`n`** / **`Esc`** — Deny (`DenyOnce`).

To persist a policy change for the current workspace:
```text
/config policy fetch_webpage allow
```

## Cancelling & Resuming

- Press **`Ctrl+C`** during a streaming turn or tool run to cancel immediately via `CancellationToken` without corrupting SQLite state.
- Follow-up prompts in the same session preserve **Persistent Research Context** (active plan + last 12 sources + last 12 findings).
- If you switch providers/models mid-session via **`F4`** or `/model`, conversation history and evidence carry over seamlessly.
