use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    OpenAi,
    Anthropic,
    GoogleGemini,
    OpenRouter,
    DeepSeek,
    Groq,
    Mistral,
    Xai,
    Ollama,
    LmStudio,
    Vllm,
    NvidiaNim,
    Custom,
}

impl ProviderKind {
    pub fn all() -> &'static [ProviderKind] {
        &[
            ProviderKind::OpenAi,
            ProviderKind::Anthropic,
            ProviderKind::GoogleGemini,
            ProviderKind::OpenRouter,
            ProviderKind::DeepSeek,
            ProviderKind::Groq,
            ProviderKind::Mistral,
            ProviderKind::Xai,
            ProviderKind::NvidiaNim,
            ProviderKind::Ollama,
            ProviderKind::LmStudio,
            ProviderKind::Vllm,
            ProviderKind::Custom,
        ]
    }

    pub fn id_str(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::GoogleGemini => "gemini",
            Self::OpenRouter => "openrouter",
            Self::DeepSeek => "deepseek",
            Self::Groq => "groq",
            Self::Mistral => "mistral",
            Self::Xai => "xai",
            Self::NvidiaNim => "nvidia_nim",
            Self::Ollama => "ollama",
            Self::LmStudio => "lmstudio",
            Self::Vllm => "vllm",
            Self::Custom => "custom",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Anthropic",
            Self::GoogleGemini => "Google Gemini",
            Self::OpenRouter => "OpenRouter",
            Self::DeepSeek => "DeepSeek",
            Self::Groq => "Groq",
            Self::Mistral => "Mistral",
            Self::Xai => "xAI",
            Self::NvidiaNim => "NVIDIA NIM",
            Self::Ollama => "Ollama (Local)",
            Self::LmStudio => "LM Studio (Local)",
            Self::Vllm => "vLLM",
            Self::Custom => "Custom Endpoint",
        }
    }

    pub fn from_str_loose(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "openai" | "open_ai" => Some(Self::OpenAi),
            "anthropic" | "claude" => Some(Self::Anthropic),
            "gemini" | "google" | "google_gemini" | "google-gemini" => Some(Self::GoogleGemini),
            "openrouter" | "open_router" => Some(Self::OpenRouter),
            "deepseek" | "deep_seek" => Some(Self::DeepSeek),
            "groq" => Some(Self::Groq),
            "mistral" => Some(Self::Mistral),
            "xai" | "grok" => Some(Self::Xai),
            "nvidia" | "nvidia_nim" | "nvidia-nim" | "nim" | "nvcf" => Some(Self::NvidiaNim),
            "ollama" => Some(Self::Ollama),
            "lmstudio" | "lm_studio" | "lm-studio" => Some(Self::LmStudio),
            "vllm" => Some(Self::Vllm),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com",
            Self::GoogleGemini => "https://generativelanguage.googleapis.com",
            Self::OpenRouter => "https://openrouter.ai/api/v1",
            Self::DeepSeek => "https://api.deepseek.com/v1",
            Self::Groq => "https://api.groq.com/openai/v1",
            Self::Mistral => "https://api.mistral.ai/v1",
            Self::Xai => "https://api.x.ai/v1",
            Self::NvidiaNim => "https://integrate.api.nvidia.com/v1",
            Self::Ollama => "http://localhost:11434",
            Self::LmStudio => "http://localhost:1234/v1",
            Self::Vllm => "http://localhost:8000/v1",
            Self::Custom => "http://localhost:8080/v1",
        }
    }

    pub fn default_protocol(self) -> ApiProtocol {
        match self {
            Self::OpenAi => ApiProtocol::OpenAiResponses,
            Self::Anthropic => ApiProtocol::AnthropicMessages,
            Self::GoogleGemini => ApiProtocol::GoogleGemini,
            Self::OpenRouter
            | Self::DeepSeek
            | Self::Groq
            | Self::Mistral
            | Self::Xai
            | Self::NvidiaNim
            | Self::Ollama
            | Self::LmStudio
            | Self::Vllm
            | Self::Custom => ApiProtocol::OpenAiCompatible,
        }
    }

    pub fn default_env_var(self) -> &'static str {
        match self {
            Self::OpenAi => "OPENAI_API_KEY",
            Self::Anthropic => "ANTHROPIC_API_KEY",
            Self::GoogleGemini => "GEMINI_API_KEY",
            Self::OpenRouter => "OPENROUTER_API_KEY",
            Self::DeepSeek => "DEEPSEEK_API_KEY",
            Self::Groq => "GROQ_API_KEY",
            Self::Mistral => "MISTRAL_API_KEY",
            Self::Xai => "XAI_API_KEY",
            Self::NvidiaNim => "NVIDIA_API_KEY",
            Self::Ollama => "OLLAMA_API_KEY",
            Self::LmStudio => "LMSTUDIO_API_KEY",
            Self::Vllm => "VLLM_API_KEY",
            Self::Custom => "CUSTOM_API_KEY",
        }
    }

    pub fn requires_api_key(self) -> bool {
        !matches!(self, Self::Ollama | Self::LmStudio)
    }

    pub fn is_local(self) -> bool {
        matches!(self, Self::Ollama | Self::LmStudio | Self::Vllm)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiProtocol {
    OpenAiChatCompletions,
    OpenAiResponses,
    AnthropicMessages,
    GoogleGemini,
    OpenAiCompatible,
}

impl ApiProtocol {
    pub fn all() -> &'static [ApiProtocol] {
        &[
            ApiProtocol::OpenAiChatCompletions,
            ApiProtocol::OpenAiResponses,
            ApiProtocol::AnthropicMessages,
            ApiProtocol::GoogleGemini,
            ApiProtocol::OpenAiCompatible,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::OpenAiChatCompletions => "OpenAI Chat Completions (/chat/completions)",
            Self::OpenAiResponses => "OpenAI Responses API (/responses)",
            Self::AnthropicMessages => "Anthropic Messages API (/v1/messages)",
            Self::GoogleGemini => "Google Gemini API (generateContent / streamGenerateContent)",
            Self::OpenAiCompatible => "OpenAI-Compatible (/chat/completions)",
        }
    }

    pub fn from_str_loose(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "openai_chat" | "openai_chat_completions" | "chat" | "chat_completions" => {
                Some(Self::OpenAiChatCompletions)
            }
            "openai_responses" | "responses" => Some(Self::OpenAiResponses),
            "anthropic" | "anthropic_messages" | "messages" => Some(Self::AnthropicMessages),
            "gemini" | "google_gemini" => Some(Self::GoogleGemini),
            "openai_compatible" | "compatible" => Some(Self::OpenAiCompatible),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCapabilities {
    pub tool_calling: bool,
    pub streaming: bool,
    pub json_schema: bool,
    pub vision: bool,
    pub large_context: bool,
    pub reasoning_controls: bool,
    pub max_context_tokens: Option<u32>,
}

impl Default for ModelCapabilities {
    fn default() -> Self {
        Self {
            tool_calling: true,
            streaming: true,
            json_schema: false,
            vision: false,
            large_context: false,
            reasoning_controls: false,
            max_context_tokens: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelDescriptor {
    pub id: String,
    pub display_name: String,
    pub provider_id: String,
    pub capabilities: ModelCapabilities,
    pub manually_added: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub id: String,
    pub display_name: String,
    pub kind: ProviderKind,
    pub protocol: ApiProtocol,
    pub base_url: String,
    pub requires_api_key: bool,
    pub env_var_name: Option<String>,
    pub default_model: Option<String>,
    pub models: Vec<ModelDescriptor>,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl ProviderConfig {
    pub fn new(id: impl Into<String>, kind: ProviderKind) -> Self {
        let now = Utc::now();
        Self {
            id: id.into(),
            display_name: kind.display_name().to_string(),
            kind,
            protocol: kind.default_protocol(),
            base_url: kind.default_base_url().to_string(),
            requires_api_key: kind.requires_api_key(),
            env_var_name: Some(kind.default_env_var().to_string()),
            default_model: None,
            models: Vec::new(),
            enabled: true,
            created_at: now,
            updated_at: now,
        }
    }
}
