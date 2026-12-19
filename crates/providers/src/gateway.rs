use crate::adapters::anthropic::AnthropicAdapter;
use crate::adapters::gemini::GeminiAdapter;
use crate::adapters::nvidia_nim::NvidiaNimAdapter;
use crate::adapters::openai_chat::OpenAiChatAdapter;
use crate::adapters::openai_responses::OpenAiResponsesAdapter;
use crate::adapters::{ModelProvider, ProviderCallContext, RateLimitTracker};
use crate::capabilities::ModelCapabilityRegistry;
use crate::registry::ProviderRegistry;
use crate::types::{CompletionRequest, CompletionResponse, RetryPolicy, StreamEvent};
use saptri_core::{
    ApiProtocol, ModelDescriptor, ProviderConfig, ProviderKind, ResearchError, Result,
};
use saptri_vault::CredentialVault;
use secrecy::SecretString;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub struct ModelGateway {
    client: reqwest::Client,
    retry: RetryPolicy,
    rate_limiter: RateLimitTracker,
    overrides: HashMap<String, Arc<dyn ModelProvider>>,
}

impl Default for ModelGateway {
    fn default() -> Self {
        Self::new(RetryPolicy::default())
    }
}

impl ModelGateway {
    pub fn new(retry: RetryPolicy) -> Self {
        Self::with_concurrency(retry, 2)
    }

    pub fn with_concurrency(retry: RetryPolicy, max_provider_concurrency: usize) -> Self {
        Self::with_limits(retry, max_provider_concurrency, None)
    }

    pub fn with_limits(
        retry: RetryPolicy,
        max_provider_concurrency: usize,
        provider_rpm_limit: Option<u32>,
    ) -> Self {
        let client = reqwest::Client::builder()
            .pool_max_idle_per_host(8)
            .connect_timeout(std::time::Duration::from_secs(20))
            .user_agent("Saptri/0.1")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            client,
            retry,
            rate_limiter: RateLimitTracker::with_limits(
                max_provider_concurrency,
                provider_rpm_limit,
            ),
            overrides: HashMap::new(),
        }
    }

    pub fn rate_limiter(&self) -> &RateLimitTracker {
        &self.rate_limiter
    }

    pub fn with_override(
        mut self,
        provider_id: impl Into<String>,
        adapter: Arc<dyn ModelProvider>,
    ) -> Self {
        self.overrides.insert(provider_id.into(), adapter);
        self
    }

    fn adapter_for(&self, cfg: &ProviderConfig) -> Arc<dyn ModelProvider> {
        if let Some(custom) = self.overrides.get(&cfg.id) {
            return Arc::clone(custom);
        }
        if matches!(cfg.kind, ProviderKind::NvidiaNim)
            && matches!(
                cfg.protocol,
                ApiProtocol::OpenAiCompatible | ApiProtocol::OpenAiChatCompletions
            )
        {
            return Arc::new(NvidiaNimAdapter);
        }
        match cfg.protocol {
            ApiProtocol::OpenAiChatCompletions | ApiProtocol::OpenAiCompatible => {
                Arc::new(OpenAiChatAdapter)
            }
            ApiProtocol::OpenAiResponses => Arc::new(OpenAiResponsesAdapter),
            ApiProtocol::AnthropicMessages => Arc::new(AnthropicAdapter),
            ApiProtocol::GoogleGemini => Arc::new(GeminiAdapter),
        }
    }

    pub fn build_context(
        &self,
        cfg: &ProviderConfig,
        vault: &CredentialVault,
        explicit_key: Option<SecretString>,
    ) -> Result<ProviderCallContext> {
        let api_key = if let Some(k) = explicit_key {
            Some(k)
        } else {
            vault
                .resolve_credential(&cfg.id, cfg.env_var_name.as_deref())?
                .map(|(k, _)| k)
        };

        Ok(ProviderCallContext {
            config: cfg.clone(),
            api_key,
            client: self.client.clone(),
            retry: self.retry.clone(),
            rate_limiter: self.rate_limiter.clone(),
        })
    }

    pub async fn test_provider(
        &self,
        cfg: &ProviderConfig,
        vault: &CredentialVault,
        explicit_key: Option<SecretString>,
        cancel: CancellationToken,
    ) -> Result<String> {
        let ctx = self.build_context(cfg, vault, explicit_key)?;
        let adapter = self.adapter_for(cfg);
        adapter.test_credentials(&ctx, cancel).await
    }

    pub async fn discover_models(
        &self,
        cfg: &ProviderConfig,
        vault: &CredentialVault,
        cancel: CancellationToken,
    ) -> Result<Vec<ModelDescriptor>> {
        let ctx = self.build_context(cfg, vault, None)?;
        let adapter = self.adapter_for(cfg);
        adapter.discover_models(&ctx, cancel).await
    }

    pub async fn stream_complete(
        &self,
        registry: &ProviderRegistry,
        vault: &CredentialVault,
        provider_id: &str,
        req: &CompletionRequest,
        tx: mpsc::Sender<Result<StreamEvent>>,
        cancel: CancellationToken,
    ) -> Result<CompletionResponse> {
        let cfg = registry.get_provider(provider_id).ok_or_else(|| {
            ResearchError::Config(format!("provider '{provider_id}' is not configured"))
        })?;
        let caps = registry.model_capabilities(provider_id, &req.model);
        ModelCapabilityRegistry::validate_request(&req.model, &caps, req)?;

        let ctx = self.build_context(cfg, vault, None)?;
        self.rate_limiter.wait_for_slot(provider_id, &cancel).await?;
        let adapter = self.adapter_for(cfg);
        adapter.stream_complete(&ctx, req, tx, cancel).await
    }
}
