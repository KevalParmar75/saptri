use crate::types::CompletionRequest;
use saptri_core::{ModelCapabilities, ProviderKind, ResearchError, Result};

#[derive(Debug, Default, Clone)]
pub struct ModelCapabilityRegistry;

impl ModelCapabilityRegistry {
    pub fn infer(kind: ProviderKind, model_id: &str) -> ModelCapabilities {
        let m = model_id.to_ascii_lowercase();

        // OpenAI reasoning models (o1, o3, o4, gpt-5)
        if m.starts_with("o1") || m.starts_with("o3") || m.starts_with("o4") || m.contains("gpt-5")
        {
            return ModelCapabilities {
                tool_calling: true,
                streaming: true,
                json_schema: true,
                vision: !m.starts_with("o1-mini"),
                large_context: true,
                reasoning_controls: true,
                max_context_tokens: Some(200_000),
            };
        }

        // OpenAI GPT-4o / GPT-4.1 family
        if m.contains("gpt-4o") || m.contains("gpt-4.1") {
            return ModelCapabilities {
                tool_calling: true,
                streaming: true,
                json_schema: true,
                vision: true,
                large_context: m.contains("4.1") || m.contains("128k") || m.contains("gpt-4o"),
                reasoning_controls: false,
                max_context_tokens: Some(if m.contains("4.1") { 1_000_000 } else { 128_000 }),
            };
        }

        // Anthropic Claude 3.7 / 4 / 4.5 / Opus / Sonnet / Haiku
        if matches!(kind, ProviderKind::Anthropic) || m.contains("claude-") {
            let reasoning = m.contains("3-7")
                || m.contains("3.7")
                || m.contains("claude-sonnet-4")
                || m.contains("claude-opus-4")
                || m.contains("claude-haiku-4");
            return ModelCapabilities {
                tool_calling: true,
                streaming: true,
                json_schema: false,
                vision: true,
                large_context: true,
                reasoning_controls: reasoning,
                max_context_tokens: Some(200_000),
            };
        }

        // Google Gemini 1.5 / 2.x / 3.x / 4.x
        if matches!(kind, ProviderKind::GoogleGemini) || m.contains("gemini-") {
            let reasoning = m.contains("2.5")
                || m.contains("gemini-3")
                || m.contains("gemini-4")
                || m.contains("thinking");
            return ModelCapabilities {
                tool_calling: true,
                streaming: true,
                json_schema: true,
                vision: true,
                large_context: true,
                reasoning_controls: reasoning,
                max_context_tokens: Some(1_000_000),
            };
        }

        // NVIDIA NIM (integrate.api.nvidia.com/v1 or self-hosted NIM)
        if matches!(kind, ProviderKind::NvidiaNim)
            || m.starts_with("nvidia/")
            || m.contains("nemotron")
        {
            let is_non_tool_model = m.contains("deepseek-r1")
                || m.contains("guard")
                || m.contains("topic-control")
                || m.contains("embed")
                || m.contains("rerank")
                || m.contains("retriever")
                || m.contains("starcoder")
                || m.contains("gliner")
                || m.contains("cosmos")
                || m.contains("ising")
                || m.contains("detector")
                || m.contains("reward");
            let is_gpt_oss = m.contains("gpt-oss");
            // Allow OpenAI-compatible tool calling by default for NIM chat models;
            // NvidiaNimAdapter automatically handles HTTP 400 --enable-auto-tool-choice fallbacks.
            let tool_capable = !is_non_tool_model;
            let json_capable = tool_capable
                && (m.contains("llama-3")
                    || m.contains("llama-4")
                    || m.contains("nemotron")
                    || m.contains("qwen")
                    || m.contains("mistral")
                    || m.contains("deepseek-v3")
                    || is_gpt_oss);
            return ModelCapabilities {
                tool_calling: tool_capable,
                streaming: true,
                json_schema: json_capable,
                vision: m.contains("vision")
                    || m.contains("neva")
                    || m.contains("vlm")
                    || m.contains("vila")
                    || m.contains("-vl-"),
                large_context: true,
                reasoning_controls: is_gpt_oss,
                max_context_tokens: Some(131_072),
            };
        }

        // DeepSeek (check DeepSeek models BEFORE NVIDIA NIM catch-all? No, NIM DeepSeek check stays inside NvidiaNim above)
        if matches!(kind, ProviderKind::DeepSeek) || m.contains("deepseek") {
            let is_reasoner = m.contains("reasoner") || m.contains("r1");
            return ModelCapabilities {
                tool_calling: !is_reasoner,
                streaming: true,
                json_schema: !is_reasoner,
                vision: false,
                large_context: true,
                reasoning_controls: is_reasoner,
                max_context_tokens: Some(64_000),
            };
        }

        // Groq / Mistral / xAI / OpenRouter conservative defaults
        if matches!(kind, ProviderKind::Xai) || m.contains("grok") {
            return ModelCapabilities {
                tool_calling: true,
                streaming: true,
                json_schema: true,
                vision: m.contains("vision"),
                large_context: true,
                reasoning_controls: m.contains("grok-3") || m.contains("grok-4"),
                max_context_tokens: Some(131_072),
            };
        }

        if matches!(kind, ProviderKind::Ollama | ProviderKind::LmStudio | ProviderKind::Vllm) {
            let tool_friendly = m.contains("qwen")
                || m.contains("llama3.1")
                || m.contains("llama3.2")
                || m.contains("llama3.3")
                || m.contains("mistral")
                || m.contains("gpt-oss")
                || m.contains("deepseek-v3");
            return ModelCapabilities {
                tool_calling: tool_friendly,
                streaming: true,
                json_schema: tool_friendly,
                vision: m.contains("vl") || m.contains("vision") || m.contains("llava"),
                large_context: false,
                reasoning_controls: m.contains("r1") || m.contains("qwq"),
                max_context_tokens: Some(32_768),
            };
        }

        ModelCapabilities::default()
    }

    pub fn validate_request(
        model_id: &str,
        caps: &ModelCapabilities,
        req: &CompletionRequest,
    ) -> Result<()> {
        if !req.tools.is_empty() && !caps.tool_calling {
            return Err(ResearchError::UnsupportedCapability {
                model: model_id.to_string(),
                capability: "tool_calling".to_string(),
                reason: "this model does not advertise tool calling support; switch to a tool-capable model or update its capability metadata".to_string(),
            });
        }
        if req.structured_output.is_some() && !caps.json_schema {
            return Err(ResearchError::UnsupportedCapability {
                model: model_id.to_string(),
                capability: "json_schema".to_string(),
                reason: "this model/protocol adapter does not support strict JSON schema outputs".to_string(),
            });
        }
        if req.reasoning_effort.is_some() && !caps.reasoning_controls {
            return Err(ResearchError::UnsupportedCapability {
                model: model_id.to_string(),
                capability: "reasoning_controls".to_string(),
                reason: "this model does not support reasoning effort controls".to_string(),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{JsonSchemaOutput, ToolDefinition};
    use serde_json::json;

    #[test]
    fn rejects_unsupported_capabilities_explicitly() {
        let caps = ModelCapabilityRegistry::infer(ProviderKind::DeepSeek, "deepseek-reasoner");
        assert!(!caps.tool_calling);
        assert!(caps.reasoning_controls);

        let req = CompletionRequest {
            model: "deepseek-reasoner".into(),
            system_prompt: None,
            messages: vec![],
            tools: vec![ToolDefinition {
                name: "test".into(),
                description: "test".into(),
                input_schema: json!({"type": "object"}),
            }],
            structured_output: None,
            max_tokens: None,
            temperature: None,
            reasoning_effort: None,
            stream: true,
        };
        let err = ModelCapabilityRegistry::validate_request("deepseek-reasoner", &caps, &req)
            .unwrap_err();
        assert!(matches!(
            err,
            ResearchError::UnsupportedCapability { capability, .. } if capability == "tool_calling"
        ));

        let claude_caps =
            ModelCapabilityRegistry::infer(ProviderKind::Anthropic, "claude-sonnet-4-0");
        assert!(!claude_caps.json_schema);
        let req_schema = CompletionRequest {
            model: "claude-sonnet-4-0".into(),
            system_prompt: None,
            messages: vec![],
            tools: vec![],
            structured_output: Some(JsonSchemaOutput {
                name: "out".into(),
                schema: json!({"type": "object"}),
                strict: true,
            }),
            max_tokens: None,
            temperature: None,
            reasoning_effort: None,
            stream: true,
        };
        let err2 = ModelCapabilityRegistry::validate_request(
            "claude-sonnet-4-0",
            &claude_caps,
            &req_schema,
        )
        .unwrap_err();
        assert!(matches!(
            err2,
            ResearchError::UnsupportedCapability { capability, .. } if capability == "json_schema"
        ));
    }

    #[test]
    fn infers_nvidia_nim_provider_defaults_and_capabilities() {
        assert_eq!(ProviderKind::from_str_loose("nim"), Some(ProviderKind::NvidiaNim));
        assert_eq!(
            ProviderKind::from_str_loose("nvidia"),
            Some(ProviderKind::NvidiaNim)
        );
        assert_eq!(
            ProviderKind::NvidiaNim.default_base_url(),
            "https://integrate.api.nvidia.com/v1"
        );
        assert_eq!(ProviderKind::NvidiaNim.default_env_var(), "NVIDIA_API_KEY");

        let nemotron = ModelCapabilityRegistry::infer(
            ProviderKind::NvidiaNim,
            "nvidia/llama-3.3-nemotron-super-49b-v1",
        );
        assert!(nemotron.tool_calling);
        assert!(nemotron.streaming);
        assert!(nemotron.json_schema);
        assert!(!nemotron.reasoning_controls);

        let gpt_oss = ModelCapabilityRegistry::infer(
            ProviderKind::NvidiaNim,
            "openai/gpt-oss-120b",
        );
        assert!(gpt_oss.tool_calling);
        assert!(gpt_oss.reasoning_controls);

        let r1 = ModelCapabilityRegistry::infer(
            ProviderKind::NvidiaNim,
            "deepseek-ai/deepseek-r1",
        );
        assert!(!r1.tool_calling);
        assert!(!r1.reasoning_controls);

        // Unknown / newer NIM chat models should allow tool_calling rather than blocking before HTTP
        let inkling = ModelCapabilityRegistry::infer(
            ProviderKind::NvidiaNim,
            "thinkingmachines/inkling-2-mini",
        );
        assert!(inkling.tool_calling);
    }
}
