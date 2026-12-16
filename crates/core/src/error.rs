use thiserror::Error;

#[derive(Debug, Error)]
pub enum ResearchError {
    #[error("configuration error: {0}")]
    Config(String),

    #[error("vault / credential error: {0}")]
    Vault(String),

    #[error("provider '{provider}' error: {message}")]
    Provider {
        provider: String,
        message: String,
        status: Option<u16>,
        retryable: bool,
    },

    #[error("provider '{provider}' rate limited (retry after {retry_after_secs:?}s): {message}")]
    RateLimited {
        provider: String,
        retry_after_secs: Option<u64>,
        message: String,
    },

    #[error("session token budget exceeded ({used} / {limit} tokens)")]
    BudgetExceeded { used: u64, limit: u64 },

    #[error("unsupported capability for model '{model}': {capability} — {reason}")]
    UnsupportedCapability {
        model: String,
        capability: String,
        reason: String,
    },

    #[error("storage error: {0}")]
    Storage(String),

    #[error("tool '{tool}' error: {message}")]
    Tool { tool: String, message: String },

    #[error("permission denied for tool '{tool}': {reason}")]
    PermissionDenied { tool: String, reason: String },

    #[error("session '{0}' not found")]
    SessionNotFound(String),

    #[error("operation cancelled")]
    Cancelled,

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, ResearchError>;
