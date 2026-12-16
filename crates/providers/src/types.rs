use saptri_core::{ContentBlock, Message, ProviderKind, TokenUsage};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonSchemaOutput {
    pub name: String,
    pub schema: Value,
    #[serde(default = "default_strict")]
    pub strict: bool,
}

fn default_strict() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningEffort {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone)]
pub struct CompletionRequest {
    pub model: String,
    pub system_prompt: Option<String>,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolDefinition>,
    pub structured_output: Option<JsonSchemaOutput>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f32>,
    pub reasoning_effort: Option<ReasoningEffort>,
    pub stream: bool,
}

#[derive(Debug, Clone)]
pub enum StreamEvent {
    TextDelta(String),
    ReasoningDelta(String),
    ToolCallStart { id: String, name: String },
    ToolCallArgumentsDelta { id: String, delta: String },
    ToolCallComplete(ContentBlock),
    Usage(TokenUsage),
    Done { finish_reason: Option<String> },
}

#[derive(Debug, Clone)]
pub struct CompletionResponse {
    pub blocks: Vec<ContentBlock>,
    pub usage: TokenUsage,
    pub finish_reason: Option<String>,
    pub provider_metadata: Option<Value>,
}

#[derive(Debug, Clone)]
pub struct RetryPolicy {
    pub max_retries: usize,
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
    pub request_timeout: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 4,
            initial_backoff: Duration::from_millis(800),
            max_backoff: Duration::from_secs(30),
            request_timeout: Duration::from_secs(120),
        }
    }
}

/// Estimates USD cost ONLY when verified public per-million token pricing is known for the model.
/// Returns `None` when pricing is unavailable rather than inventing estimates.
pub fn estimate_cost_usd(kind: ProviderKind, model_id: &str, usage: &TokenUsage) -> Option<f64> {
    if kind.is_local() {
        return Some(0.0);
    }
    let m = model_id.to_ascii_lowercase();
    let (in_per_m, out_per_m) = if m.contains("gpt-4o-mini") {
        (0.15, 0.60)
    } else if m.contains("gpt-4o") {
        (2.50, 10.00)
    } else if m.contains("gpt-4.1-mini") {
        (0.40, 1.60)
    } else if m.contains("gpt-4.1-nano") {
        (0.10, 0.40)
    } else if m.contains("gpt-4.1") {
        (2.00, 8.00)
    } else if m.contains("claude-3-5-haiku") || m.contains("claude-haiku-4") {
        (0.80, 4.00)
    } else if m.contains("claude-sonnet-4") || m.contains("claude-3-7-sonnet") || m.contains("claude-3-5-sonnet") {
        (3.00, 15.00)
    } else if m.contains("claude-opus-4") {
        (15.00, 75.00)
    } else if m.contains("gemini-2.5-flash") || m.contains("gemini-2.0-flash") {
        (0.15, 0.60)
    } else if m.contains("gemini-2.5-pro") {
        (1.25, 10.00)
    } else if m.contains("deepseek-chat") {
        (0.27, 1.10)
    } else if m.contains("deepseek-reasoner") {
        (0.55, 2.19)
    } else {
        return None;
    };

    let cost = (usage.input_tokens as f64 / 1_000_000.0) * in_per_m
        + (usage.output_tokens as f64 / 1_000_000.0) * out_per_m;
    Some(cost)
}
