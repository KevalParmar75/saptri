# Logging & Monitoring

## Structured Console / Diagnostic Logs (`tracing`)

`saptri` configures `tracing_subscriber::fmt()` in `crates/cli/src/main.rs` using `EnvFilter::try_from_default_env()`, defaulting to `warn`.

Override per crate:
```powershell
$env:RUST_LOG = "info,saptri_providers=debug,saptri_runtime=debug,saptri_tools=debug"
```

> [!WARNING]
> Because `ratatui` uses the alternate screen buffer in TUI mode, enable `RUST_LOG` together with `--plain` or `ask` so log lines remain readable on stderr.

## Persistent Telemetry in SQLite

All runtime observability is stored per workspace in `<workspace>/.saptri/saptri.db`:

1. **`tool_executions` Table**:
   - `tool_name`, `args_json` (secret keys redacted), `provider_used`, `status` (`SUCCESS`, `PARTIAL`, `EMPTY`, `ERROR`, `user:denied`, `guard:*`, `budget:*`), `duration_ms`, `result_count`, `error_detail`, `approved_by`, `created_at`.
2. **`usage_logs` Table**:
   - Recorded once per model turn (`turn_id`, `provider_id`, `model_id`, `input_tokens`, `output_tokens`, `total_tokens`, `estimated_cost_usd`).
   - Emitted in real time via `RuntimeEvent::Usage`, `UiEvent::UsageUpdated`, and SSE `event: usage`.
3. **`checkpoints` Table**:
   - Captures `turn`, `phase` (`post_model` / `post_tools`), `provider_id`, `model_id`, and `zero_search_streak`.

## Health & API Inspection

- **CLI**: `saptri doctor` inspects binary PATH, Obscura execution & `--version`, active crawler backend, configured search providers, vault profile, and configured providers.
- **HTTP (`saptri serve`)**: `GET /health` returns service readiness JSON; `GET /api/sessions/:id` returns usage, sources, findings, and plan state.
