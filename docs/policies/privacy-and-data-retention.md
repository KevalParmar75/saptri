# Privacy & Data Retention Policy

See also root [PRIVACY.md](../../PRIVACY.md).

## Data Stored Locally

| Artifact | Location | Contents | Retention |
| --- | --- | --- | --- |
| Provider registry | `$SAPTRI_HOME/providers.json` (default OS config dir `io.saptri.Saptri`) | Base URLs, protocols, model IDs, capabilities (**no keys**) | Persistent until removed |
| Credential vault | `$SAPTRI_HOME/users/<user_id>/credentials.vault.json` (+ `.vault.key`) | AES-256-GCM encrypted provider API keys | Persistent until `/connect remove` or file deletion |
| Workspace DB | `<workspace>/.saptri/saptri.db` | Sessions, transcripts, checkpoints, sources, findings, tool args/outputs (redacted secrets), usage logs | Persistent until workspace `.saptri/` deleted (`prune_empty_sessions` cleans unused empty sessions) |
| Exported reports | `<workspace>/reports/*.md` | User-initiated `/report`, `/export`, or `write_research_note` outputs | Persistent until deleted |

## External Data Transmission

- **LLM APIs**: Receive system prompts (including `RESEARCH.md` and Persistent Research Context), compacted message history, tool schemas, and tool outputs.
- **Search Engines**: Receive search query strings (`duckduckgo`, `mojeek`, optional `searxng`, and reference `wikipedia`/`hn_algolia` when scoped).
- **Web Targets**: Receive standard HTTP GET (or headless `obscura` browser requests) for approved URLs.
- **MCP Servers**: Receive tool JSON parameters sent over stdio to locally configured commands.

## Sensitive Data in Logs

- `ProviderCallContext::sanitize_error` redacts API keys from HTTP errors, and `redact_secret_json_fields` masks secret-named keys in SQLite `tool_executions`.
- However, user prompts, workspace file excerpts (`read_workspace_file`), fetched webpage content, and URLs are stored in plain SQLite inside `.saptri/saptri.db`.
- No central analytics, telemetry, or crash-reporting servers are contacted by Saptri.
