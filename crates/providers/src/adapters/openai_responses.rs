use crate::adapters::openai_chat::OpenAiChatAdapter;
use crate::adapters::sse::consume_sse_stream;
use crate::adapters::{send_with_retry, ModelProvider, ProviderCallContext};
use crate::types::{CompletionRequest, CompletionResponse, ReasoningEffort, StreamEvent};
use async_trait::async_trait;
use saptri_core::{ContentBlock, ModelDescriptor, ResearchError, Result, Role, TokenUsage};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Adapter for OpenAI's `/v1/responses` API.
pub struct OpenAiResponsesAdapter;

impl OpenAiResponsesAdapter {
    fn serialize_input(req: &CompletionRequest) -> Vec<Value> {
        let mut items = Vec::new();
        for msg in &req.messages {
            match msg.role {
                Role::System => {
                    let text = msg.text_content();
                    if !text.is_empty() {
                        items.push(json!({ "role": "developer", "content": text }));
                    }
                }
                Role::User => {
                    let text = msg.text_content();
                    if !text.is_empty() {
                        items.push(json!({ "role": "user", "content": text }));
                    }
                }
                Role::Assistant => {
                    let mut text_buf = String::new();
                    for block in &msg.blocks {
                        match block {
                            ContentBlock::Text { text } => text_buf.push_str(text),
                            ContentBlock::ToolUse { id, name, input } => {
                                if !text_buf.is_empty() {
                                    items.push(json!({
                                        "role": "assistant",
                                        "content": std::mem::take(&mut text_buf),
                                    }));
                                }
                                items.push(json!({
                                    "type": "function_call",
                                    "call_id": id,
                                    "name": name,
                                    "arguments": serde_json::to_string(input).unwrap_or_else(|_| "{}".to_string()),
                                }));
                            }
                            _ => {}
                        }
                    }
                    if !text_buf.is_empty() {
                        items.push(json!({ "role": "assistant", "content": text_buf }));
                    }
                }
                Role::Tool => {
                    for block in &msg.blocks {
                        if let ContentBlock::ToolResult {
                            tool_use_id,
                            content,
                            ..
                        } = block
                        {
                            items.push(json!({
                                "type": "function_call_output",
                                "call_id": tool_use_id,
                                "output": content,
                            }));
                        }
                    }
                }
            }
        }
        items
    }
}

#[async_trait]
impl ModelProvider for OpenAiResponsesAdapter {
    async fn test_credentials(
        &self,
        ctx: &ProviderCallContext,
        cancel: CancellationToken,
    ) -> Result<String> {
        OpenAiChatAdapter.test_credentials(ctx, cancel).await
    }

    async fn discover_models(
        &self,
        ctx: &ProviderCallContext,
        cancel: CancellationToken,
    ) -> Result<Vec<ModelDescriptor>> {
        OpenAiChatAdapter.discover_models(ctx, cancel).await
    }

    async fn stream_complete(
        &self,
        ctx: &ProviderCallContext,
        req: &CompletionRequest,
        tx: mpsc::Sender<Result<StreamEvent>>,
        cancel: CancellationToken,
    ) -> Result<CompletionResponse> {
        if ctx.config.requires_api_key && ctx.api_key.is_none() {
            return Err(ResearchError::Config(format!(
                "missing API key for provider '{}'",
                ctx.config.id
            )));
        }

        let base = ctx.config.base_url.trim_end_matches('/');
        let url = format!("{base}/responses");

        let mut payload = json!({
            "model": req.model,
            "input": Self::serialize_input(req),
            "stream": true,
        });

        if let Some(ref sys) = req.system_prompt {
            if !sys.trim().is_empty() {
                payload["instructions"] = json!(sys);
            }
        }
        if let Some(max) = req.max_tokens {
            payload["max_output_tokens"] = json!(max);
        }
        if let Some(temp) = req.temperature {
            payload["temperature"] = json!(temp);
        }
        if let Some(effort) = req.reasoning_effort {
            payload["reasoning"] = json!({
                "effort": match effort {
                    ReasoningEffort::Low => "low",
                    ReasoningEffort::Medium => "medium",
                    ReasoningEffort::High => "high",
                }
            });
        }
        if !req.tools.is_empty() {
            let tools_json: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.input_schema,
                    })
                })
                .collect();
            payload["tools"] = Value::Array(tools_json);
        }
        if let Some(ref schema) = req.structured_output {
            payload["text"] = json!({
                "format": {
                    "type": "json_schema",
                    "name": schema.name,
                    "schema": schema.schema,
                    "strict": schema.strict,
                }
            });
        }

        let resp = send_with_retry(ctx, &cancel, || {
            let mut builder = ctx
                .client
                .post(&url)
                .timeout(ctx.retry.request_timeout)
                .json(&payload);
            if let Ok(auth) = ctx.bearer_header() {
                builder = builder.header("Authorization", auth);
            }
            builder.send()
        })
        .await?;

        let mut full_text = String::new();
        let mut full_reasoning = String::new();
        let mut usage = TokenUsage::default();
        let mut finish_reason: Option<String> = None;

        #[derive(Default)]
        struct PendingCall {
            call_id: String,
            name: String,
            args: String,
        }
        let mut calls_by_item: BTreeMap<String, PendingCall> = BTreeMap::new();

        consume_sse_stream(resp, &ctx.config.id, &cancel, |frame| {
            let data = frame.data.trim();
            if data == "[DONE]" || data.is_empty() {
                return Ok(true);
            }
            let val: Value = match serde_json::from_str(data) {
                Ok(v) => v,
                Err(_) => return Ok(true),
            };
            let ev_type = frame
                .event
                .as_deref()
                .or_else(|| val.get("type").and_then(|v| v.as_str()))
                .unwrap_or("");

            match ev_type {
                "response.output_text.delta" => {
                    if let Some(delta) = val.get("delta").and_then(|v| v.as_str()) {
                        full_text.push_str(delta);
                        let _ = tx.try_send(Ok(StreamEvent::TextDelta(delta.to_string())));
                    }
                }
                "response.reasoning_summary_text.delta" | "response.reasoning.delta" => {
                    if let Some(delta) = val.get("delta").and_then(|v| v.as_str()) {
                        full_reasoning.push_str(delta);
                        let _ = tx.try_send(Ok(StreamEvent::ReasoningDelta(delta.to_string())));
                    }
                }
                "response.output_item.added" => {
                    if let Some(item) = val.get("item") {
                        if item.get("type").and_then(|v| v.as_str()) == Some("function_call") {
                            let item_id = item
                                .get("id")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .to_string();
                            let call_id = item
                                .get("call_id")
                                .and_then(|v| v.as_str())
                                .unwrap_or(&item_id)
                                .to_string();
                            let name = item
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .to_string();
                            let _ = tx.try_send(Ok(StreamEvent::ToolCallStart {
                                id: call_id.clone(),
                                name: name.clone(),
                            }));
                            calls_by_item.insert(
                                item_id,
                                PendingCall {
                                    call_id,
                                    name,
                                    args: String::new(),
                                },
                            );
                        }
                    }
                }
                "response.function_call_arguments.delta" => {
                    let item_id = val
                        .get("item_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default();
                    let delta = val.get("delta").and_then(|v| v.as_str()).unwrap_or("");
                    if let Some(call) = calls_by_item.get_mut(item_id) {
                        call.args.push_str(delta);
                        let _ = tx.try_send(Ok(StreamEvent::ToolCallArgumentsDelta {
                            id: call.call_id.clone(),
                            delta: delta.to_string(),
                        }));
                    }
                }
                "response.function_call_arguments.done" => {
                    let item_id = val
                        .get("item_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default();
                    if let Some(call) = calls_by_item.get_mut(item_id) {
                        if let Some(args) = val.get("arguments").and_then(|v| v.as_str()) {
                            if call.args.is_empty() {
                                call.args = args.to_string();
                            }
                        }
                    }
                }
                "response.completed" => {
                    if let Some(resp_obj) = val.get("response") {
                        finish_reason = resp_obj
                            .get("status")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        if let Some(u) = resp_obj.get("usage") {
                            let parsed = TokenUsage {
                                input_tokens: u
                                    .get("input_tokens")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0),
                                output_tokens: u
                                    .get("output_tokens")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0),
                                total_tokens: u
                                    .get("total_tokens")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0),
                                reasoning_tokens: u
                                    .pointer("/output_tokens_details/reasoning_tokens")
                                    .and_then(|v| v.as_u64()),
                                cached_tokens: u
                                    .pointer("/input_tokens_details/cached_tokens")
                                    .and_then(|v| v.as_u64()),
                            };
                            usage = parsed;
                        }
                    }
                    return Ok(false);
                }
                "error" | "response.failed" => {
                    let msg = val
                        .pointer("/error/message")
                        .or_else(|| val.pointer("/response/error/message"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("response stream failed");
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
        for (_id, call) in calls_by_item {
            let input: Value = if call.args.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(&call.args).unwrap_or_else(|_| json!({ "_raw": call.args }))
            };
            let block = ContentBlock::ToolUse {
                id: call.call_id,
                name: call.name,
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
