# Sessions & History

All sessions are stored per workspace inside `<workspace>/.saptri/saptri.db`.

## Managing Sessions

- **Automatic Naming**: New sessions start as `"New Research Session"` and automatically rename to the first ~60 characters of your initial user prompt once you run a turn.
- **Empty Tab Cleanup**: Saptri automatically prunes leftover empty `"New Research Session"` rows on startup (`SqliteStore::prune_empty_sessions`) and reuses an already-empty session when pressing **`F7`** / `/new`, preventing duplicate `New session` tabs.
- **Switching Sessions**:
  - Click any session tab in the top bar of the Welcome screen, or press `Tab` to focus the bar + `←`/`→` + `Enter`.
  - Run `/sessions` in the TUI/REPL, or `saptri sessions` from the shell.
  - Run `/resume <id_prefix>` or launch `saptri -r <id_prefix>`.

## Crash Recovery (`/recover`)

If Saptri was killed mid-turn after the model requested tool calls (`post_model` checkpoint) before tool results were recorded:
- Run `/recover` (or `AgentRuntime::recover_session`).
- Saptri appends synthetic error `ToolResult` messages for every dangling `ToolUse` block and resets the session status to `Active`, preventing `400 Bad Request` orphan-tool-call errors when continuing the conversation.

## Searching Past Research (`/history`)

Run `/history <keyword>` to search `findings`, `sources`, and `sessions` across all saved sessions inside the current workspace (or `/history` with no keyword to list recent sessions).
