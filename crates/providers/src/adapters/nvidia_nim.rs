use crate::adapters::openai_chat::OpenAiChatAdapter;
use crate::adapters::{send_with_retry, ModelProvider, ProviderCallContext};
use crate::capabilities::ModelCapabilityRegistry;
use crate::types::{CompletionRequest, CompletionResponse, ReasoningEffort, StreamEvent};
use async_trait::async_trait;
use saptri_core::{ModelDescriptor, ProviderKind, ResearchError, Result};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Dedicated adapter for NVIDIA NIM (hosted `integrate.api.nvidia.com/v1` and self-hosted NIM containers).
pub struct NvidiaNimAdapter;

impl NvidiaNimAdapter {
    fn base_v1(ctx: &ProviderCallContext) -> String {
        OpenAiChatAdapter::base_v1(ctx)
    }

    pub fn is_chat_model(id: &str) -> bool {
        let m = id.trim().to_ascii_lowercase();
        let excluded = [
            "embed",
            "rerank",
            "nemoretriever",
            "retriever",
            "nemoguard",
            "safety-guard",
            "topic-control",
            "content-safety",
            "jailbreak",
            "reward",
            "cosmos",
            "sdxl",
            "stable-diffusion",
            "flux",
            "bria",
            "edify",
            "usdcode",
            "deplot",
            "paligemma",
            "streampetr",
            "nvclip",
            "parse",
            "bge-",
            "arctic-embed",
            "e5-",
            "starcoder",
            "gliner",
            "-pii",
            "video-detector",
            "ising-calibration",
        ];
        !excluded.iter().any(|kw| m.contains(kw))
    }

    fn model_priority(id: &str) -> u8 {
        let m = id.to_ascii_lowercase();
        if (m.contains("nemotron-super") || m.contains("nemotron-ultra") || m.contains("nemotron-70b"))
            && !m.contains("guard")
        {
            0
        } else if m.starts_with("mistralai/mistral-large")
            || m.starts_with("moonshotai/kimi")
            || m.starts_with("minimaxai/minimax")
        {
            1
        } else if m.starts_with("meta/llama-3.3-70b-instruct")
            || m.starts_with("meta/llama-3.1-")
            || m.starts_with("meta/llama-4")
            || (m.starts_with("nvidia/") && m.contains("nemotron") && !m.contains("guard"))
        {
            2
        } else if m.contains("deepseek-ai/deepseek-v3") || m.starts_with("qwen/qwen2.5-72b-instruct") || m.starts_with("qwen/qwen3") {
            3
        } else if m.starts_with("nvidia/")
            || m.starts_with("meta/")
            || m.starts_with("qwen/")
            || m.starts_with("mistralai/")
            || m.starts_with("deepseek-ai/")
            || m.starts_with("openai/gpt-oss")
        {
            4
        } else {
            5
        }
    }

    fn pick_auth_probe_model(ctx: &ProviderCallContext, models: &[ModelDescriptor]) -> String {
        if let Some(ref def) = ctx.config.default_model {
            if !def.trim().is_empty() {
                return def.clone();
            }
        }
        for preferred in [
            "meta/llama-3.1-8b-instruct",
            "nvidia/llama-3.1-nemotron-nano-8b-v1",
            "nvidia/llama-3.3-nemotron-super-49b-v1",
            "meta/llama-3.3-70b-instruct",
        ] {
            if models.iter().any(|m| m.id.eq_ignore_ascii_case(preferred)) {
                return preferred.to_string();
            }
        }
        models
            .first()
            .map(|m| m.id.clone())
            .unwrap_or_else(|| "meta/llama-3.1-8b-instruct".to_string())
    }

    async fn probe_chat_auth(
        &self,
        ctx: &ProviderCallContext,
        model: &str,
        cancel: &CancellationToken,
    ) -> std::result::Result<(), ResearchError> {
        let url = format!("{}/chat/completions", Self::base_v1(ctx));
        let body = json!({
            "model": model,
            "messages": [{ "role": "user", "content": "ping" }],
            "max_tokens": 1,
            "stream": false
        });
        let auth = ctx.bearer_header()?;
        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(ResearchError::Cancelled),
            r = ctx.client
                .post(&url)
                .header("Authorization", auth)
                .timeout(ctx.retry.request_timeout)
                .json(&body)
                .send() => r.map_err(|e| ResearchError::Provider {
                    provider: ctx.config.id.clone(),
                    message: ctx.sanitize_error(&e.to_string()),
                    status: None,
                    retryable: e.is_timeout() || e.is_connect(),
                })?,
        };
        let status = resp.status().as_u16();
        if status == 401 || status == 403 {
            let err_txt = ctx.sanitize_error(&resp.text().await.unwrap_or_default());
            let preview: String = err_txt.chars().take(240).collect();
            return Err(ResearchError::Provider {
                provider: ctx.config.id.clone(),
                message: format!(
                    "HTTP {status}: authentication failed for NVIDIA NIM; verify NVIDIA_API_KEY ({preview})"
                ),
                status: Some(status),
                retryable: false,
            });
        }
        if status == 402 {
            return Err(ResearchError::Provider {
                provider: ctx.config.id.clone(),
                message: "HTTP 402: NVIDIA NIM account credits exhausted or payment required".to_string(),
                status: Some(status),
                retryable: false,
            });
        }
        if !resp.status().is_success() {
            let err_txt = ctx.sanitize_error(&resp.text().await.unwrap_or_default());
            let preview: String = err_txt.chars().take(240).collect();
            return Err(ResearchError::Provider {
                provider: ctx.config.id.clone(),
                message: format!("HTTP {status}: {preview}"),
                status: Some(status),
                retryable: status == 429 || status >= 500,
            });
        }
        Ok(())
    }
}

#[async_trait]
impl ModelProvider for NvidiaNimAdapter {
    async fn test_credentials(
        &self,
        ctx: &ProviderCallContext,
        cancel: CancellationToken,
    ) -> Result<String> {
        if ctx.config.requires_api_key && ctx.api_key.is_none() {
            return Err(ResearchError::Config(format!(
                "missing API key for provider '{}' (set NVIDIA_API_KEY or connect via /connect)",
                ctx.config.id
            )));
        }

        let models = self.discover_models(ctx, cancel.clone()).await?;
        let probe_model = Self::pick_auth_probe_model(ctx, &models);

        // Hosted integrate.api.nvidia.com/v1/models is public (returns 200 even with a bad key),
        // so verify the Bearer credential explicitly via a 1-token chat completion probe.
        match self.probe_chat_auth(ctx, &probe_model, &cancel).await {
            Ok(()) => Ok(format!(
                "Authenticated with {} ({} chat models available; verified on '{}')",
                ctx.config.display_name,
                models.len(),
                probe_model
            )),
            Err(ResearchError::Provider {
                status: Some(404), ..
            }) if models.len() > 1 => {
                // Retry once against another discovered model in case default probe model isn't deployed on a private NIM
                for cand in models.iter().take(3) {
                    if cand.id != probe_model {
                        if let Ok(()) = self.probe_chat_auth(ctx, &cand.id, &cancel).await {
                            return Ok(format!(
                                "Authenticated with {} ({} chat models available; verified on '{}')",
                                ctx.config.display_name,
                                models.len(),
                                cand.id
                            ));
                        }
                    }
                }
                Err(ResearchError::Provider {
                    provider: ctx.config.id.clone(),
                    message: format!("NVIDIA NIM endpoint returned 404 for discovered model(s)"),
                    status: Some(404),
                    retryable: false,
                })
            }
            Err(e) => Err(e),
        }
    }

    async fn discover_models(
        &self,
        ctx: &ProviderCallContext,
        cancel: CancellationToken,
    ) -> Result<Vec<ModelDescriptor>> {
        if ctx.config.requires_api_key && ctx.api_key.is_none() {
            return Err(ResearchError::Config(format!(
                "missing API key for provider '{}' (configure via /connect or NVIDIA_API_KEY)",
                ctx.config.id
            )));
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

        let all_ids: Vec<String> = items
            .iter()
            .filter_map(|item| item.get("id").and_then(|v| v.as_str()).map(String::from))
            .collect();

        let mut filtered: Vec<String> = all_ids
            .iter()
            .filter(|id| Self::is_chat_model(id))
            .cloned()
            .collect();
        if filtered.is_empty() {
            filtered = all_ids;
        }
        filtered.sort_by(|a, b| {
            Self::model_priority(a)
                .cmp(&Self::model_priority(b))
                .then_with(|| a.cmp(b))
        });
        filtered.dedup();

        let models = filtered
            .into_iter()
            .map(|id| ModelDescriptor {
                capabilities: ModelCapabilityRegistry::infer(ProviderKind::NvidiaNim, &id),
                display_name: id.clone(),
                provider_id: ctx.config.id.clone(),
                id,
                manually_added: false,
            })
            .collect();
        Ok(models)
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
                "missing API key for provider '{}' (set NVIDIA_API_KEY or run /connect nvidia)",
                ctx.config.id
            )));
        }

        let url = format!("{}/chat/completions", Self::base_v1(ctx));
        let mut payload = json!({
            "model": req.model,
            "messages": OpenAiChatAdapter::serialize_messages(req),
            "stream": true,
            "stream_options": { "include_usage": true },
        });

        if let Some(max) = req.max_tokens {
            payload["max_tokens"] = json!(max);
        }
        if let Some(temp) = req.temperature {
            payload["temperature"] = json!(temp);
        }
        if let Some(effort) = req.reasoning_effort {
            if req.model.to_ascii_lowercase().contains("gpt-oss") {
                payload["reasoning_effort"] = json!(match effort {
                    ReasoningEffort::Low => "low",
                    ReasoningEffort::Medium => "medium",
                    ReasoningEffort::High => "high",
                });
            }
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

        let mut stripped_stream_options = false;
        let mut stripped_tools = false;
        let resp = loop {
            let resp_res = send_with_retry(ctx, &cancel, || {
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
            .await;

            match resp_res {
                Ok(r) => break r,
                Err(ResearchError::Provider {
                    status: Some(code),
                    ref message,
                    ..
                }) if (code == 400 || code == 422)
                    && !stripped_stream_options
                    && message.contains("stream_options") =>
                {
                    stripped_stream_options = true;
                    if let Some(obj) = payload.as_object_mut() {
                        obj.remove("stream_options");
                    }
                }
                Err(ResearchError::Provider {
                    status: Some(code),
                    ref message,
                    ..
                }) if (code == 400 || code == 422)
                    && !stripped_tools
                    && (message.contains("enable-auto-tool-choice")
                        || message.contains("tool-call-parser")
                        || message.contains("tool choice")) =>
                {
                    let has_prior_tool_history = req.messages.iter().any(|m| {
                        m.blocks.iter().any(|b| {
                            matches!(
                                b,
                                saptri_core::ContentBlock::ToolUse { .. }
                                    | saptri_core::ContentBlock::ToolResult { .. }
                            )
                        })
                    });
                    if has_prior_tool_history {
                        return Err(ResearchError::UnsupportedCapability {
                            model: req.model.clone(),
                            capability: "tool_calling".to_string(),
                            reason: "this NVIDIA NIM model/container does not have auto tool choice enabled; switch to a tool-capable chat model with `/models` + `/model <id>`".to_string(),
                        });
                    }
                    stripped_tools = true;
                    if let Some(obj) = payload.as_object_mut() {
                        obj.remove("tools");
                    }
                }
                Err(e) => return Err(e),
            }
        };

        let allowed_tools: Vec<String> = if stripped_tools {
            Vec::new()
        } else {
            req.tools.iter().map(|t| t.name.clone()).collect()
        };
        OpenAiChatAdapter::consume_chat_response_sse_with_tools(
            resp,
            &ctx.config.id,
            tx,
            cancel,
            &allowed_tools,
        )
        .await
    }
}
