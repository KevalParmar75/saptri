# Security Policy

See also root [SECURITY.md](../../SECURITY.md) for vulnerability reporting instructions.

## Implemented Safeguards

1. **Zero Hardcoded Credentials**: No proprietary Saptri keys or hardcoded provider tokens exist anywhere in the codebase.
2. **Encrypted Credential Storage**: API keys are encrypted per user profile with `AES-256-GCM` (`saptri-vault`), unique 96-bit random nonces, and associated data bound to `user_id` + `provider_id`.
3. **Secret Redaction & Environment Scrubbing**:
   - `ProviderCallContext::sanitize_error` scrubs active `SecretString` values from HTTP error text.
   - `redact_secret_json_fields` masks JSON keys (`api_key`, `token`, `secret`, `password`, `authorization`) before recording tool arguments in SQLite.
   - `SubprocessWorkerCrawler` and `McpManager` strip `SAPTRI_MASTER_KEY` and provider API keys from child process environments.
4. **Prompt Injection Defense**: All retrieved web text, search results, and MCP tool outputs are wrapped in `<untrusted_external_source>` tags via `wrap_untrusted_source()` and flagged in system prompts as untrusted data.
5. **Workspace Boundary Enforcement**: `resolve_workspace_path` rejects absolute paths, normalizes relative traversal (`..`), verifies canonical prefix containment inside `workspace_root`, and blocks `.vault`, `.env`, `.saptri`, `.toolchain`, and `credentials`.
6. **Explicit Tool Permissions**: `fetch_webpage`, `write_research_note` (`sensitive = true`), and MCP tools (`default_policy = "ask"`) require confirmation unless explicitly overridden by the user in `saptri.toml`.

## Current Security Gaps (User Precautions Required)

- **HTTP Server (`saptri serve`)**: Lacks authentication middleware and sets `CorsLayer::Any`. Keep `--host 127.0.0.1` on trusted local machines.
- **Direct HTTP SSRF**: `DirectHttpCrawler` allows fetching any valid `http://` or `https://` URL approved by the user/policy (only Obscura escalation skips loopback URLs). Review `fetch_webpage` URLs carefully before approving.
- **Local `.vault.key` Protection**: On Windows, `.vault.key` relies on OS user-profile directory ACLs (no custom Windows ACL restriction beyond default user folder permissions). Use `SAPTRI_MASTER_KEY` for passphrase/secret-managed master key derivation.
