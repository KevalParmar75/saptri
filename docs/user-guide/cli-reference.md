# CLI & TUI Reference

`saptri` is a CLI-first runtime supporting a full-screen `ratatui` TUI (default when stdin/stdout are terminals), a plain sequential REPL (`--plain`), and direct subcommands.

## Global Flags

| Flag | Default | Description |
| --- | --- | --- |
| `-w, --workspace <PATH>` | Current directory | Research workspace containing `saptri.toml`, `RESEARCH.md`, `.saptri/`, `reports/` |
| `--user <PROFILE>` | `default` | Credential vault isolation profile (`users/<profile>/`) |
| `-r, --resume <ID_PREFIX>` | None | Resume an existing session by UUID or prefix |
| `--plain` | `false` | Disable full-screen TUI and run sequential console REPL |
| `-h, --help` | — | Show CLI usage |
| `-V, --version` | — | Print `saptri` version (`0.1.0`) |

## Top-Level Subcommands

| Command | Example | Behavior |
| --- | --- | --- |
| `saptri` | `saptri` | Launches interactive TUI (or plain REPL if piped / `--plain`) |
| `saptri connect` | `saptri connect --provider gemini` | Interactive BYOK provider & key wizard |
| `saptri sessions` | `saptri sessions` | Lists up to 25 persisted sessions in the workspace |
| `saptri ask "<prompt>"` | `saptri ask "Summarize Cargo.toml"` | Runs a single non-interactive turn and exits |
| `saptri serve` | `saptri serve --host 127.0.0.1 --port 8484` | Starts the optional local Axum HTTP/SSE server & dashboard |
| `saptri doctor` | `saptri doctor` | Inspects binary `PATH`, Obscura runtime, crawler, vault, providers, and workspace |

## Interactive Slash Commands

Available in both the TUI (typing `/` opens autocomplete) and `--plain` REPL:

| Command | Arguments | Action |
| --- | --- | --- |
| `/help` | — | Opens Command Palette in TUI or prints command list in REPL |
| `/connect` | `[list \| add \| test \| remove]` | Manage BYOK provider profiles and encrypted API keys |
| `/model` | `[provider/model]` | Switch active provider or model mid-session without rebuilding history |
| `/models` | `[discover \| add <id>]` | List models, query provider `/models`, or manually register a model ID |
| `/sessions` | — | Open session switcher / list workspace sessions |
| `/new` | — | Create a fresh session (reuses active session if already empty) |
| `/resume` | `<id_prefix>` | Switch to a saved session |
| `/plan` | `[goal]` | View the active plan or generate a 3–6 step `ResearchPlan` |
| `/research` | `<topic>` | Generate a plan (if supported) and run the 6-step evidence workflow |
| `/sources` | — | Inspect saved session sources and findings |
| `/verify` | — | Audit findings against saved session citations (`VerificationReport`) |
| `/report` | `[filename.md]` | Write a Markdown executive report to `reports/` |
| `/export` | — | Write a full Markdown report including message transcript to `reports/` |
| `/status` | — | Show session status, active model capabilities, tokens, cost, and tool policies |
| `/config` | `[init \| policy <tool> <allow\|ask\|deny>]` | Create/inspect `saptri.toml` & `RESEARCH.md`, or update tool policy |
| `/themes` | — | Switch TUI theme (`Saptri Dark`, `Midnight Obsidian`, `Nordic Slate`) |
| `/clear` | — | Clear transcript/activity view and return to Welcome screen *(TUI)* |
| `/recover` | — | Inspect latest checkpoint and repair dangling tool calls |
| `/cancel` | — | Cancel active execution or mark session cancelled |
| `/mcp` | `[list \| add \| remove \| resources \| read]` | Manage stdio MCP servers and read resources |
| `/quit`, `/exit` | — | Save state cleanly and exit |

## TUI Keyboard & Mouse Shortcuts

Universal **F-key** and **`Alt`** aliases work even in IDE integrated terminals (VS Code / Antigravity) that intercept `Ctrl+P`, `Ctrl+N`, or `Ctrl+M`:

| Action | Keys | Mouse |
| --- | --- | --- |
| Submit prompt | `Enter` | — |
| Insert newline | `Shift+Enter`, `Alt+Enter`, `Ctrl+J` | — |
| Command Palette | `F3`, `Alt+P`, `Ctrl+P` | — |
| Model Picker / Connect | `F4`, `Alt+M`, `Ctrl+M` | Click model badge (Welcome) |
| Toggle Research / Deep Research | `F6`, `Alt+T`, `Shift+Tab` | Click mode badge (Welcome) |
| New Session | `F7`, `Alt+N`, `Ctrl+N` | Click `+ New session` |
| Toggle Research Activity panel | `F2` | — |
| Expand/collapse Activity item | `F8`, `Ctrl+E`, `Enter` (when Activity focused) | Click activity row/group |
| Expand/collapse Reasoning | `F9`, `Ctrl+R` | — |
| Scroll Conversation / Activity / Plan | `PgUp` / `PgDn`, `Ctrl+↑` / `Ctrl+↓` | Scroll wheel over pane |
| Select Activity item | `Alt+↑` / `Alt+↓` | Click item |
| Cycle focus across panes | `Tab` | Click pane |
| Clear transcript / view | `Ctrl+L` | — |
| Cancel running turn / close dialog | `Ctrl+C` (`Esc` closes dialog) | — |
