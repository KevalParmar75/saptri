use async_trait::async_trait;
use saptri_core::{ModelDescriptor, ResearchPlan, ToolExecutionRecord, UsageRecord};
use saptri_runtime::RuntimeEvent;
use saptri_tools::{ApprovalDecision, ApprovalHandler, ApprovalRequest};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

#[derive(Debug)]
pub enum UiEvent {
    UserMessage(String),
    AssistantStreamChunk(String),
    AssistantReasoningChunk(String),
    TurnStarted {
        turn: usize,
        provider_id: String,
        model_id: String,
    },
    ResearchPlanUpdated(ResearchPlan),
    ToolStarted {
        id: String,
        name: String,
        input: Value,
    },
    ToolCompleted {
        id: String,
        name: String,
        is_error: bool,
        preview: String,
    },
    ToolObserved {
        call_id: String,
        record: ToolExecutionRecord,
    },
    ApprovalRequested {
        request: ApprovalRequest,
        reply: oneshot::Sender<ApprovalDecision>,
    },
    UsageUpdated(UsageRecord),
    SourcesCountUpdated(usize),
    StatusNotice(String),
    Warning(String),
    ResearchCompleted {
        turns: usize,
        final_text: String,
    },
    ResearchFailed(String),
    ResearchCancelled,
    ModelsDiscovered {
        provider_id: String,
        models: Vec<ModelDescriptor>,
    },
    ModelsDiscoveryFailed {
        provider_id: String,
        error: String,
    },
    ProviderTested {
        provider_id: String,
        ok: bool,
        message: String,
        discovered: Vec<ModelDescriptor>,
    },
    PlanGenerated(Result<ResearchPlan, String>),
}

/// Bridges `RuntimeEvent` emissions from `AgentRuntime` into UI events cleanly.
pub async fn forward_runtime_events(
    mut rx: mpsc::UnboundedReceiver<RuntimeEvent>,
    tx: mpsc::UnboundedSender<UiEvent>,
) {
    while let Some(ev) = rx.recv().await {
        let mapped = match ev {
            RuntimeEvent::TurnStarted {
                turn,
                provider_id,
                model_id,
            } => UiEvent::TurnStarted {
                turn,
                provider_id,
                model_id,
            },
            RuntimeEvent::TextDelta(t) => UiEvent::AssistantStreamChunk(t),
            RuntimeEvent::ReasoningDelta(r) => UiEvent::AssistantReasoningChunk(r),
            RuntimeEvent::ToolCallRequested { id, name, input } => {
                UiEvent::ToolStarted { id, name, input }
            }
            RuntimeEvent::ToolExecutionFinished {
                id,
                name,
                is_error,
                preview,
            } => UiEvent::ToolCompleted {
                id,
                name,
                is_error,
                preview,
            },
            RuntimeEvent::ToolObserved { call_id, record } => {
                UiEvent::ToolObserved { call_id, record }
            }
            RuntimeEvent::SourcesUpdated(n) => UiEvent::SourcesCountUpdated(n),
            RuntimeEvent::PlanUpdated(p) => UiEvent::ResearchPlanUpdated(p),
            RuntimeEvent::Usage(u) => UiEvent::UsageUpdated(u),
            RuntimeEvent::Warning(w) => UiEvent::Warning(w),
            RuntimeEvent::Completed { turns, final_text } => {
                UiEvent::ResearchCompleted { turns, final_text }
            }
            RuntimeEvent::Cancelled => UiEvent::ResearchCancelled,
        };
        if tx.send(mapped).is_err() {
            break;
        }
    }
}

/// Non-blocking approval handler that prompts the user cleanly inside the TUI dialog.
pub struct TuiApprovalHandler {
    tx: mpsc::UnboundedSender<UiEvent>,
}

impl TuiApprovalHandler {
    pub fn new(tx: mpsc::UnboundedSender<UiEvent>) -> Self {
        Self { tx }
    }
}

#[async_trait]
impl ApprovalHandler for TuiApprovalHandler {
    async fn request_approval(&self, req: &ApprovalRequest) -> ApprovalDecision {
        let (reply_tx, reply_rx) = oneshot::channel();
        if self
            .tx
            .send(UiEvent::ApprovalRequested {
                request: req.clone(),
                reply: reply_tx,
            })
            .is_err()
        {
            return ApprovalDecision::DenyOnce;
        }
        reply_rx.await.unwrap_or(ApprovalDecision::DenyOnce)
    }
}
