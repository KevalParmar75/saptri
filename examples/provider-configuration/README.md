# Provider Configuration & Fallback Example

Demonstrates workspace-level default model, rate-limit concurrency bounds, hard token/time budgets, and automatic rate-limit fallback in `saptri.toml`.

## Prerequisites

Connect both provider profiles via `saptri connect` (never store API keys in `saptri.toml`):
- Primary profile: `nvidia_nim` (or `groq`)
- Fallback profile: `gemini` (or `ollama` for offline local fallback)

Launch with:
```sh
saptri -w examples/provider-configuration
```
