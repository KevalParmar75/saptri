use crate::adapters::sse::consume_sse_stream;
use crate::adapters::{send_with_retry, ModelProvider, ProviderCallContext};
use crate::capabilities::ModelCapabilityRegistry;
use crate::types::{CompletionRequest, CompletionResponse, ReasoningEffort, StreamEvent};
use async_trait::async_trait;
use saptri_core::{ContentBlock, ModelDescriptor, ResearchError, Result, Role, TokenUsage};
use secrecy::ExposeSecret;
use serde_json::{json, Value};
use std::collections::HashSet;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub struct GeminiAdapter;

impl GeminiAdapter {
    fn base_root(ctx: &ProviderCallContext) -> String {
        ctx.config
            .base_url
            .trim_end_matches('/')
            .trim_end_matches("/v1beta")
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

    fn is_mergeable_text_part(part: &Value) -> Option<bool> {
        let obj = part.as_object()?;
        obj.get("text")?.as_str()?;
        if obj.contains_key("functionCall") {
            return None;
        }
        let all_known = obj.keys().all(|k| {
            matches!(
                k.as_str(),
                "text" | "thought" | "thoughtSignature" | "thought_signature"
            )
        });
        if !all_known {
            return None;
        }
        Some(obj.get("thought").and_then(|v| v.as_bool()).unwrap_or(false))
    }

    fn has_signature(part: &Value) -> bool {
        part.get("thoughtSignature").is_some() || part.get("thought_signature").is_some()
    }

    fn append_raw_part(raw_parts: &mut Vec<Value>, part: &Value) {
        if let Some(in_thought) = Self::is_mergeable_text_part(part) {
            if let Some(prev) = raw_parts.last_mut() {
                if Self::is_mergeable_text_part(prev) == Some(in_thought)
                    && !Self::has_signature(prev)
                {
                    if let (Some(prev_obj), Some(in_obj)) =
                        (prev.as_object_mut(), part.as_object())
                    {
                        let prev_txt = prev_obj
                            .get("text")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        let add_txt = in_obj
                            .get("text")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default();
                        prev_obj.insert("text".to_string(), Value::String(prev_txt + add_txt));
                        if let Some(sig) = in_obj.get("thoughtSignature") {
                            prev_obj.insert("thoughtSignature".to_string(), sig.clone());
                        }
                        if let Some(sig) = in_obj.get("thought_signature") {
                            prev_obj.insert("thought_signature".to_string(), sig.clone());
                        }
                        return;
                    }
                }
            }
        }
        raw_parts.push(part.clone());
    }

    fn serialize_contents(req: &CompletionRequest) -> Vec<Value> {
        let mut contents = Vec::new();
        let mut real_call_ids: HashSet<String> = HashSet::new();

        for msg in &req.messages {
            match msg.role {
                Role::System => {}
                Role::User => {
                    let text = msg.text_content();
                    if !text.is_empty() {
                        contents.push(json!({
                            "role": "user",
                            "parts": [{ "text": text }]
                        }));
                    }
                }
                Role::Assistant => {
                    // Preserve exact Gemini model parts (thoughtSignature, thought parts,
                    // parallel functionCalls, and any unknown provider fields) verbatim.
                    if let Some(raw_parts) = msg
                        .provider_metadata
                        .as_ref()
                        .and_then(|m| m.pointer("/gemini/parts"))
                        .and_then(|v| v.as_array())
                    {
                        if !raw_parts.is_empty() {
                            for p in raw_parts {
                                if let Some(id) = p.pointer("/functionCall/id").and_then(|v| v.as_str()) {
                                    real_call_ids.insert(id.to_string());
                                }
                            }
                            contents.push(json!({ "role": "model", "parts": raw_parts }));
                            continue;
                        }
                    }

                    // Fallback serialization when conversation turns originated on another provider
                    let mut parts = Vec::new();
                    for block in &msg.blocks {
                        match block {
                            ContentBlock::Text { text } if !text.is_empty() => {
                                parts.push(json!({ "text": text }));
                            }
                            ContentBlock::ToolUse { name, input, .. } => {
                                parts.push(json!({
                                    "functionCall": {
                                        "name": name,
                                        "args": input,
                                    }
                                }));
                            }
                            _ => {}
                        }
                    }
                    if !parts.is_empty() {
                        contents.push(json!({ "role": "model", "parts": parts }));
                    }
                }
                Role::Tool => {
                    let mut parts = Vec::new();
                    for block in &msg.blocks {
                        if let ContentBlock::ToolResult {
                            tool_use_id,
                            tool_name,
                            content,
                            is_error,
                        } = block
                        {
                            // Gemini FunctionResponse.response must always be a JSON object.
                            let response_val = match serde_json::from_str::<Value>(content) {
                                Ok(Value::Object(map)) => Value::Object(map),
                                Ok(other) => json!({
                                    "result": other,
                                    "is_error": is_error,
                                }),
                                Err(_) => json!({
                                    "result": content,
                                    "is_error": is_error,
                                }),
                            };
                            let mut fr = json!({
                                "name": tool_name,
                                "response": response_val,
                            });
                            if real_call_ids.contains(tool_use_id) {
                                fr["id"] = Value::String(tool_use_id.clone());
                            }
                            parts.push(json!({ "functionResponse": fr }));
                        }
                    }
                    if !parts.is_empty() {
                        contents.push(json!({ "role": "user", "parts": parts }));
                    }
                }
            }
        }
        contents
    }
}

#[async_trait]
impl ModelProvider for GeminiAdapter {
    async fn test_credentials(
        &self,
        ctx: &ProviderCallContext,
        cancel: CancellationToken,
    ) -> Result<String> {
        let models = self.discover_models(ctx, cancel).await?;
        Ok(format!(
            "Connected to Google Gemini ({} models discovered)",
            models.len()
        ))
    }

    async fn discover_models(
        &self,
        ctx: &ProviderCallContext,
        cancel: CancellationToken,
    ) -> Result<Vec<ModelDescriptor>> {
        let key = Self::api_key(ctx)?.to_string();
        let url = format!("{}/v1beta/models", Self::base_root(ctx));
        let resp = send_with_retry(ctx, &cancel, || {
            ctx.client
                .get(&url)
                .header("x-goog-api-key", &key)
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
            .get("models")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        Ok(items
            .into_iter()
            .filter_map(|item| {
                let raw_name = item.get("name")?.as_str()?;
                let id = raw_name.strip_prefix("models/").unwrap_or(raw_name).to_string();
                let methods = item
                    .get("supportedGenerationMethods")
                    .and_then(|v| v.as_array());
                if let Some(m) = methods {
                    let supports_gen = m
                        .iter()
                        .any(|x| x.as_str() == Some("generateContent"));
                    if !supports_gen {
                        return None;
                    }
                }
                let display = item
                    .get("displayName")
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
        let model_name = req.model.strip_prefix("models/").unwrap_or(&req.model);
        let url = format!(
            "{}/v1beta/models/{model_name}:streamGenerateContent?alt=sse",
            Self::base_root(ctx)
        );

        let mut payload = json!({
            "contents": Self::serialize_contents(req),
        });

        if let Some(ref sys) = req.system_prompt {
            if !sys.trim().is_empty() {
                payload["systemInstruction"] = json!({
                    "parts": [{ "text": sys }]
                });
            }
        }

        let mut gen_cfg = json!({});
        if let Some(max) = req.max_tokens {
            gen_cfg["maxOutputTokens"] = json!(max);
        }
        if let Some(temp) = req.temperature {
            gen_cfg["temperature"] = json!(temp);
        }
        if let Some(ref schema) = req.structured_output {
            gen_cfg["responseMimeType"] = json!("application/json");
            gen_cfg["responseSchema"] = schema.schema.clone();
        }
        if let Some(effort) = req.reasoning_effort {
            let budget = match effort {
                ReasoningEffort::Low => 1024,
                ReasoningEffort::Medium => 4096,
                ReasoningEffort::High => 8192,
            };
            gen_cfg["thinkingConfig"] = json!({ "thinkingBudget": budget });
        }
        if !gen_cfg.as_object().map(|m| m.is_empty()).unwrap_or(true) {
            payload["generationConfig"] = gen_cfg;
        }

        if !req.tools.is_empty() {
            let decls: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.input_schema,
                    })
                })
                .collect();
            payload["tools"] = json!([{ "functionDeclarations": decls }]);
        }

        let resp = send_with_retry(ctx, &cancel, || {
            ctx.client
                .post(&url)
                .header("x-goog-api-key", &key)
                .timeout(ctx.retry.request_timeout)
                .json(&payload)
                .send()
        })
        .await?;

        let mut full_text = String::new();
        let mut full_reasoning = String::new();
        let mut tool_calls: Vec<ContentBlock> = Vec::new();
        let mut raw_parts: Vec<Value> = Vec::new();
        let mut usage = TokenUsage::default();
        let mut finish_reason: Option<String> = None;
        let mut call_counter = 0usize;

        consume_sse_stream(resp, &ctx.config.id, &cancel, |frame| {
            let data = frame.data.trim();
            if data.is_empty() {
                return Ok(true);
            }
            let val: Value = match serde_json::from_str(data) {
                Ok(v) => v,
                Err(_) => return Ok(true),
            };

            if let Some(u) = val.get("usageMetadata") {
                let parsed = TokenUsage {
                    input_tokens: u
                        .get("promptTokenCount")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                    output_tokens: u
                        .get("candidatesTokenCount")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                    total_tokens: u
                        .get("totalTokenCount")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                    reasoning_tokens: u.get("thoughtsTokenCount").and_then(|v| v.as_u64()),
                    cached_tokens: u
                        .get("cachedContentTokenCount")
                        .and_then(|v| v.as_u64()),
                };
                usage = parsed;
            }

            if let Some(cands) = val.get("candidates").and_then(|v| v.as_array()) {
                if let Some(cand) = cands.first() {
                    if let Some(fr) = cand.get("finishReason").and_then(|v| v.as_str()) {
                        finish_reason = Some(fr.to_string());
                    }
                    if let Some(parts) = cand.pointer("/content/parts").and_then(|v| v.as_array()) {
                        for part in parts {
                            Self::append_raw_part(&mut raw_parts, part);

                            let is_thought =
                                part.get("thought").and_then(|v| v.as_bool()).unwrap_or(false);
                            if let Some(text) = part.get("text").and_then(|v| v.as_str()) {
                                if is_thought {
                                    full_reasoning.push_str(text);
                                    let _ = tx.try_send(Ok(StreamEvent::ReasoningDelta(
                                        text.to_string(),
                                    )));
                                } else {
                                    full_text.push_str(text);
                                    let _ =
                                        tx.try_send(Ok(StreamEvent::TextDelta(text.to_string())));
                                }
                            }
                            if let Some(fc) = part.get("functionCall") {
                                call_counter += 1;
                                let name = fc
                                    .get("name")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or_default()
                                    .to_string();
                                let args = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                                let id = fc
                                    .get("id")
                                    .and_then(|v| v.as_str())
                                    .map(String::from)
                                    .unwrap_or_else(|| format!("gemini_call_{call_counter}"));
                                let _ = tx.try_send(Ok(StreamEvent::ToolCallStart {
                                    id: id.clone(),
                                    name: name.clone(),
                                }));
                                let block = ContentBlock::ToolUse {
                                    id,
                                    name,
                                    input: args,
                                };
                                let _ =
                                    tx.try_send(Ok(StreamEvent::ToolCallComplete(block.clone())));
                                tool_calls.push(block);
                            }
                        }
                    }
                }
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
        blocks.extend(tool_calls);

        if usage.total_tokens > 0 || usage.input_tokens > 0 || usage.output_tokens > 0 {
            let _ = tx.try_send(Ok(StreamEvent::Usage(usage.clone())));
        }
        let _ = tx.try_send(Ok(StreamEvent::Done {
            finish_reason: finish_reason.clone(),
        }));

        let provider_metadata = if raw_parts.is_empty() {
            None
        } else {
            Some(json!({ "gemini": { "parts": raw_parts } }))
        };

        Ok(CompletionResponse {
            blocks,
            usage,
            finish_reason,
            provider_metadata,
        })
    }
}
