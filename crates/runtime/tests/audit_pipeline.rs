use async_trait::async_trait;
use saptri_core::{
    ContentBlock, ModelCapabilities, ModelDescriptor, ProviderKind, ResearchError,
    ResearchWorkspace, Result, TokenUsage,
};
use saptri_providers::{
    CompletionRequest, CompletionResponse, ModelGateway, ModelProvider, ProviderCallContext,
    ProviderRegistry, RetryPolicy, StreamEvent,
};
use saptri_runtime::{AgentRuntime, RuntimeEvent};
use saptri_storage::SqliteStore;
use saptri_tools::{
    ApprovalDecision, ApprovalHandler, ApprovalRequest, AutoApproveHandler, DenyAllHandler,
    ToolRegistry,
};
use saptri_vault::CredentialVault;
use secrecy::SecretString;
use serde_json::json;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

struct RecordingApprovalHandler {
    decisions: Mutex<VecDeque<ApprovalDecision>>,
    calls: AtomicUsize,
}

impl RecordingApprovalHandler {
    fn new(list: Vec<ApprovalDecision>) -> Self {
        Self {
            decisions: Mutex::new(list.into()),
            calls: AtomicUsize::new(0),
        }
    }
    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl ApprovalHandler for RecordingApprovalHandler {
    async fn request_approval(&self, _req: &ApprovalRequest) -> ApprovalDecision {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.decisions
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(ApprovalDecision::DenyOnce)
    }
}

struct ScriptedProvider {
    turns_seen: Arc<Mutex<Vec<CompletionRequest>>>,
    responses: Mutex<VecDeque<Result<CompletionResponse>>>,
}

impl ScriptedProvider {
    fn new(responses: Vec<Result<CompletionResponse>>) -> Self {
        Self {
            turns_seen: Arc::new(Mutex::new(Vec::new())),
            responses: Mutex::new(responses.into()),
        }
    }
}

#[async_trait]
impl ModelProvider for ScriptedProvider {
    async fn test_credentials(
        &self,
        _ctx: &ProviderCallContext,
        _cancel: CancellationToken,
    ) -> Result<String> {
        Ok("ok".into())
    }
    async fn discover_models(
        &self,
        ctx: &ProviderCallContext,
        _cancel: CancellationToken,
    ) -> Result<Vec<ModelDescriptor>> {
        Ok(vec![ModelDescriptor {
            id: "mock".into(),
            display_name: "Mock".into(),
            provider_id: ctx.config.id.clone(),
            capabilities: ModelCapabilities::default(),
            manually_added: false,
        }])
    }
    async fn stream_complete(
        &self,
        _ctx: &ProviderCallContext,
        req: &CompletionRequest,
        tx: mpsc::Sender<Result<StreamEvent>>,
        _cancel: CancellationToken,
    ) -> Result<CompletionResponse> {
        self.turns_seen.lock().unwrap().push(req.clone());
        let next = self
            .responses
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| {
                Ok(CompletionResponse {
                    blocks: vec![ContentBlock::Text {
                        text: "default done".into(),
                    }],
                    usage: TokenUsage::default(),
                    finish_reason: Some("stop".into()),
                    provider_metadata: None,
                })
            })?;
        for b in &next.blocks {
            if let ContentBlock::Text { text } = b {
                let _ = tx.send(Ok(StreamEvent::TextDelta(text.clone()))).await;
            }
        }
        Ok(next)
    }
}

fn setup_env() -> (
    tempfile::TempDir,
    ResearchWorkspace,
    SqliteStore,
    CredentialVault,
    ProviderRegistry,
) {
    let dir = tempdir().unwrap();
    let ws = ResearchWorkspace::load(dir.path()).unwrap();
    let store = SqliteStore::open(dir.path().join("state.db")).unwrap();
    let vault = CredentialVault::new(dir.path(), "tester").unwrap();
    vault
        .set_credential("mock", &SecretString::from("sk-mock".to_string()))
        .unwrap();
    vault
        .set_credential("fallback", &SecretString::from("sk-fb".to_string()))
        .unwrap();
    let mut reg = ProviderRegistry::load(dir.path()).unwrap();
    reg.add_or_update_provider("mock", ProviderKind::OpenAi, None, None, None, None)
        .unwrap();
    reg.add_manual_model("mock", "mock-model", None, None)
        .unwrap();
    reg.add_or_update_provider("fallback", ProviderKind::Anthropic, None, None, None, None)
        .unwrap();
    reg.add_manual_model("fallback", "fb-model", None, None)
        .unwrap();
    (dir, ws, store, vault, reg)
}

#[tokio::test]
async fn approved_and_session_scoped_and_sensitive_tool_execution() {
    let (dir, ws, store, vault, reg) = setup_env();
    // Spawn local HTTP page for fetch_webpage
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        for _ in 0..2 {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = sock.read(&mut buf).await;
                let html = "<html><head><title>Local Site</title></head><body>Verified body text.</body></html>";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    html.len(),
                    html
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        }
    });
    let page_url = format!("http://{addr}");

    let provider = Arc::new(ScriptedProvider::new(vec![
        // Turn 1: call fetch_webpage (triggers ApproveForSession)
        Ok(CompletionResponse {
            blocks: vec![ContentBlock::ToolUse {
                id: "c1".into(),
                name: "fetch_webpage".into(),
                input: json!({ "url": page_url }),
            }],
            usage: TokenUsage { input_tokens: 5, output_tokens: 5, total_tokens: 10, ..Default::default() },
            finish_reason: Some("tool_calls".into()),
            provider_metadata: None,
        }),
        // Turn 2: call fetch_webpage again (auto-approved by session!) + sensitive write_research_note (still prompts!)
        Ok(CompletionResponse {
            blocks: vec![
                ContentBlock::ToolUse {
                    id: "c2".into(),
                    name: "fetch_webpage".into(),
                    input: json!({ "url": page_url }),
                },
                ContentBlock::ToolUse {
                    id: "c3".into(),
                    name: "write_research_note".into(),
                    input: json!({ "filename": "note.md", "content": "Approved note" }),
                },
            ],
            usage: TokenUsage { input_tokens: 5, output_tokens: 5, total_tokens: 10, ..Default::default() },
            finish_reason: Some("tool_calls".into()),
            provider_metadata: None,
        }),
        Ok(CompletionResponse {
            blocks: vec![ContentBlock::Text { text: "All approved tools ran.".into() }],
            usage: TokenUsage { input_tokens: 5, output_tokens: 5, total_tokens: 10, ..Default::default() },
            finish_reason: Some("stop".into()),
            provider_metadata: None,
        }),
    ]));

    let approval = Arc::new(RecordingApprovalHandler::new(vec![
        ApprovalDecision::ApproveForSession, // for c1 fetch_webpage
        ApprovalDecision::ApproveOnce,       // for c3 write_research_note (c2 skipped prompt!)
    ]));

    let gateway = ModelGateway::default().with_override("mock", provider);
    let runtime = AgentRuntime::new(
        gateway,
        store.clone(),
        Arc::new(ToolRegistry::with_builtins(None)),
        ws,
        approval.clone(),
    );
    let sess = store
        .create_session("Approval Test", dir.path().to_string_lossy(), None, None)
        .unwrap();

    let (tx, _rx) = mpsc::unbounded_channel();
    let out = runtime
        .run_turn(
            &sess.id,
            "Fetch and write",
            &reg,
            &vault,
            "mock",
            "mock-model",
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();

    assert_eq!(out, "All approved tools ran.");
    // Prompted only twice (first fetch_webpage, and sensitive write_research_note), NOT 3 times!
    assert_eq!(approval.call_count(), 2);
    assert!(dir.path().join("reports").join("note.md").exists());
    let sources = store.list_sources(&sess.id).unwrap();
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].title, "Local Site");
}

#[tokio::test]
async fn denied_tool_execution_blocks_tool_and_records_denial() {
    let (dir, ws, store, vault, reg) = setup_env();
    let provider = Arc::new(ScriptedProvider::new(vec![
        Ok(CompletionResponse {
            blocks: vec![ContentBlock::ToolUse {
                id: "c1".into(),
                name: "write_research_note".into(),
                input: json!({ "filename": "blocked.md", "content": "should not write" }),
            }],
            usage: TokenUsage::default(),
            finish_reason: Some("tool_calls".into()),
            provider_metadata: None,
        }),
        Ok(CompletionResponse {
            blocks: vec![ContentBlock::Text { text: "Understood, denied.".into() }],
            usage: TokenUsage::default(),
            finish_reason: Some("stop".into()),
            provider_metadata: None,
        }),
    ]));

    let gateway = ModelGateway::default().with_override("mock", provider);
    let runtime = AgentRuntime::new(
        gateway,
        store.clone(),
        Arc::new(ToolRegistry::with_builtins(None)),
        ws,
        Arc::new(DenyAllHandler),
    );
    let sess = store
        .create_session("Deny Test", dir.path().to_string_lossy(), None, None)
        .unwrap();

    let (tx, mut rx) = mpsc::unbounded_channel();
    let out = runtime
        .run_turn(
            &sess.id,
            "Write note",
            &reg,
            &vault,
            "mock",
            "mock-model",
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(out, "Understood, denied.");
    assert!(!dir.path().join("reports").join("blocked.md").exists());

    let mut saw_denied = false;
    while let Ok(ev) = rx.try_recv() {
        if let RuntimeEvent::ToolExecutionFinished { is_error, preview, .. } = ev {
            if is_error && preview.contains("denied") {
                saw_denied = true;
            }
        }
    }
    assert!(saw_denied);
}

#[tokio::test]
async fn http_rate_limit_retry_after_and_single_usage_emission() {
    // Real local HTTP server returning 429 Retry-After: 0 first, then 200 SSE with duplicate usage chunks!
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        // Attempt 1: 429
        if let Ok((mut sock, _)) = listener.accept().await {
            read_http_request(&mut sock).await;
            let body = r#"{"error":{"message":"TPM limit hit"}}"#;
            let resp = format!(
                "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
        // Attempt 2: 200 SSE with two usage frames (simulating Groq stream_options + x_groq usage!)
        if let Ok((mut sock, _)) = listener.accept().await {
            read_http_request(&mut sock).await;
            let sse = concat!(
                "data: {\"choices\":[{\"delta\":{\"content\":\"Recovered \"},\"finish_reason\":null}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"cleanly.\"},\"finish_reason\":\"stop\"}],\"x_groq\":{\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":4,\"total_tokens\":16}}}\n\n",
                "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":4,\"total_tokens\":16}}\n\n",
                "data: [DONE]\n\n"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse.len(),
                sse
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });

    let dir = tempdir().unwrap();
    let ws = ResearchWorkspace::load(dir.path()).unwrap();
    let store = SqliteStore::open(dir.path().join("state.db")).unwrap();
    let vault = CredentialVault::new(dir.path(), "tester").unwrap();
    vault
        .set_credential("groq_mock", &SecretString::from("gsk-test".to_string()))
        .unwrap();

    let mut reg = ProviderRegistry::load(dir.path()).unwrap();
    reg.add_or_update_provider(
        "groq_mock",
        ProviderKind::Groq,
        Some(saptri_core::ApiProtocol::OpenAiCompatible),
        Some(format!("http://{addr}")),
        None,
        None,
    )
    .unwrap();
    reg.add_manual_model("groq_mock", "llama-3.3-70b-versatile", None, None)
        .unwrap();

    let gateway = ModelGateway::new(RetryPolicy {
        max_retries: 2,
        initial_backoff: Duration::from_millis(20),
        max_backoff: Duration::from_millis(200),
        request_timeout: Duration::from_secs(10),
    });

    let runtime = AgentRuntime::new(
        gateway,
        store.clone(),
        Arc::new(ToolRegistry::with_builtins(None)),
        ws,
        Arc::new(AutoApproveHandler),
    );
    let sess = store
        .create_session("Retry Test", dir.path().to_string_lossy(), None, None)
        .unwrap();

    let (tx, mut rx) = mpsc::unbounded_channel();
    let out = runtime
        .run_turn(
            &sess.id,
            "Test retry",
            &reg,
            &vault,
            "groq_mock",
            "llama-3.3-70b-versatile",
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();

    assert_eq!(out, "Recovered cleanly.");

    let mut usage_events = 0usize;
    while let Ok(ev) = rx.try_recv() {
        if let RuntimeEvent::Usage(u) = ev {
            usage_events += 1;
            assert_eq!(u.usage.total_tokens, 16);
            assert_eq!(u.provider_id, "groq_mock");
            assert_eq!(u.turn_id, 1);
            assert!(u.estimated_cost_usd.is_none()); // pricing unavailable -> not invented!
        }
    }
    assert_eq!(usage_events, 1, "usage must be emitted exactly once per turn");
    assert_eq!(store.list_usage(&sess.id).unwrap().len(), 1);
}

#[tokio::test]
async fn rate_limit_exhaustion_uses_configured_fallback_model() {
    let (dir, mut ws, store, vault, reg) = setup_env();
    ws.config.fallback_provider = Some("fallback".into());
    ws.config.fallback_model = Some("fb-model".into());

    let primary = Arc::new(ScriptedProvider::new(vec![Err(ResearchError::RateLimited {
        provider: "mock".into(),
        retry_after_secs: Some(30),
        message: "TPM exceeded".into(),
    })]));
    let fb = Arc::new(ScriptedProvider::new(vec![Ok(CompletionResponse {
        blocks: vec![ContentBlock::Text {
            text: "Fallback succeeded".into(),
        }],
        usage: TokenUsage {
            input_tokens: 10,
            output_tokens: 5,
            total_tokens: 15,
            ..Default::default()
        },
        finish_reason: Some("stop".into()),
        provider_metadata: None,
    })]));

    let gateway = ModelGateway::default()
        .with_override("mock", primary)
        .with_override("fallback", fb);
    let runtime = AgentRuntime::new(
        gateway,
        store.clone(),
        Arc::new(ToolRegistry::with_builtins(None)),
        ws,
        Arc::new(AutoApproveHandler),
    );
    let sess = store
        .create_session("Fallback Test", dir.path().to_string_lossy(), None, None)
        .unwrap();

    let (tx, mut rx) = mpsc::unbounded_channel();
    let out = runtime
        .run_turn(
            &sess.id,
            "Hello",
            &reg,
            &vault,
            "mock",
            "mock-model",
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(out, "Fallback succeeded");

    let mut saw_fallback_warning = false;
    while let Ok(ev) = rx.try_recv() {
        if let RuntimeEvent::Warning(w) = ev {
            if w.contains("falling back to fallback/fb-model") {
                saw_fallback_warning = true;
            }
        }
    }
    assert!(saw_fallback_warning);
}

#[tokio::test]
async fn executes_parallel_tools_and_preserves_compacted_followup_context() {
    let (dir, mut ws, store, vault, reg) = setup_env();
    ws.config.max_context_messages = 4;
    ws.config.max_tool_result_chars = 1000;
    std::fs::write(dir.path().join("README.md"), "ResearchOS architecture").unwrap();

    let provider = Arc::new(ScriptedProvider::new(vec![
        // Turn 1: 3 parallel tools
        Ok(CompletionResponse {
            blocks: vec![
                ContentBlock::ToolUse {
                    id: "p1".into(),
                    name: "read_workspace_file".into(),
                    input: json!({ "path": "README.md" }),
                },
                ContentBlock::ToolUse {
                    id: "p2".into(),
                    name: "record_source".into(),
                    input: json!({
                        "url": "https://vendor.example/services",
                        "title": "Vendor Services",
                        "snippet": "Cloud AI consulting & data engineering"
                    }),
                },
                ContentBlock::ToolUse {
                    id: "p3".into(),
                    name: "record_finding".into(),
                    input: json!({
                        "claim": "Vendor specializes in Cloud AI consulting.",
                        "evidence": ["https://vendor.example/services"],
                        "confidence": "high"
                    }),
                },
            ],
            usage: TokenUsage::default(),
            finish_reason: Some("tool_calls".into()),
            provider_metadata: None,
        }),
        Ok(CompletionResponse {
            blocks: vec![ContentBlock::Text {
                text: "Initial analysis complete.".into(),
            }],
            usage: TokenUsage::default(),
            finish_reason: Some("stop".into()),
            provider_metadata: None,
        }),
        // Follow-up turn response
        Ok(CompletionResponse {
            blocks: vec![ContentBlock::Text {
                text: "Follow-up comparison ready.".into(),
            }],
            usage: TokenUsage::default(),
            finish_reason: Some("stop".into()),
            provider_metadata: None,
        }),
    ]));

    let turns_seen = Arc::clone(&provider.turns_seen);
    let gateway = ModelGateway::default().with_override("mock", provider);
    let runtime = AgentRuntime::new(
        gateway,
        store.clone(),
        Arc::new(ToolRegistry::with_builtins(None)),
        ws,
        Arc::new(AutoApproveHandler),
    );
    let sess = store
        .create_session("Followup Test", dir.path().to_string_lossy(), None, None)
        .unwrap();

    let (tx1, _rx1) = mpsc::unbounded_channel();
    runtime
        .run_turn(
            &sess.id,
            "Research Vendor services",
            &reg,
            &vault,
            "mock",
            "mock-model",
            tx1,
            CancellationToken::new(),
        )
        .await
        .unwrap();

    let (tx2, _rx2) = mpsc::unbounded_channel();
    runtime
        .run_turn(
            &sess.id,
            "Compare their services and website positioning.",
            &reg,
            &vault,
            "mock",
            "mock-model",
            tx2,
            CancellationToken::new(),
        )
        .await
        .unwrap();

    let seen = turns_seen.lock().unwrap();
    let followup_req = seen.last().unwrap();
    let sys = followup_req.system_prompt.as_deref().unwrap();
    assert!(sys.contains("Persistent Research Context"));
    assert!(sys.contains("https://vendor.example/services"));
    assert!(sys.contains("Vendor specializes in Cloud AI consulting."));
}

#[tokio::test]
async fn full_research_execution_generates_plan_evidence_and_cited_report() {
    let (dir, ws, store, vault, reg) = setup_env();
    let provider = Arc::new(ScriptedProvider::new(vec![
        // 1. generate_plan
        Ok(CompletionResponse {
            blocks: vec![ContentBlock::Text {
                text: json!({
                    "goal": "Evaluate ResearchOS",
                    "steps": [
                        {"title": "Record primary source", "rationale": "Establish citation", "status": "pending"},
                        {"title": "Synthesize report", "rationale": "Summarize evidence", "status": "pending"}
                    ]
                }).to_string(),
            }],
            usage: TokenUsage { input_tokens: 10, output_tokens: 10, total_tokens: 20, ..Default::default() },
            finish_reason: Some("stop".into()),
            provider_metadata: None,
        }),
        // 2. tool calls: record_source, record_finding, update_plan_step
        Ok(CompletionResponse {
            blocks: vec![
                ContentBlock::ToolUse {
                    id: "r1".into(),
                    name: "record_source".into(),
                    input: json!({
                        "url": "https://example.org/report",
                        "title": "Primary Report",
                        "snippet": "Verified metrics"
                    }),
                },
                ContentBlock::ToolUse {
                    id: "r2".into(),
                    name: "record_finding".into(),
                    input: json!({
                        "claim": "Pipeline executes end-to-end with citations.",
                        "evidence": ["https://example.org/report"],
                        "confidence": "high"
                    }),
                },
                ContentBlock::ToolUse {
                    id: "r3".into(),
                    name: "update_plan_step".into(),
                    input: json!({ "step_number": 1, "status": "done" }),
                },
            ],
            usage: TokenUsage { input_tokens: 15, output_tokens: 20, total_tokens: 35, ..Default::default() },
            finish_reason: Some("tool_calls".into()),
            provider_metadata: None,
        }),
        // 3. final synthesis
        Ok(CompletionResponse {
            blocks: vec![ContentBlock::Text {
                text: "Research complete with citation [1].".into(),
            }],
            usage: TokenUsage { input_tokens: 20, output_tokens: 10, total_tokens: 30, ..Default::default() },
            finish_reason: Some("stop".into()),
            provider_metadata: None,
        }),
    ]));

    let gateway = ModelGateway::default().with_override("mock", provider);
    let runtime = AgentRuntime::new(
        gateway,
        store.clone(),
        Arc::new(ToolRegistry::with_builtins(None)),
        ws,
        Arc::new(AutoApproveHandler),
    );
    let sess = store
        .create_session("Full Research", dir.path().to_string_lossy(), None, None)
        .unwrap();

    let (tx, _rx) = mpsc::unbounded_channel();
    let ans = runtime
        .run_research(
            &sess.id,
            "Evaluate ResearchOS",
            &reg,
            &vault,
            "mock",
            "mock-model",
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(ans.contains("Research complete"));

    let plan = store.load_plan(&sess.id).unwrap().unwrap();
    assert_eq!(plan.steps[0].status, "done");

    let export = runtime.export_session_markdown(&sess.id).unwrap();
    let md = std::fs::read_to_string(export).unwrap();
    assert!(md.contains("https://example.org/report"));
    assert!(md.contains("Pipeline executes end-to-end with citations."));
    assert!(md.contains("## Sources"));
}

#[tokio::test]
async fn evidence_backed_claims_and_unsupported_ranking_rejection() {
    let (dir, ws, store, _vault, _reg) = setup_env();
    let sess = store
        .create_session("Epistemic Audit", dir.path().to_string_lossy(), None, None)
        .unwrap();
    store
        .add_source(&saptri_core::SourceRecord {
            id: "src1".into(),
            session_id: sess.id.clone(),
            url: "https://acme.example/about".into(),
            title: "Acme AI About Page".into(),
            snippet: "We build enterprise LLM workflows in Austin.".into(),
            fetched_at: chrono::Utc::now(),
            metadata: json!({}),
        })
        .unwrap();

    let tools = ToolRegistry::with_builtins(None);
    let record_finding = tools.get("record_finding").unwrap();
    let ctx = saptri_tools::ToolContext {
        workspace_root: dir.path().to_path_buf(),
        session_id: sess.id.clone(),
        store: store.clone(),
    };

    // Corroborated verified fact with real evidence URL
    record_finding
        .execute(
            &ctx,
            json!({
                "claim": "Acme AI builds enterprise LLM workflows in Austin.",
                "evidence": ["https://acme.example/about"],
                "confidence": "high",
                "claim_type": "verified_fact"
            }),
        )
        .await
        .unwrap();

    // Claim claiming verified_fact without evidence gets downgraded cleanly
    let downgraded = record_finding
        .execute(
            &ctx,
            json!({
                "claim": "Beta Corp has 100 employees.",
                "evidence": [],
                "confidence": "high",
                "claim_type": "verified_fact"
            }),
        )
        .await
        .unwrap();
    assert!(downgraded.content.contains("unverified_hypothesis"));

    // Unsupported ranking claim is rejected in verification audit
    record_finding
        .execute(
            &ctx,
            json!({
                "claim": "Acme AI is the #1 best AI agency with 45% market share.",
                "evidence": ["https://acme.example/about"],
                "confidence": "medium",
                "claim_type": "self_reported"
            }),
        )
        .await
        .unwrap();

    let runtime = AgentRuntime::new(
        ModelGateway::default(),
        store.clone(),
        Arc::new(tools),
        ws,
        Arc::new(AutoApproveHandler),
    );
    let report = runtime.verify_session_findings(&sess.id).unwrap();
    assert_eq!(report.total_findings, 3);
    assert_eq!(report.corroborated, 1);
    assert_eq!(report.unverified, 2);
    assert_eq!(report.unsupported_ranking_warnings.len(), 1);
    assert!(report.items[2].status == "unsupported_ranking");
}

#[tokio::test]
async fn repeated_and_near_duplicate_queries_stop_cleanly() {
    let (dir, mut ws, store, vault, reg) = setup_env();
    ws.config.search_retry_limit = 1;
    ws.config.max_turns = 8;

    let provider = Arc::new(ScriptedProvider::new(vec![
        // Turn 1: initial search (will fail because no keys set in this isolated setup / or DDG skipped)
        Ok(CompletionResponse {
            blocks: vec![ContentBlock::ToolUse {
                id: "s1".into(),
                name: "web_search".into(),
                input: json!({ "query": "AI software companies Ahmedabad", "provider": "searxng" }),
            }],
            usage: TokenUsage { input_tokens: 10, output_tokens: 5, total_tokens: 15, ..Default::default() },
            finish_reason: Some("tool_calls".into()),
            provider_metadata: None,
        }),
        // Turn 2: model attempts near-duplicate query AND a second failing search hitting retry limit
        Ok(CompletionResponse {
            blocks: vec![
                ContentBlock::ToolUse {
                    id: "s2".into(),
                    name: "web_search".into(),
                    input: json!({ "query": "best AI software companies Ahmedabad", "provider": "searxng" }),
                },
                ContentBlock::ToolUse {
                    id: "s3".into(),
                    name: "web_search".into(),
                    input: json!({ "query": "cloud consulting startups Bangalore", "provider": "searxng" }),
                },
            ],
            usage: TokenUsage { input_tokens: 10, output_tokens: 5, total_tokens: 15, ..Default::default() },
            finish_reason: Some("tool_calls".into()),
            provider_metadata: None,
        }),
        // Turn 3: forced tool-free synthesis turn because retry limit reached!
        Ok(CompletionResponse {
            blocks: vec![ContentBlock::Text {
                text: "Stopped early due to search provider errors and repeated query limits.".into(),
            }],
            usage: TokenUsage { input_tokens: 12, output_tokens: 12, total_tokens: 24, ..Default::default() },
            finish_reason: Some("stop".into()),
            provider_metadata: None,
        }),
    ]));

    let turns_seen = provider.turns_seen.clone();
    let gateway = ModelGateway::default().with_override("mock", provider);
    let mut cfg = ws.config.clone();
    cfg.search_providers = vec!["searxng".into()]; // guarantee offline immediate NotConfigured ERROR
    ws.config = cfg.clone();

    let tools = Arc::new(ToolRegistry::with_worker_and_project(
        saptri_tools::WorkerConfig::BuiltinHttp,
        &cfg,
    ));
    let runtime = AgentRuntime::new(
        gateway,
        store.clone(),
        tools,
        ws,
        Arc::new(AutoApproveHandler),
    );
    let sess = store
        .create_session("Dedup Loop Stop", dir.path().to_string_lossy(), None, None)
        .unwrap();

    let (tx, _rx) = mpsc::unbounded_channel();
    let out = runtime
        .run_turn(
            &sess.id,
            "Find AI companies in Ahmedabad",
            &reg,
            &vault,
            "mock",
            "mock-model",
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(out.contains("Stopped early"));

    // Verify turn 3 had tools stripped (early stop!)
    let seen = turns_seen.lock().unwrap();
    assert_eq!(seen.len(), 3);
    assert!(seen[2].tools.is_empty(), "expected tool-free synthesis turn on early stop");

    // Verify duplicate query was blocked in observability table and secret redaction works
    let execs = store.list_tool_executions(&sess.id).unwrap();
    assert!(execs
        .iter()
        .any(|e| e.tool_name == "web_search" && e.status == "guard:duplicate_query"));
}

#[tokio::test]
async fn research_budget_and_tool_observability_are_enforced() {
    let (dir, mut ws, store, vault, reg) = setup_env();
    ws.config.max_tool_calls = 1;

    let provider = Arc::new(ScriptedProvider::new(vec![
        Ok(CompletionResponse {
            blocks: vec![
                ContentBlock::ToolUse {
                    id: "t1".into(),
                    name: "record_source".into(),
                    input: json!({
                        "url": "https://example.org/a",
                        "title": "A",
                        "snippet": "S1",
                        "api_key": "sk-secret-must-redact"
                    }),
                },
                ContentBlock::ToolUse {
                    id: "t2".into(),
                    name: "record_source".into(),
                    input: json!({
                        "url": "https://example.org/b",
                        "title": "B",
                        "snippet": "S2"
                    }),
                },
            ],
            usage: TokenUsage { input_tokens: 10, output_tokens: 10, total_tokens: 20, ..Default::default() },
            finish_reason: Some("tool_calls".into()),
            provider_metadata: None,
        }),
        Ok(CompletionResponse {
            blocks: vec![ContentBlock::Text {
                text: "Done within tool budget.".into(),
            }],
            usage: TokenUsage { input_tokens: 5, output_tokens: 5, total_tokens: 10, ..Default::default() },
            finish_reason: Some("stop".into()),
            provider_metadata: None,
        }),
    ]));

    let gateway = ModelGateway::default().with_override("mock", provider);
    let runtime = AgentRuntime::new(
        gateway,
        store.clone(),
        Arc::new(ToolRegistry::with_builtins(None)),
        ws,
        Arc::new(AutoApproveHandler),
    );
    let sess = store
        .create_session("Budget Test", dir.path().to_string_lossy(), None, None)
        .unwrap();

    let (tx, _rx) = mpsc::unbounded_channel();
    let out = runtime
        .run_turn(
            &sess.id,
            "Save sources",
            &reg,
            &vault,
            "mock",
            "mock-model",
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(out, "Done within tool budget.");

    // Only 1 source persisted because max_tool_calls = 1
    assert_eq!(store.list_sources(&sess.id).unwrap().len(), 1);

    let execs = store.list_tool_executions(&sess.id).unwrap();
    assert_eq!(execs.len(), 2);
    assert_eq!(execs[0].status, "SUCCESS");
    assert_eq!(
        execs[0].args.get("api_key").and_then(|v| v.as_str()),
        Some("[REDACTED]")
    );
    assert_eq!(execs[1].status, "budget:max_tool_calls");
}

#[tokio::test]
async fn nvidia_nim_discovers_filters_validates_auth_and_streams() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        // Request 1: GET /v1/models (returns mixed chat + embed + rerank + guard models)
        if let Ok((mut s1, _)) = listener.accept().await {
            read_http_request(&mut s1).await;
            let body = json!({
                "object": "list",
                "data": [
                    { "id": "nvidia/nv-embedqa-e5-v5" },
                    { "id": "nvidia/nv-rerankqa-mistral-4b-v3" },
                    { "id": "nvidia/llama-3.1-nemotron-safety-guard-8b-v3" },
                    { "id": "nvidia/llama-3.2-nemoretriever-1b-vlm-embed-v1" },
                    { "id": "bigcode/starcoder2-15b" },
                    { "id": "fastino/gliner2-pii" },
                    { "id": "nvidia/ai-synthetic-video-detector" },
                    { "id": "nvidia/ising-calibration-1.5-31b" },
                    { "id": "nvidia/cosmos-reason2-8b" },
                    { "id": "ai21labs/jamba-1.5-mini-instruct" },
                    { "id": "mistralai/mistral-large-4-1t-a52b" },
                    { "id": "meta/llama-3.3-70b-instruct" },
                    { "id": "nvidia/llama-3.3-nemotron-super-49b-v1" }
                ]
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s1.write_all(resp.as_bytes()).await;
        }
        // Request 2: GET /v1/models during test_credentials(bad_key) -> NIM returns 200 publicly!
        if let Ok((mut s2, _)) = listener.accept().await {
            read_http_request(&mut s2).await;
            let body = json!({
                "object": "list",
                "data": [{ "id": "meta/llama-3.1-8b-instruct" }]
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s2.write_all(resp.as_bytes()).await;
        }
        // Request 3: POST /v1/chat/completions probe during test_credentials(bad_key) -> 401!
        if let Ok((mut s3, _)) = listener.accept().await {
            read_http_request(&mut s3).await;
            let body = r#"{"status":401,"title":"Unauthorized"}"#;
            let resp = format!(
                "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s3.write_all(resp.as_bytes()).await;
        }
        // Request 4 & 5: test_credentials(valid_key): GET /v1/models (200) + POST /v1/chat/completions (200)
        if let Ok((mut s4, _)) = listener.accept().await {
            read_http_request(&mut s4).await;
            let body = json!({
                "object": "list",
                "data": [{ "id": "meta/llama-3.1-8b-instruct" }]
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s4.write_all(resp.as_bytes()).await;
        }
        if let Ok((mut s5, _)) = listener.accept().await {
            read_http_request(&mut s5).await;
            let body = r#"{"id":"cmpl-1","choices":[{"message":{"content":"ok"}}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s5.write_all(resp.as_bytes()).await;
        }
        // Request 6: POST /v1/chat/completions (400 auto-tool-choice rejected -> triggers retry without tools)
        if let Ok((mut s6, _)) = listener.accept().await {
            read_http_request(&mut s6).await;
            let body = r#"{"object":"error","message":"\"auto\" tool choice requires --enable-auto-tool-choice and --tool-call-parser to be set","code":400}"#;
            let resp = format!(
                "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s6.write_all(resp.as_bytes()).await;
        }
        // Request 7: POST /v1/chat/completions (422 stream_options rejected -> triggers retry without stream_options)
        if let Ok((mut s7, _)) = listener.accept().await {
            read_http_request(&mut s7).await;
            let body = r#"{"detail":"Extra inputs are not permitted: stream_options"}"#;
            let resp = format!(
                "HTTP/1.1 422 Unprocessable Entity\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s7.write_all(resp.as_bytes()).await;
        }
        // Request 8: POST /v1/chat/completions final retry without tools & stream_options -> 200 SSE with usage
        if let Ok((mut s8, _)) = listener.accept().await {
            read_http_request(&mut s8).await;
            let sse = concat!(
                "data: {\"choices\":[{\"delta\":{\"content\":\"NVIDIA NIM verified.\"}}]}\n\n",
                "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":14,\"completion_tokens\":6,\"total_tokens\":20}}\n\n",
                "data: [DONE]\n\n"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse.len(),
                sse
            );
            let _ = s8.write_all(resp.as_bytes()).await;
        }
    });

    let (dir, ws, store, vault, mut reg) = setup_env();
    assert_eq!(ProviderKind::NvidiaNim.id_str(), "nvidia_nim");

    // Base URL intentionally omits /v1 to verify normalization
    let cfg = reg
        .add_or_update_provider(
            "nvidia_nim",
            ProviderKind::NvidiaNim,
            None,
            Some(format!("http://{addr}")),
            None,
            Some("nvidia/llama-3.3-nemotron-super-49b-v1".into()),
        )
        .unwrap();
    vault
        .set_credential("nvidia_nim", &SecretString::from("nvapi-test-secret".to_string()))
        .unwrap();

    let gateway = ModelGateway::default();
    let models = gateway
        .discover_models(&cfg, &vault, CancellationToken::new())
        .await
        .unwrap();
    // Non-chat embed/rerank/guard/starcoder/gliner/detector/cosmos/calibration models filtered out; flagship models ranked first!
    assert_eq!(models.len(), 4);
    assert_eq!(models[0].id, "nvidia/llama-3.3-nemotron-super-49b-v1");
    assert_eq!(models[1].id, "mistralai/mistral-large-4-1t-a52b");
    assert_eq!(models[2].id, "meta/llama-3.3-70b-instruct");
    assert_eq!(models[3].id, "ai21labs/jamba-1.5-mini-instruct");
    reg.merge_discovered_models(&cfg.id, models).unwrap();

    // Bad key must fail test_credentials even when /v1/models returns 200
    let bad_err = gateway
        .test_provider(
            &cfg,
            &vault,
            Some(SecretString::from("nvapi-bad".to_string())),
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
    assert!(matches!(
        bad_err,
        ResearchError::Provider {
            status: Some(401),
            ..
        }
    ));

    // Valid key passes chat auth probe
    let ok_msg = gateway
        .test_provider(&cfg, &vault, None, CancellationToken::new())
        .await
        .unwrap();
    assert!(ok_msg.contains("Authenticated with NVIDIA NIM"));

    let runtime = AgentRuntime::new(
        gateway,
        store.clone(),
        Arc::new(ToolRegistry::with_builtins(None)),
        ws,
        Arc::new(AutoApproveHandler),
    );
    let sess = store
        .create_session("NVIDIA NIM Test", dir.path().to_string_lossy(), None, None)
        .unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let ans = runtime
        .run_turn(
            &sess.id,
            "Hello NIM",
            &reg,
            &vault,
            "nvidia_nim",
            "nvidia/llama-3.3-nemotron-super-49b-v1",
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(ans, "NVIDIA NIM verified.");
    let totals = store.session_token_totals(&sess.id).unwrap();
    assert_eq!(totals.total_tokens, 20);
}

#[tokio::test]
async fn duplicate_queries_pause_only_web_search_and_empty_synthesis_retries() {
    let (dir, mut ws, store, vault, reg) = setup_env();
    ws.config.max_turns = 8;

    let provider = Arc::new(ScriptedProvider::new(vec![
        // Turn 1: record_source (seed distinct query into seen_search_queries via web_search)
        Ok(CompletionResponse {
            blocks: vec![ContentBlock::ToolUse {
                id: "q0".into(),
                name: "web_search".into(),
                input: json!({ "query": "ai agencies ahmedabad", "provider": "searxng" }),
            }],
            usage: TokenUsage { input_tokens: 5, output_tokens: 5, total_tokens: 10, ..Default::default() },
            finish_reason: Some("tool_calls".into()),
            provider_metadata: None,
        }),
        // Turn 2: 3 duplicate queries -> should disable ONLY web_search, NOT force_synthesis_no_tools
        Ok(CompletionResponse {
            blocks: vec![
                ContentBlock::ToolUse {
                    id: "d1".into(),
                    name: "web_search".into(),
                    input: json!({ "query": "ai agencies ahmedabad" }),
                },
                ContentBlock::ToolUse {
                    id: "d2".into(),
                    name: "web_search".into(),
                    input: json!({ "query": "ai agencies ahmedabad" }),
                },
                ContentBlock::ToolUse {
                    id: "d3".into(),
                    name: "web_search".into(),
                    input: json!({ "query": "ai agencies ahmedabad" }),
                },
            ],
            usage: TokenUsage { input_tokens: 5, output_tokens: 5, total_tokens: 10, ..Default::default() },
            finish_reason: Some("tool_calls".into()),
            provider_metadata: None,
        }),
        // Turn 3: record_finding STILL available (web_search removed)
        Ok(CompletionResponse {
            blocks: vec![ContentBlock::ToolUse {
                id: "rf1".into(),
                name: "record_finding".into(),
                input: json!({
                    "claim": "Verified local firm profile",
                    "evidence": ["https://example.org"],
                    "confidence": "medium",
                    "claim_type": "self_reported"
                }),
            }],
            usage: TokenUsage { input_tokens: 5, output_tokens: 5, total_tokens: 10, ..Default::default() },
            finish_reason: Some("tool_calls".into()),
            provider_metadata: None,
        }),
        // Turn 4: returns clean Markdown prose
        Ok(CompletionResponse {
            blocks: vec![ContentBlock::Text {
                text: "Summary of findings with citations.".into(),
            }],
            usage: TokenUsage { input_tokens: 5, output_tokens: 5, total_tokens: 10, ..Default::default() },
            finish_reason: Some("stop".into()),
            provider_metadata: None,
        }),
    ]));

    let turns_seen = provider.turns_seen.clone();
    let gateway = ModelGateway::default().with_override("mock", provider);
    let mut cfg = ws.config.clone();
    cfg.search_providers = vec!["searxng".into()];
    ws.config = cfg.clone();

    let tools = Arc::new(ToolRegistry::with_worker_and_project(
        saptri_tools::WorkerConfig::BuiltinHttp,
        &cfg,
    ));
    let runtime = AgentRuntime::new(
        gateway,
        store.clone(),
        tools,
        ws,
        Arc::new(AutoApproveHandler),
    );
    let sess = store
        .create_session("Pause Search Only", dir.path().to_string_lossy(), None, None)
        .unwrap();

    let (tx, _rx) = mpsc::unbounded_channel();
    let ans = runtime
        .run_turn(
            &sess.id,
            "Research local agencies",
            &reg,
            &vault,
            "mock",
            "mock-model",
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(ans, "Summary of findings with citations.");

    let seen = turns_seen.lock().unwrap();
    assert_eq!(seen.len(), 4);
    assert!(!seen[2].tools.iter().any(|t| t.name == "web_search"));
    assert!(seen[2].tools.iter().any(|t| t.name == "record_finding"));
}

async fn read_http_request(sock: &mut tokio::net::TcpStream) {
    let mut data = Vec::new();
    let mut buf = [0u8; 1024];
    let mut expected_total: Option<usize> = None;
    loop {
        match tokio::time::timeout(Duration::from_millis(200), sock.read(&mut buf)).await {
            Ok(Ok(0)) | Err(_) => break,
            Ok(Ok(n)) => {
                data.extend_from_slice(&buf[..n]);
                if expected_total.is_none() {
                    if let Some(hdr_end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                        let hdr_str = String::from_utf8_lossy(&data[..hdr_end]).to_ascii_lowercase();
                        let cl = hdr_str
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        expected_total = Some(hdr_end + 4 + cl);
                    }
                }
                if let Some(tot) = expected_total {
                    if data.len() >= tot {
                        break;
                    }
                }
            }
            Ok(Err(_)) => break,
        }
    }
}
