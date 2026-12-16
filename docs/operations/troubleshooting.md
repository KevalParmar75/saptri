# Troubleshooting

## `saptri` Is Not Recognized After Running `install.ps1`
- **Cause**: Already-open PowerShell tabs or IDE integrated terminals keep the `PATH` environment snapshot from before installation.
- **Fix**: Open a fresh standalone PowerShell / Windows Terminal window, or refresh `PATH` in your active session:
  ```powershell
  $env:Path = [Environment]::GetEnvironmentVariable("Path","User") + ";" + [Environment]::GetEnvironmentVariable("Path","Machine")
  saptri doctor
  ```

## `Ctrl+P`, `Ctrl+M`, or `Shift+Tab` Do Not Respond in TUI
- **Cause**: IDE integrated terminals (VS Code / Antigravity) capture `Ctrl+P` / `Ctrl+N`, while legacy VT/ConPTY pipes map `Ctrl+M` (`0x0D`) to `Enter`.
- **Fix**: Use the universal zero-conflict F-key or `Alt` aliases:
  - Command Palette: **`F3`** or **`Alt+P`**
  - Model Picker: **`F4`** or **`Alt+M`**
  - Switch Mode (`Research` <-> `Deep Research`): **`F6`** or **`Alt+T`**
  - New Session: **`F7`** or **`Alt+N`**
  - In standalone Windows Terminal (`WT_SESSION`), Win32 Input Mode (`?9001h`) is enabled automatically so `Shift+Tab` and `Ctrl+M` work too.

## NVIDIA NIM HTTP 400 (`--enable-auto-tool-choice` / `tool-call-parser`)
- **Cause**: The chosen NIM model endpoint does not support OpenAI-style `tools` parameter.
- **Fix**: Switch to a tool-capable NIM model via **`F4`** or `/models` + `/model <id>`. For first-turn text prompts without prior tool calls, `NvidiaNimAdapter` retries automatically without `tools`; if mid-session with tool history, switch models.

## Repeated `web_search` `EMPTY` or Anti-Bot `ERROR`
- **Cause**: Free search backends (`duckduckgo`, `mojeek`) may temporarily rate-limit (`202`/`429`) or challenge automated requests.
- **Fixes**:
  - Run `saptri doctor` to confirm bundled `obscura` is detected (DuckDuckGo uses Obscura as fallback).
  - Use `scope="reference"` (`wikipedia` / `hn_algolia`) for technical/reference topics.
  - Point `SEARXNG_URL` in your environment (or `searxng_url` in `saptri.toml`) to a local SearXNG instance for higher reliability.

## Localhost Tests Fail with `os error 10013` on Windows
- **Cause**: Running `cargo test` inside a sandbox that forbids TCP loopback connections blocks mock HTTP server tests in `audit_pipeline`, `search_and_fetch`, and `http_api`.
- **Fix**: Run `cargo test --workspace` with loopback permissions enabled.

## HTTP 400 After Interrupted Tool Turn
- **Cause**: A session stopped after an assistant `ToolUse` message before `ToolResult` messages were appended.
- **Fix**: Run `/recover` inside the session to repair dangling tool calls automatically.
