# Basic Research Workspace Example

A minimal workspace demonstrating `saptri.toml` + `RESEARCH.md` for interactive or `/research` runs using zero-key web search and user-approved webpage fetching.

## Usage

Copy this folder, connect a provider (`saptri connect`), and run:

```sh
saptri -w examples/basic-research
```

Inside Saptri:
1. Press `F6` (or `Shift+Tab`) to switch to `Deep Research` mode.
2. Run:
   ```text
   /research Compare SQLite WAL mode and DuckDB for single-node local analytics using official docs.
   ```
3. Approve `fetch_webpage` requests (`y` once or `a` for session), then run `/verify` and `/report basic_analytics.md`.
