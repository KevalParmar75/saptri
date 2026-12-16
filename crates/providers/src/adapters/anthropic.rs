use crate::adapters::sse::consume_sse_stream;
use crate::adapters::{send_with_retry, ModelProvider, ProviderCallContext};
use crate::capabilities::ModelCapabilityRegistry;
use crate::types::{CompletionRequest, CompletionResponse, ReasoningEffort, StreamEvent};
use async_trait::async_trait;
use saptri_core::{ContentBlock, ModelDescriptor, ResearchError, Result, Role, TokenUsage};
use secrecy::ExposeSecret;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub struct AnthropicAdapter;

impl AnthropicAdapter {
    fn base_root(ctx: &ProviderCallContext) -> String {
        ctx.config
            .base_url
            .trim_end_matches('/')
            .trim_end_matches("/v1")
            .to_string()
    }

    fn api_key<'a>(ctx: &'a ProviderCallContext) -> Result<&'a str> {
        ctx.api_key
            .as_ref()
            .map(|k| k.expose_secret())
            .ok_or_else(|| {
                ResearchError::Config(format!(
                    "missing API key for provider '{}'",
                    ctx.config.id
                ))
            })
    }

    fn serialize_messages(req: &CompletionRequest) -> Vec<Value> {
        let mut out = Vec::new();
        for msg in &req.messages {
            match msg.role {
                Role::System => {}
                Role::User => {
                    let text = msg.text_content();
                    if !text.is_empty() {
                        out.push(json!({
                            "role": "user",
                            "content": [{ "type": "text", "text": text }]
                        }));
                    }
                }
                Role::Assistant => {
                    let mut content = Vec::new();
                    for block in &msg.blocks {
                        match block {
                            ContentBlock::Text { text } if !text.is_empty() => {
                                content.push(json!({ "type": "text", "text": text }));
                            }
                            ContentBlock::ToolUse { id, name, input } => {
                                content.push(json!({
                                    "type": "tool_use",
                                    "id": id,
                                    "name": name,
                                    "input": input,
                                }));
                            }
                            _ => {}
                        }
                    }
                    if !content.is_empty() {
                        out.push(json!({ "role": "assistant", "content": content }));
                    }
                }
                Role::Tool => {
                    let mut content = Vec::new();
                    for block in &msg.blocks {
                        if let ContentBlock::ToolResult {
                            tool_use_id,
                            content: res_text,
                            is_error,
                            ..
                        } = block
                        {
                            content.push(json!({
                                "type": "tool_result",
                                "tool_use_id": tool_use_id,
                                "content": res_text,
                                "is_error": is_error,
                            }));
                        }
                    }
                    if !content.is_empty() {
                        out.push(json!({ "role": "user", "content": content }));
                    }
                }
            }
        }
        out
    }
}

#[async_trait]
impl ModelProvider for AnthropicAdapter {
    async fn test_credentials(
        &self,
        ctx: &ProviderCallContext,
        cancel: CancellationToken,
    ) -> Result<String> {
        let models = self.discover_models(ctx, cancel).await?;
        Ok(format!(
            "Connected to Anthropic ({} models discovered)",
            models.len()
        ))
    }

    async fn discover_models(
        &self,
        ctx: &ProviderCallContext,
        cancel: CancellationToken,
    ) -> Result<Vec<ModelDescriptor>> {
        let key = Self::api_key(ctx)?.to_string();
        let url = format!("{}/v1/models", Self::base_root(ctx));
        let resp = send_with_retry(ctx, &cancel, || {
            ctx.client
                .get(&url)
                .header("x-api-key", &key)
                .header("anthropic-version", "2023-06-01")
                .timeout(ctx.retry.request_timeout)
                .send()
        })
        .await?;

        let body: Value = resp.json().await.map_err(|e| ResearchError::Provider {
            provider: ctx.config.id.clone(),
            message: ctx.sanitize_error(&e.to_string()),
            status: None,
            retryable: false,
        })?;

        let items = body
            .get("data")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        Ok(items
            .into_iter()
            .filter_map(|item| {
                let id = item.get("id")?.as_str()?.to_string();
                let display = item
                    .get("display_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&id)
                    .to_string();
                Some(ModelDescriptor {
                    capabilities: ModelCapabilityRegistry::infer(ctx.config.kind, &id),
                    id,
                    display_name: display,
                    provider_id: ctx.config.id.clone(),
                    manually_added: false,
                })
            })
            .collect())
    }

    async fn stream_complete(
        &self,
        ctx: &ProviderCallContext,
        req: &CompletionRequest,
        tx: mpsc::Sender<Result<StreamEvent>>,
        cancel: CancellationToken,
    ) -> Result<CompletionResponse> {
        let key = Self::api_key(ctx)?.to_string();
        let url = format!("{}/v1/messages", Self::base_root(ctx));

        let mut payload = json!({
            "model": req.model,
            "max_tokens": req.max_tokens.unwrap_or(4096),
            "messages": Self::serialize_messages(req),
            "stream": true,
        });

        if let Some(ref sys) = req.system_prompt {
            if !sys.trim().is_empty() {
                payload["system"] = json!(sys);
            }
        }
        if let Some(temp) = req.temperature {
            if req.reasoning_effort.is_none() {
                payload["temperature"] = json!(temp);
            }
        }
        if let Some(effort) = req.reasoning_effort {
            let budget = match effort {
                ReasoningEffort::Low => 2048,
                ReasoningEffort::Medium => 6144,
                ReasoningEffort::High => 12288,
            };
            payload["thinking"] = json!({ "type": "enabled", "budget_tokens": budget });
        }
        if !req.tools.is_empty() {
            let tools_json: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "input_schema": t.input_schema,
                    })
                })
                .collect();
            payload["tools"] = Value::Array(tools_json);
        }

        let resp = send_with_retry(ctx, &cancel, || {
            ctx.client
                .post(&url)
                .header("x-api-key", &key)
                .header("anthropic-version", "2023-06-01")
                .timeout(ctx.retry.request_timeout)
                .json(&payload)
                .send()
        })
        .await?;

        let mut full_text = String::new();
        let mut full_reasoning = String::new();
        let mut usage = TokenUsage::default();
        let mut finish_reason: Option<String> = None;

        struct ActiveTool {
            id: String,
            name: String,
            json_buf: String,
        }
        let mut tool_blocks: BTreeMap<usize, ActiveTool> = BTreeMap::new();

        consume_sse_stream(resp, &ctx.config.id, &cancel, |frame| {
            let data = frame.data.trim();
            if data.is_empty() {
                return Ok(true);
            }
            let val: Value = match serde_json::from_str(data) {
                Ok(v) => v,
                Err(_) => return Ok(true),
            };
            let ev = frame
                .event
                .as_deref()
                .or_else(|| val.get("type").and_then(|v| v.as_str()))
                .unwrap_or("");

            match ev {
                "message_start" => {
                    if let Some(in_tok) = val
                        .pointer("/message/usage/input_tokens")
                        .and_then(|v| v.as_u64())
                    {
                        usage.input_tokens = in_tok;
                        usage.total_tokens = usage.input_tokens + usage.output_tokens;
                    }
                }
                "content_block_start" => {
                    let idx = val.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                    if let Some(cb) = val.get("content_block") {
                        if cb.get("type").and_then(|v| v.as_str()) == Some("tool_use") {
                            let id = cb
                                .get("id")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .to_string();
                            let name = cb
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .to_string();
                            let _ = tx.try_send(Ok(StreamEvent::ToolCallStart {
                                id: id.clone(),
                                name: name.clone(),
                            }));
                            tool_blocks.insert(
                                idx,
                                ActiveTool {
                                    id,
                                    name,
                                    json_buf: String::new(),
                                },
                            );
                        }
                    }
                }
                "content_block_delta" => {
                    let idx = val.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                    if let Some(delta) = val.get("delta") {
                        match delta.get("type").and_then(|v| v.as_str()) {
                            Some("text_delta") => {
                                if let Some(text) = delta.get("text").and_then(|v| v.as_str()) {
                                    full_text.push_str(text);
                                    let _ =
                                        tx.try_send(Ok(StreamEvent::TextDelta(text.to_string())));
                                }
                            }
                            Some("thinking_delta") => {
                                if let Some(thinking) =
                                    delta.get("thinking").and_then(|v| v.as_str())
                                {
                                    full_reasoning.push_str(thinking);
                                    let _ = tx.try_send(Ok(StreamEvent::ReasoningDelta(
                                        thinking.to_string(),
                                    )));
                                }
                            }
                            Some("input_json_delta") => {
                                if let Some(part) =
                                    delta.get("partial_json").and_then(|v| v.as_str())
                                {
                                    if let Some(tb) = tool_blocks.get_mut(&idx) {
                                        tb.json_buf.push_str(part);
                                        let _ = tx.try_send(Ok(
                                            StreamEvent::ToolCallArgumentsDelta {
                                                id: tb.id.clone(),
                                                delta: part.to_string(),
                                            },
                                        ));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                "message_delta" => {
                    if let Some(sr) = val.pointer("/delta/stop_reason").and_then(|v| v.as_str()) {
                        finish_reason = Some(sr.to_string());
                    }
                    if let Some(out_tok) = val
                        .pointer("/usage/output_tokens")
                        .and_then(|v| v.as_u64())
                    {
                        usage.output_tokens = out_tok;
                        usage.total_tokens = usage.input_tokens + usage.output_tokens;
                    }
                }
                "message_stop" => return Ok(false),
                "error" => {
                    let msg = val
                        .pointer("/error/message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Anthropic stream error");
                    return Err(ResearchError::Provider {
                        provider: ctx.config.id.clone(),
                        message: ctx.sanitize_error(msg),
                        status: None,
                        retryable: false,
                    });
                }
                _ => {}
            }
            Ok(true)
        })
        .await?;

        let mut blocks = Vec::new();
        if !full_reasoning.is_empty() {
            blocks.push(ContentBlock::Reasoning {
                text: full_reasoning,
            });
        }
        if !full_text.is_empty() {
            blocks.push(ContentBlock::Text { text: full_text });
        }
        for (_idx, tb) in tool_blocks {
            let input: Value = if tb.json_buf.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(&tb.json_buf)
                    .unwrap_or_else(|_| json!({ "_raw": tb.json_buf }))
            };
            let block = ContentBlock::ToolUse {
                id: tb.id,
                name: tb.name,
                input,
            };
            let _ = tx.try_send(Ok(StreamEvent::ToolCallComplete(block.clone())));
            blocks.push(block);
        }

        if usage.total_tokens > 0 || usage.input_tokens > 0 || usage.output_tokens > 0 {
            let _ = tx.try_send(Ok(StreamEvent::Usage(usage.clone())));
        }
        let _ = tx.try_send(Ok(StreamEvent::Done {
            finish_reason: finish_reason.clone(),
        }));

        Ok(CompletionResponse {
            blocks,
            usage,
            finish_reason,
            provider_metadata: None,
        })
    }
}
