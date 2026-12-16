# Security Policy

## Reporting a Vulnerability

If you discover a security vulnerability in **Saptri**, please report it privately rather than opening a public issue:

- **GitHub Repository**: Use GitHub **Private Vulnerability Reporting** on [KevalParmar75/saptri Security](https://github.com/KevalParmar75/saptri/security).

Please include:
1. Affected crate(s), CLI command, or HTTP endpoint.
2. Reproduction steps or proof-of-concept input.
3. Potential impact (e.g., credential exposure, sandbox bypass, XSS, SSRF).

## Security Design & Known Caveats

For full technical details, see [docs/policies/security.md](docs/policies/security.md) and [docs/operations/known-limitations.md](docs/operations/known-limitations.md). Key facts about the current implementation:

- **Credential Vault (`saptri-vault`)**: API keys are encrypted at rest with AES-256-GCM using a 96-bit random nonce per entry and associated data bound to `user_id` and `provider_id`. Unless `SAPTRI_MASTER_KEY` is set, the vault generates a local `.vault.key` file on disk inside the user profile directory (`0600` permissions on Unix; standard user-profile permissions on Windows).
- **Subprocess & MCP Isolation**: Child crawl workers (`SubprocessWorkerCrawler`) and stdio MCP servers (`McpManager`) scrub vault master keys and known provider API key environment variables before spawning child processes.
- **Prompt Injection Boundary**: Retrieved web content and MCP tool outputs are wrapped in `<untrusted_external_source>` tags via `wrap_untrusted_source()` and marked as untrusted data in the system prompt.
- **Workspace Filesystem Boundary**: Workspace file tools canonicalize relative paths inside `workspace_root` and block `.vault`, `.env`, `.saptri`, `.toolchain`, and `credentials` paths.
- **HTTP Server (`saptri serve`) Caution**: The optional Axum HTTP/SSE server (`crates/server/src/lib.rs`) currently configures permissive CORS (`AllowAny`) and **has no authentication middleware**. Bind only to `127.0.0.1` on trusted single-user machines; do not expose `saptri serve` to untrusted networks.
- **URL Fetching (`fetch_webpage`) Caution**: External URL fetching is gated by `ToolApprovalPolicy::Ask` by default, but `DirectHttpCrawler` does not block private/RFC-1918 IP ranges on direct HTTP requests (`!is_loopback_url` is only enforced when escalating to Obscura). Review URLs before approving `fetch_webpage`.
