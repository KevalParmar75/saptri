# Provider Abstraction Overview

Saptri isolates model APIs, web search engines, and web crawlers behind Rust traits so orchestration (`AgentRuntime`) stays independent of any single vendor or transport.

## Three Abstraction Layers

| Layer | Trait | Registry / Router | Crate |
| --- | --- | --- | --- |
| LLM Models | `ModelProvider` (`test_credentials`, `discover_models`, `stream_complete`) | `ProviderRegistry`, `ModelGateway`, `ModelCapabilityRegistry` | `saptri-providers` |
| Web Search | `SearchBackend` (`id`, `tier`, `is_configured`, `search`) | `SearchRouter` (`GeneralWeb` / `Reference` / `All`) | `saptri-tools` |
| Web Crawling | `CrawlProvider` (`label`, `fetch`, `search_engine`) | `WorkerConfig` (`DirectHttpCrawler`, `SubprocessWorkerCrawler`) | `saptri-tools` |

## Model Gateway Responsibilities

`ModelGateway` (`crates/providers/src/gateway.rs`):
- Resolves credentials from `CredentialVault` (encrypted vault entry first, then configured environment variable fallback) and rejects missing keys when `requires_api_key == true`.
- Validates `CompletionRequest` against inferred/stored `ModelCapabilities` (`tool_calling`, `json_schema`, `reasoning_controls`) via `ModelCapabilityRegistry::validate_request`, returning `ResearchError::UnsupportedCapability` before hitting the wire.
- Dispatches to the matching protocol adapter (`OpenAiChatAdapter`, `OpenAiResponsesAdapter`, `AnthropicAdapter`, `GeminiAdapter`, `NvidiaNimAdapter`).
- Enforces bounded per-provider concurrency (`RateLimitTracker`), parses `Retry-After` / `x-ratelimit-reset-*` / `anthropic-ratelimit-*` headers, and applies exponential backoff with jitter (`RetryPolicy`).
- Redacts active API keys from all HTTP errors via `ProviderCallContext::sanitize_error`.

## Pricing & Cost Estimation

`estimate_cost_usd` (`crates/providers/src/types.rs`) returns:
- `Some(0.0)` for local providers (`ollama`, `lmstudio`, `vllm`).
- `Some(usd)` only when public per-million token pricing is explicitly mapped for well-known GPT-4o/4.1, Claude 3.5/3.7/4, Gemini 2.0/2.5, or DeepSeek Chat/Reasoner IDs.
- `None` (`N/A (pricing unavailable)`) for unmapped models—never invented estimates.
