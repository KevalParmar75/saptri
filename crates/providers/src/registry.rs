use crate::capabilities::ModelCapabilityRegistry;
use chrono::Utc;
use saptri_core::{
    ApiProtocol, ModelCapabilities, ModelDescriptor, ProviderConfig, ProviderKind, ResearchError,
    Result,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct RegistryFile {
    version: u32,
    default_provider_id: Option<String>,
    providers: BTreeMap<String, ProviderConfig>,
}

#[derive(Debug, Clone)]
pub struct ProviderRegistry {
    path: PathBuf,
    data: RegistryFile,
}

impl ProviderRegistry {
    pub fn load(config_dir: impl AsRef<Path>) -> Result<Self> {
        let dir = config_dir.as_ref();
        std::fs::create_dir_all(dir)?;
        let path = dir.join("providers.json");
        let data = if path.exists() {
            let raw = std::fs::read_to_string(&path)?;
            serde_json::from_str::<RegistryFile>(&raw)
                .map_err(|e| ResearchError::Config(format!("invalid providers.json: {e}")))?
        } else {
            RegistryFile {
                version: 1,
                default_provider_id: None,
                providers: BTreeMap::new(),
            }
        };
        Ok(Self { path, data })
    }

    pub fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&self.data)?;
        std::fs::write(&self.path, json)?;
        Ok(())
    }

    pub fn add_or_update_provider(
        &mut self,
        id: impl Into<String>,
        kind: ProviderKind,
        protocol: Option<ApiProtocol>,
        base_url: Option<String>,
        display_name: Option<String>,
        env_var_name: Option<String>,
    ) -> Result<ProviderConfig> {
        let id = id.into().trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err(ResearchError::Config(
                "provider id cannot be empty".to_string(),
            ));
        }

        let now = Utc::now();
        let existing = self.data.providers.get(&id).cloned();
        let mut cfg = existing.unwrap_or_else(|| ProviderConfig::new(id.clone(), kind));
        cfg.kind = kind;
        cfg.protocol = protocol.unwrap_or_else(|| kind.default_protocol());
        if let Some(url) = base_url {
            let trimmed = url.trim().trim_end_matches('/').to_string();
            if !trimmed.is_empty() {
                cfg.base_url = trimmed;
            }
        }
        if let Some(name) = display_name {
            if !name.trim().is_empty() {
                cfg.display_name = name.trim().to_string();
            }
        }
        if let Some(env_var) = env_var_name {
            cfg.env_var_name = if env_var.trim().is_empty() {
                None
            } else {
                Some(env_var.trim().to_string())
            };
        }
        cfg.requires_api_key = kind.requires_api_key();
        cfg.updated_at = now;

        if self.data.default_provider_id.is_none() {
            self.data.default_provider_id = Some(id.clone());
        }

        self.data.providers.insert(id, cfg.clone());
        self.save()?;
        Ok(cfg)
    }

    pub fn remove_provider(&mut self, provider_id: &str) -> Result<bool> {
        let removed = self.data.providers.remove(provider_id).is_some();
        if self.data.default_provider_id.as_deref() == Some(provider_id) {
            self.data.default_provider_id = self.data.providers.keys().next().cloned();
        }
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    pub fn get_provider(&self, provider_id: &str) -> Option<&ProviderConfig> {
        self.data.providers.get(provider_id)
    }

    pub fn list_providers(&self) -> Vec<&ProviderConfig> {
        self.data.providers.values().collect()
    }

    pub fn default_provider_id(&self) -> Option<&str> {
        self.data.default_provider_id.as_deref()
    }

    pub fn set_default_provider(&mut self, provider_id: &str) -> Result<()> {
        if !self.data.providers.contains_key(provider_id) {
            return Err(ResearchError::Config(format!(
                "provider '{provider_id}' is not configured"
            )));
        }
        self.data.default_provider_id = Some(provider_id.to_string());
        self.save()
    }

    pub fn set_default_model(&mut self, provider_id: &str, model_id: &str) -> Result<()> {
        let provider = self.data.providers.get_mut(provider_id).ok_or_else(|| {
            ResearchError::Config(format!("provider '{provider_id}' is not configured"))
        })?;
        let kind = provider.kind;
        if !provider.models.iter().any(|m| m.id == model_id) {
            provider.models.push(ModelDescriptor {
                id: model_id.to_string(),
                display_name: model_id.to_string(),
                provider_id: provider_id.to_string(),
                capabilities: ModelCapabilityRegistry::infer(kind, model_id),
                manually_added: true,
            });
        }
        provider.default_model = Some(model_id.to_string());
        provider.updated_at = Utc::now();
        self.data.default_provider_id = Some(provider_id.to_string());
        self.save()
    }

    pub fn add_manual_model(
        &mut self,
        provider_id: &str,
        model_id: &str,
        display_name: Option<String>,
        capabilities: Option<ModelCapabilities>,
    ) -> Result<ModelDescriptor> {
        let provider = self.data.providers.get_mut(provider_id).ok_or_else(|| {
            ResearchError::Config(format!("provider '{provider_id}' is not configured"))
        })?;
        let caps = capabilities
            .unwrap_or_else(|| ModelCapabilityRegistry::infer(provider.kind, model_id));
        let desc = ModelDescriptor {
            id: model_id.to_string(),
            display_name: display_name.unwrap_or_else(|| model_id.to_string()),
            provider_id: provider_id.to_string(),
            capabilities: caps,
            manually_added: true,
        };
        if let Some(existing) = provider.models.iter_mut().find(|m| m.id == model_id) {
            *existing = desc.clone();
        } else {
            provider.models.push(desc.clone());
        }
        if provider.default_model.is_none() {
            provider.default_model = Some(model_id.to_string());
        }
        provider.updated_at = Utc::now();
        self.save()?;
        Ok(desc)
    }

    pub fn merge_discovered_models(
        &mut self,
        provider_id: &str,
        discovered: Vec<ModelDescriptor>,
    ) -> Result<Vec<ModelDescriptor>> {
        let provider = self.data.providers.get_mut(provider_id).ok_or_else(|| {
            ResearchError::Config(format!("provider '{provider_id}' is not configured"))
        })?;
        let manual: Vec<ModelDescriptor> = provider
            .models
            .iter()
            .filter(|m| m.manually_added)
            .cloned()
            .collect();

        let mut merged = discovered;
        for m in manual {
            if !merged.iter().any(|d| d.id == m.id) {
                merged.push(m);
            }
        }
        provider.models = merged.clone();
        if provider.default_model.is_none() {
            provider.default_model = merged.first().map(|m| m.id.clone());
        }
        provider.updated_at = Utc::now();
        self.save()?;
        Ok(merged)
    }

    pub fn model_capabilities(&self, provider_id: &str, model_id: &str) -> ModelCapabilities {
        if let Some(p) = self.data.providers.get(provider_id) {
            if let Some(m) = p.models.iter().find(|m| m.id == model_id) {
                if m.manually_added {
                    return m.capabilities.clone();
                }
            }
            return ModelCapabilityRegistry::infer(p.kind, model_id);
        }
        ModelCapabilities::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn provider_registry_persists_manual_and_discovered_models() {
        let dir = tempdir().unwrap();
        let mut reg = ProviderRegistry::load(dir.path()).unwrap();
        reg.add_or_update_provider(
            "openrouter",
            ProviderKind::OpenRouter,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        reg.add_manual_model("openrouter", "custom/my-model", None, None)
            .unwrap();
        reg.merge_discovered_models(
            "openrouter",
            vec![ModelDescriptor {
                id: "openai/gpt-4o".into(),
                display_name: "GPT-4o".into(),
                provider_id: "openrouter".into(),
                capabilities: ModelCapabilityRegistry::infer(
                    ProviderKind::OpenRouter,
                    "openai/gpt-4o",
                ),
                manually_added: false,
            }],
        )
        .unwrap();

        let reloaded = ProviderRegistry::load(dir.path()).unwrap();
        let cfg = reloaded.get_provider("openrouter").unwrap();
        assert_eq!(cfg.models.len(), 2);
        assert!(cfg.models.iter().any(|m| m.id == "custom/my-model"));
        assert!(cfg.models.iter().any(|m| m.id == "openai/gpt-4o"));
    }
}
