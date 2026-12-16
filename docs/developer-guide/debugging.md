# Debugging Guide

## 1. Environment & Binary Health (`saptri doctor`)

Always start by checking which binary, Obscura executable, crawler backend, config vault, and provider keys are active:

```sh
saptri doctor
```

Use `-w <path>` or `--user <profile>` if debugging a specific project or credential profile.

## 2. Enable Structured Tracing (`RUST_LOG`)

The CLI initializes `tracing_subscriber::fmt()` defaulting to `warn`. Increase verbosity via `RUST_LOG`:

```powershell
# PowerShell
$env:RUST_LOG = "saptri_providers=debug,saptri_runtime=debug,saptri_tools=debug"
saptri --plain
```

```sh
# Bash / zsh
RUST_LOG=saptri_providers=debug,saptri_runtime=debug,saptri_tools=debug saptri --plain
```

API keys are excluded from logs (`ProviderCallContext::sanitize_error`), though raw URLs and non-secret request errors may appear at `debug`.

## 3. Inspecting SQLite Telemetry Directly

Every session stores structured execution logs in `<workspace>/.saptri/saptri.db`:
- **`tool_executions`**: Inspect exact `status`, `provider_used`, `duration_ms`, `result_count`, `error_detail`, and redacted `args_json`.
- **`checkpoints`**: Inspect the last `turn` and `phase` (`post_model` vs `post_tools`) prior to an interruption.
- **`usage_logs`**: Verify per-turn `input_tokens`, `output_tokens`, `total_tokens`, and `estimated_cost_usd`.

## 4. Debugging Plain vs TUI Issues

- If testing terminal input or inspecting raw output streams without alternate-screen capture, run `saptri --plain` or `saptri ask "<prompt>"`.
- On Windows inside IDE integrated terminals, prefer **`F3`**, **`F4`**, **`F6`**, **`F7`**, or **`Alt+...`** shortcuts if `Ctrl+P` / `Ctrl+N` / `Ctrl+M` are intercepted by the editor host.
