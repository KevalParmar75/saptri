use crate::adapters::sse::consume_sse_stream;
use crate::adapters::{send_with_retry, ModelProvider, ProviderCallContext};
use crate::capabilities::ModelCapabilityRegistry;
use crate::types::{CompletionRequest, CompletionResponse, ReasoningEffort, StreamEvent};
use async_trait::async_trait;
use saptri_core::{
    ContentBlock, ModelDescriptor, ProviderKind, ResearchError, Result, Role, TokenUsage,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub struct OpenAiChatAdapter;

impl OpenAiChatAdapter {
    pub(crate) fn base_v1(ctx: &ProviderCallContext) -> String {
        let base = ctx.config.base_url.trim_end_matches('/');
        if matches!(ctx.config.kind, ProviderKind::Ollama | ProviderKind::NvidiaNim)
            && !base.ends_with("/v1")
        {
            format!("{base}/v1")
        } else {
            base.to_string()
        }
    }

    pub(crate) fn serialize_messages(req: &CompletionRequest) -> Vec<Value> {
        let mut out = Vec::new();
        if let Some(ref sys) = req.system_prompt {
            if !sys.trim().is_empty() {
                out.push(json!({ "role": "system", "content": sys }));
            }
        }
        let tools_enabled = !req.tools.is_empty();
        for msg in &req.messages {
            match msg.role {
                Role::System => {
                    let text = msg.text_content();
                    if !text.is_empty() {
                        out.push(json!({ "role": "system", "content": text }));
                    }
                }
                Role::User => {
                    let text = msg.text_content();
                    if !text.is_empty() {
                        out.push(json!({ "role": "user", "content": text }));
                    }
                }
                Role::Assistant => {
                    let mut text_parts = Vec::new();
                    let mut tool_calls = Vec::new();
                    let mut tool_notes = Vec::new();
                    for block in &msg.blocks {
                        match block {
                            ContentBlock::Text { text } if !text.is_empty() => {
                                text_parts.push(text.clone());
                            }
                            ContentBlock::ToolUse { id, name, input } => {
                                if tools_enabled {
                                    tool_calls.push(json!({
                                        "id": id,
                                        "type": "function",
                                        "function": {
                                            "name": name,
                                            "arguments": serde_json::to_string(input).unwrap_or_else(|_| "{}".to_string()),
                                        }
                                    }));
                                } else {
                                    tool_notes.push(format!("[Executed tool `{name}`]"));
                                }
                            }
                            _ => {}
                        }
                    }
                    if tools_enabled {
                        let content_val = if text_parts.is_empty() {
                            Value::Null
                        } else {
                            Value::String(text_parts.join(""))
                        };
                        if tool_calls.is_empty() {
                            out.push(json!({ "role": "assistant", "content": content_val }));
                        } else {
                            out.push(json!({
                                "role": "assistant",
                                "content": content_val,
                                "tool_calls": tool_calls,
                            }));
                        }
                    } else {
                        let mut combined = text_parts.join("");
                        if !tool_notes.is_empty() {
                            if !combined.is_empty() {
                                combined.push('\n');
                            }
                            combined.push_str(&tool_notes.join(" "));
                        }
                        if !combined.trim().is_empty() {
                            out.push(json!({ "role": "assistant", "content": combined }));
                        }
                    }
                }
                Role::Tool => {
                    if tools_enabled {
                        for block in &msg.blocks {
                            if let ContentBlock::ToolResult {
                                tool_use_id,
                                content,
                                ..
                            } = block
                            {
                                out.push(json!({
                                    "role": "tool",
                                    "tool_call_id": tool_use_id,
                                    "content": content,
                                }));
                            }
                        }
                    } else {
                        let summaries: Vec<String> = msg
                            .blocks
                            .iter()
                            .filter_map(|b| match b {
                                ContentBlock::ToolResult {
                                    tool_name,
                                    content,
                                    is_error,
                                    ..
                                } => {
                                    let trimmed: String = content.chars().take(1_200).collect();
                                    let status = if *is_error { "error" } else { "ok" };
                                    Some(format!(
                                        "[Evidence from `{tool_name}` ({status})]:\n{trimmed}"
                                    ))
                                }
                                _ => None,
                            })
                            .collect();
                        if !summaries.is_empty() {
                            out.push(json!({
                                "role": "user",
                                "content": summaries.join("\n\n"),
                            }));
                        }
                    }
                }
            }
        }
        out
    }
}

#[async_trait]
impl ModelProvider for OpenAiChatAdapter {
    async fn test_credentials(
        &self,
        ctx: &ProviderCallContext,
        cancel: CancellationToken,
    ) -> Result<String> {
        let models = self.discover_models(ctx, cancel).await?;
        Ok(format!(
            "Connected to {} ({} models discovered)",
            ctx.config.display_name,
            models.len()
        ))
    }

    async fn discover_models(
        &self,
        ctx: &ProviderCallContext,
        cancel: CancellationToken,
    ) -> Result<Vec<ModelDescriptor>> {
        if ctx.config.requires_api_key && ctx.api_key.is_none() {
            return Err(ResearchError::Config(format!(
                "missing API key for provider '{}' (configure via /connect or env var)",
                ctx.config.id
            )));
        }

        if matches!(ctx.config.kind, ProviderKind::Ollama) {
            let ollama_url = format!(
                "{}/api/tags",
                ctx.config.base_url.trim_end_matches('/').trim_end_matches("/v1")
            );
            let resp = send_with_retry(ctx, &cancel, || {
                ctx.client
                    .get(&ollama_url)
                    .timeout(ctx.retry.request_timeout)
                    .send()
            })
            .await;

            if let Ok(r) = resp {
                let body: Value = r.json().await.map_err(|e| ResearchError::Provider {
                    provider: ctx.config.id.clone(),
                    message: ctx.sanitize_error(&e.to_string()),
                    status: None,
                    retryable: false,
                })?;
                if let Some(arr) = body.get("models").and_then(|v| v.as_array()) {
                    let list = arr
                        .iter()
                        .filter_map(|item| item.get("name").and_then(|n| n.as_str()))
                        .map(|id| ModelDescriptor {
                            id: id.to_string(),
                            display_name: id.to_string(),
                            provider_id: ctx.config.id.clone(),
                            capabilities: ModelCapabilityRegistry::infer(ctx.config.kind, id),
                            manually_added: false,
                        })
                        .collect();
                    return Ok(list);
                }
            }
        }

        let url = format!("{}/models", Self::base_v1(ctx));
        let resp = send_with_retry(ctx, &cancel, || {
            let mut builder = ctx.client.get(&url).timeout(ctx.retry.request_timeout);
            if let Ok(auth) = ctx.bearer_header() {
                builder = builder.header("Authorization", auth);
            }
            builder.send()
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

        let mut models = Vec::new();
        for item in items {
            if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                models.push(ModelDescriptor {
                    id: id.to_string(),
                    display_name: id.to_string(),
                    provider_id: ctx.config.id.clone(),
                    capabilities: ModelCapabilityRegistry::infer(ctx.config.kind, id),
                    manually_added: false,
                });
            }
        }
        Ok(models)
    }

    async fn stream_complete(
        &self,
        ctx: &ProviderCallContext,
        req: &CompletionRequest,
        tx: mpsc::Sender<Result<StreamEvent>>,
        cancel: CancellationToken,
    ) -> Result<CompletionResponse> {
        let url = format!("{}/chat/completions", Self::base_v1(ctx));
        let mut payload = json!({
            "model": req.model,
            "messages": Self::serialize_messages(req),
            "stream": true,
        });

        if matches!(
            ctx.config.kind,
            ProviderKind::OpenAi
                | ProviderKind::OpenRouter
                | ProviderKind::Groq
                | ProviderKind::DeepSeek
                | ProviderKind::Xai
                | ProviderKind::NvidiaNim
        ) {
            payload["stream_options"] = json!({ "include_usage": true });
        }

        if let Some(max) = req.max_tokens {
            payload["max_tokens"] = json!(max);
        }
        if let Some(temp) = req.temperature {
            payload["temperature"] = json!(temp);
        }
        if let Some(effort) = req.reasoning_effort {
            payload["reasoning_effort"] = json!(match effort {
                ReasoningEffort::Low => "low",
                ReasoningEffort::Medium => "medium",
                ReasoningEffort::High => "high",
            });
        }
        if !req.tools.is_empty() {
            let tools_json: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": t.name,
                            "description": t.description,
                            "parameters": t.input_schema,
                        }
                    })
                })
                .collect();
            payload["tools"] = Value::Array(tools_json);
        }
        if let Some(ref schema) = req.structured_output {
            payload["response_format"] = json!({
                "type": "json_schema",
                "json_schema": {
                    "name": schema.name,
                    "schema": schema.schema,
                    "strict": schema.strict,
                }
            });
        }

        if ctx.config.requires_api_key && ctx.api_key.is_none() {
            return Err(ResearchError::Config(format!(
                "missing API key for provider '{}'",
                ctx.config.id
            )));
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

        let allowed_tools: Vec<String> = req.tools.iter().map(|t| t.name.clone()).collect();
        Self::consume_chat_response_sse_with_tools(resp, &ctx.config.id, tx, cancel, &allowed_tools)
            .await
    }
}

const TOOL_TAG_START: &str = "<|message_model|>";
const TOOL_TAG_JSON: &str = "<|content_invoke_tool_json|>";
const TOOL_TAG_END: &str = "<|end_message|>";

#[derive(Debug, PartialEq, Eq)]
enum StreamFilterPiece {
    Text(String),
    TagBlock(String),
}

#[derive(Default)]
struct ToolMarkupStreamFilter {
    pending: String,
    in_tag: bool,
}

impl ToolMarkupStreamFilter {
    fn push(&mut self, chunk: &str) -> Vec<StreamFilterPiece> {
        let mut out = Vec::new();
        self.pending.push_str(chunk);
        loop {
            if !self.in_tag {
                if let Some(pos) = self.pending.find(TOOL_TAG_START) {
                    if pos > 0 {
                        out.push(StreamFilterPiece::Text(self.pending[..pos].to_string()));
                    }
                    self.pending.drain(..pos);
                    self.in_tag = true;
                    continue;
                }
                let keep_suffix = (1..TOOL_TAG_START.len())
                    .rev()
                    .find(|&n| self.pending.ends_with(&TOOL_TAG_START[..n]))
                    .unwrap_or(0);
                let flush_len = self.pending.len() - keep_suffix;
                if flush_len > 0 {
                    out.push(StreamFilterPiece::Text(self.pending[..flush_len].to_string()));
                    self.pending.drain(..flush_len);
                }
                break;
            } else if let Some(end_pos) = self.pending.find(TOOL_TAG_END) {
                let end_total = end_pos + TOOL_TAG_END.len();
                out.push(StreamFilterPiece::TagBlock(
                    self.pending[..end_total].to_string(),
                ));
                self.pending.drain(..end_total);
                self.in_tag = false;
            } else {
                break;
            }
        }
        out
    }

    fn finish(&mut self) -> Vec<StreamFilterPiece> {
        let mut out = Vec::new();
        if !self.pending.is_empty() {
            let rem = std::mem::take(&mut self.pending);
            if self.in_tag && rem.contains(TOOL_TAG_JSON) {
                out.push(StreamFilterPiece::TagBlock(rem));
            } else {
                out.push(StreamFilterPiece::Text(rem));
            }
        }
        self.in_tag = false;
        out
    }
}

pub(crate) fn parse_inline_tool_markup(block: &str) -> Option<(String, Value)> {
    let inner = block
        .strip_prefix(TOOL_TAG_START)
        .unwrap_or(block);
    let inner = inner
        .strip_suffix(TOOL_TAG_END)
        .unwrap_or(inner);
    let (raw_name, raw_json) = inner.split_once(TOOL_TAG_JSON)?;
    let fallback_name = raw_name.trim();
    let trimmed = raw_json.trim();
    let parsed: Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(_) if trimmed.starts_with("{{") && trimmed.ends_with("}}") => {
            serde_json::from_str(&trimmed[1..trimmed.len() - 1]).ok()?
        }
        Err(_) => return None,
    };
    if let Some(obj) = parsed.as_object() {
        if let Some(args) = obj.get("args").or_else(|| obj.get("arguments")) {
            let name = obj
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(fallback_name);
            if !name.is_empty() {
                return Some((name.to_string(), args.clone()));
            }
        }
        if !fallback_name.is_empty() {
            return Some((fallback_name.to_string(), parsed));
        }
    }
    None
}

impl OpenAiChatAdapter {
    pub(crate) async fn consume_chat_response_sse_with_tools(
        resp: reqwest::Response,
        provider_id: &str,
        tx: mpsc::Sender<Result<StreamEvent>>,
        cancel: CancellationToken,
        allowed_tools: &[String],
    ) -> Result<CompletionResponse> {
        let mut full_text = String::new();
        let mut full_reasoning = String::new();
        let mut usage = TokenUsage::default();
        let mut finish_reason: Option<String> = None;
        let mut markup_filter = ToolMarkupStreamFilter::default();
        let mut inline_tool_calls: Vec<(String, Value)> = Vec::new();

        #[derive(Default)]
        struct PartialTool {
            id: String,
            name: String,
            args: String,
            started: bool,
        }
        let mut tool_builders: BTreeMap<usize, PartialTool> = BTreeMap::new();

        consume_sse_stream(resp, provider_id, &cancel, |frame| {
            let data = frame.data.trim();
            if data == "[DONE]" {
                return Ok(false);
            }
            if data.is_empty() {
                return Ok(true);
            }
            let val: Value = match serde_json::from_str(data) {
                Ok(v) => v,
                Err(_) => return Ok(true),
            };

            if let Some(u) = val.get("usage").or_else(|| val.pointer("/x_groq/usage")) {
                if !u.is_null() {
                    let parsed = TokenUsage {
                        input_tokens: u.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0),
                        output_tokens: u
                            .get("completion_tokens")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0),
                        total_tokens: u.get("total_tokens").and_then(|v| v.as_u64()).unwrap_or(0),
                        reasoning_tokens: u
                            .pointer("/completion_tokens_details/reasoning_tokens")
                            .and_then(|v| v.as_u64()),
                        cached_tokens: u
                            .pointer("/prompt_tokens_details/cached_tokens")
                            .and_then(|v| v.as_u64()),
                    };
                    if parsed.total_tokens > 0 || parsed.input_tokens > 0 || parsed.output_tokens > 0 {
                        usage = parsed;
                    }
                }
            }

            if let Some(choices) = val.get("choices").and_then(|c| c.as_array()) {
                if let Some(choice) = choices.first() {
                    if let Some(fr) = choice.get("finish_reason").and_then(|v| v.as_str()) {
                        finish_reason = Some(fr.to_string());
                    }
                    if let Some(delta) = choice.get("delta") {
                        if let Some(reasoning) = delta
                            .get("reasoning_content")
                            .or_else(|| delta.get("reasoning"))
                            .and_then(|v| v.as_str())
                        {
                            if !reasoning.is_empty() {
                                full_reasoning.push_str(reasoning);
                                let _ = tx.try_send(Ok(StreamEvent::ReasoningDelta(
                                    reasoning.to_string(),
                                )));
                            }
                        }

                        if let Some(content) = delta.get("content").and_then(|v| v.as_str()) {
                            if !content.is_empty() {
                                for piece in markup_filter.push(content) {
                                    match piece {
                                        StreamFilterPiece::Text(t) if !t.is_empty() => {
                                            full_text.push_str(&t);
                                            let _ = tx.try_send(Ok(StreamEvent::TextDelta(t)));
                                        }
                                        StreamFilterPiece::TagBlock(tag_block) => {
                                            if !allowed_tools.is_empty() {
                                                if let Some((name, args)) =
                                                    parse_inline_tool_markup(&tag_block)
                                                {
                                                    if allowed_tools.iter().any(|t| t == &name) {
                                                        inline_tool_calls.push((name, args));
                                                    }
                                                }
                                            }
                                        }
                                        StreamFilterPiece::Text(_) => {}
                                    }
                                }
                            }
                        }

                        if let Some(tcs) = delta.get("tool_calls").and_then(|v| v.as_array()) {
                            for tc in tcs {
                                let idx =
                                    tc.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                                let entry = tool_builders.entry(idx).or_default();
                                if let Some(id) = tc.get("id").and_then(|v| v.as_str()) {
                                    if entry.id.is_empty() {
                                        entry.id = id.to_string();
                                    }
                                }
                                if let Some(func) = tc.get("function") {
                                    if let Some(name) = func.get("name").and_then(|v| v.as_str()) {
                                        if entry.name.is_empty() {
                                            entry.name = name.to_string();
                                        }
                                    }
                                    if !entry.started && !entry.name.is_empty() {
                                        entry.started = true;
                                        if entry.id.is_empty() {
                                            entry.id = format!("call_{idx}");
                                        }
                                        let _ = tx.try_send(Ok(StreamEvent::ToolCallStart {
                                            id: entry.id.clone(),
                                            name: entry.name.clone(),
                                        }));
                                    }
                                    if let Some(args) =
                                        func.get("arguments").and_then(|v| v.as_str())
                                    {
                                        entry.args.push_str(args);
                                        let _ = tx.try_send(Ok(
                                            StreamEvent::ToolCallArgumentsDelta {
                                                id: entry.id.clone(),
                                                delta: args.to_string(),
                                            },
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            }

            Ok(true)
        })
        .await?;

        for piece in markup_filter.finish() {
            match piece {
                StreamFilterPiece::Text(t) if !t.is_empty() => {
                    full_text.push_str(&t);
                    let _ = tx.try_send(Ok(StreamEvent::TextDelta(t)));
                }
                StreamFilterPiece::TagBlock(tag_block) => {
                    if !allowed_tools.is_empty() {
                        if let Some((name, args)) = parse_inline_tool_markup(&tag_block) {
                            if allowed_tools.iter().any(|t| t == &name) {
                                inline_tool_calls.push((name, args));
                            }
                        }
                    }
                }
                StreamFilterPiece::Text(_) => {}
            }
        }

        let mut blocks = Vec::new();
        if !full_reasoning.is_empty() {
            blocks.push(ContentBlock::Reasoning {
                text: full_reasoning,
            });
        }
        if !full_text.trim().is_empty() {
            blocks.push(ContentBlock::Text { text: full_text });
        }
        for (_idx, tb) in tool_builders {
            let input: Value = if tb.args.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(&tb.args).unwrap_or_else(|_| json!({ "_raw": tb.args }))
            };
            let block = ContentBlock::ToolUse {
                id: tb.id,
                name: tb.name,
                input,
            };
            let _ = tx.try_send(Ok(StreamEvent::ToolCallComplete(block.clone())));
            blocks.push(block);
        }
        for (idx, (name, input)) in inline_tool_calls.into_iter().enumerate() {
            let id = format!("inline_call_{idx}");
            let _ = tx.try_send(Ok(StreamEvent::ToolCallStart {
                id: id.clone(),
                name: name.clone(),
            }));
            let block = ContentBlock::ToolUse { id, name, input };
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ToolDefinition;
    use saptri_core::Message;

    #[test]
    fn filters_inline_tool_markup_across_chunks_and_parses_calls() {
        let mut f = ToolMarkupStreamFilter::default();
        let mut streamed_text = String::new();
        let mut tags = Vec::new();
        for chunk in [
            "Checking now. <|mes",
            "sage_model|>record_finding<|content_inv",
            r#"oke_tool_json|>{"name":"record_finding","args":{"claim":"Verified"}}<|end_me"#,
            "ssage|> Done! 2 < 3.",
        ] {
            for piece in f.push(chunk) {
                match piece {
                    StreamFilterPiece::Text(t) => streamed_text.push_str(&t),
                    StreamFilterPiece::TagBlock(b) => tags.push(b),
                }
            }
        }
        for piece in f.finish() {
            match piece {
                StreamFilterPiece::Text(t) => streamed_text.push_str(&t),
                StreamFilterPiece::TagBlock(b) => tags.push(b),
            }
        }
        assert_eq!(streamed_text, "Checking now.  Done! 2 < 3.");
        assert_eq!(tags.len(), 1);
        let (name, args) = parse_inline_tool_markup(&tags[0]).unwrap();
        assert_eq!(name, "record_finding");
        assert_eq!(args["claim"], "Verified");

        let double_braced = r#"<|message_model|>fetch_webpage<|content_invoke_tool_json|>{{"url":"https://example.com"}}<|end_message|>"#;
        let (n2, a2) = parse_inline_tool_markup(double_braced).unwrap();
        assert_eq!(n2, "fetch_webpage");
        assert_eq!(a2["url"], "https://example.com");
    }

    #[test]
    fn flattens_tool_history_when_tools_disabled() {
        let messages = vec![
            Message {
                id: "1".into(),
                role: Role::Assistant,
                blocks: vec![ContentBlock::ToolUse {
                    id: "c1".into(),
                    name: "web_search".into(),
                    input: json!({"query": "test"}),
                }],
                provider_id: None,
                model_id: None,
                usage: None,
                provider_metadata: None,
                created_at: chrono::Utc::now(),
            },
            Message {
                id: "2".into(),
                role: Role::Tool,
                blocks: vec![ContentBlock::ToolResult {
                    tool_use_id: "c1".into(),
                    tool_name: "web_search".into(),
                    content: "Results...".into(),
                    is_error: false,
                }],
                provider_id: None,
                model_id: None,
                usage: None,
                provider_metadata: None,
                created_at: chrono::Utc::now(),
            },
        ];

        let no_tools_req = CompletionRequest {
            model: "m".into(),
            system_prompt: None,
            messages: messages.clone(),
            tools: vec![],
            structured_output: None,
            max_tokens: None,
            temperature: None,
            reasoning_effort: None,
            stream: true,
        };
        let serialized = OpenAiChatAdapter::serialize_messages(&no_tools_req);
        assert!(serialized.iter().all(|m| m["role"] != "tool" && m.get("tool_calls").is_none()));

        let with_tools_req = CompletionRequest {
            tools: vec![ToolDefinition {
                name: "web_search".into(),
                description: "d".into(),
                input_schema: json!({"type":"object"}),
            }],
            ..no_tools_req
        };
        let serialized_with_tools = OpenAiChatAdapter::serialize_messages(&with_tools_req);
        assert!(serialized_with_tools.iter().any(|m| m["role"] == "tool"));
    }
}
