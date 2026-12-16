# Privacy Notice

Saptri is a local-first, Bring-Your-Own-Key (BYOK) research runtime. There is **no central Saptri cloud service** and **no telemetry or analytics collected by the project**.

For full retention and deletion instructions, see [docs/policies/privacy-and-data-retention.md](docs/policies/privacy-and-data-retention.md).

## What Is Stored Locally

1. **Provider Config & Encrypted Credentials**:
   - Stored in `$SAPTRI_HOME` (default: OS per-user config directory, e.g., `%APPDATA%\saptri\Saptri\config` on Windows, `~/.config/saptri` on Linux, `~/Library/Application Support/io.saptri.Saptri` on macOS).
   - Contains `providers.json` and `users/<user_id>/credentials.vault.json` (plus `.vault.key` if `SAPTRI_MASTER_KEY` is not used).
2. **Research Session State**:
   - Stored per workspace in `<workspace>/.saptri/saptri.db`.
   - Contains session metadata, user/assistant/tool messages, checkpoints, tool arguments and outputs, collected source URLs/snippets, findings, plans, and token usage records.
3. **Exported Reports**:
   - Written to `<workspace>/reports/*.md` when you run `/report`, `/export`, or approve `write_research_note`.

## What Is Sent to External Services

When you run research, Saptri transmits data directly from your machine to:

- **Your configured LLM provider(s)**: System prompts, compacted conversation messages, tool definitions, and tool outputs.
- **Configured search backends** (when `web_search` runs): Your search query string is sent to `duckduckgo`, `mojeek`, optional `searxng` (`SEARXNG_URL`), or (`scope='reference'`/`all`) `wikipedia` and `hn_algolia`.
- **Target websites** (when you approve `fetch_webpage`): HTTP requests (or optional headless `obscura` / local Scrapling requests) to the requested URLs.
- **Configured MCP servers**: Tool arguments sent over stdio to user-configured external commands in `saptri.toml`.

Your configured provider API keys are **never** sent to search engines, websites, MCP servers, or crawl workers.

## Deleting Local Data

- Remove a workspace's sessions/evidence: delete `<workspace>/.saptri/` and `<workspace>/reports/`.
- Remove stored provider configs and encrypted keys: delete the config directory shown by `saptri doctor` (`Config / Vault` line), or run `/connect remove <provider_id>`.
