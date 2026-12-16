pub mod error;
pub mod provider;
pub mod session;
pub mod workspace;

pub use error::{ResearchError, Result};
pub use provider::{ApiProtocol, ModelCapabilities, ModelDescriptor, ProviderConfig, ProviderKind};
pub use session::{
    default_claim_type, normalize_claim_type, CheckpointRecord, ContentBlock, FindingRecord,
    HistoryHit, Message, PlanStep, ResearchPlan, Role, Session, SessionStatus, SourceRecord,
    TokenUsage, ToolApprovalPolicy, ToolExecutionRecord, UsageRecord, VALID_CLAIM_TYPES,
};
pub use workspace::{
    wrap_untrusted_source, McpServerConfig, ProjectConfig, ResearchWorkspace,
};
