# LLM Providers & Adapters

Saptri supports Bring-Your-Own-Key (BYOK) configuration across 13 provider profiles and 5 wire-protocol adapters.

## Supported Provider Profiles (`ProviderKind`)

Defined in [crates/core/src/provider.rs](../../crates/core/src/provider.rs):

| ID (`ProviderKind`) | Default Protocol | Default Base URL | Key Env Fallback | Requires Key |
| --- | --- | --- | --- | --- |
| `openai` | `openai_responses` | `https://api.openai.com/v1` | `OPENAI_API_KEY` | Yes |
| `anthropic` | `anthropic_messages` | `https://api.anthropic.com` | `ANTHROPIC_API_KEY` | Yes |
| `gemini` | `google_gemini` | `https://generativelanguage.googleapis.com` | `GEMINI_API_KEY` | Yes |
| `openrouter` | `openai_compatible` | `https://openrouter.ai/api/v1` | `OPENROUTER_API_KEY` | Yes |
| `deepseek` | `openai_compatible` | `https://api.deepseek.com/v1` | `DEEPSEEK_API_KEY` | Yes |
| `groq` | `openai_compatible` | `https://api.groq.com/openai/v1` | `GROQ_API_KEY` | Yes |
| `mistral` | `openai_compatible` | `https://api.mistral.ai/v1` | `MISTRAL_API_KEY` | Yes |
| `xai` | `openai_compatible` | `https://api.x.ai/v1` | `XAI_API_KEY` | Yes |
| `nvidia_nim` | `openai_compatible` | `https://integrate.api.nvidia.com/v1` | `NVIDIA_API_KEY` | Yes |
| `ollama` (Local) | `openai_compatible` | `http://localhost:11434` | `OLLAMA_API_KEY` | No |
| `lmstudio` (Local) | `openai_compatible` | `http://localhost:1234/v1` | `LMSTUDIO_API_KEY` | No |
| `vllm` (Local) | `openai_compatible` | `http://localhost:8000/v1` | `VLLM_API_KEY` | No |
| `custom` | `openai_compatible` | `http://localhost:8080/v1` | `CUSTOM_API_KEY` | Yes (editable in `/connect`) |

Users can create multiple named profiles (for example `nim-fast`, `local-qwen`) bound to any `ProviderKind` and `ApiProtocol`.

## Supported Wire Protocols (`ApiProtocol`)

1. **`openai_chat_completions`** (`/chat/completions`): Standard OpenAI Chat Completions streaming SSE + tool calls + fallback parser (`ToolMarkupStreamFilter`) for models emitting inline `<|message_model|>` / `<|content_invoke_tool_json|>` tokens.
2. **`openai_responses`** (`/responses`): OpenAI Responses API streaming events + function calls.
3. **`openai_compatible`** (`/chat/completions`): Used by OpenRouter, DeepSeek, Groq, Mistral, xAI, Ollama, LM Studio, vLLM, and Custom endpoints (`NvidiaNimAdapter` handles `ProviderKind::NvidiaNim` specifically).
4. **`anthropic_messages`** (`/v1/messages`): Anthropic Messages API streaming SSE + `tool_use` / `tool_result` + thinking deltas.
5. **`google_gemini`** (`streamGenerateContent` / `generateContent`): Preserves opaque `thoughtSignature` / `thought_signature`, `thought` parts, parallel `functionCall` ordering, and unknown Gemini fields inside `Message.provider_metadata.gemini.parts`.

## NVIDIA NIM Special Handling (`NvidiaNimAdapter`)

- Filters non-chat models (embeddings, rerankers, `guard`, `starcoder`, `gliner`, `cosmos`, `reward`) during `discover_models` unless none match, and prioritizes major instruct/reasoning models.
- Handles NIM/vLLM HTTP `400`/`422` errors cleanly:
  - Strips `stream_options` if rejected by the endpoint.
  - If the endpoint returns `--enable-auto-tool-choice` / `tool-call-parser` errors on the first turn (without prior tool history), strips `tools` and runs text-only; if prior tool history exists, surfaces `ResearchError::UnsupportedCapability`.

## Capability Inference (`ModelCapabilityRegistry`)

Capabilities (`tool_calling`, `streaming`, `json_schema`, `vision`, `large_context`, `reasoning_controls`, `max_context_tokens`) are inferred heuristically from `ProviderKind` + model ID string in [crates/providers/src/capabilities.rs](../../crates/providers/src/capabilities.rs). Unknown model IDs fall back to `ModelCapabilities::default()` (`tool_calling: true`, `streaming: true`, `json_schema: false`, `vision: false`, `large_context: false`, `reasoning_controls: false`).
