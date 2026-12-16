use saptri_core::{
    CheckpointRecord, ContentBlock, FindingRecord, Message, ResearchWorkspace, Role, SessionStatus,
    SourceRecord, ToolApprovalPolicy,
};
use saptri_mcp::{McpClient, McpManager};
use saptri_providers::ModelGateway;
use saptri_runtime::AgentRuntime;
use saptri_storage::SqliteStore;
use saptri_tools::{AutoApproveHandler, ToolRegistry};
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tempfile::tempdir;

#[tokio::test]
async fn recovers_dangling_tool_calls_from_interrupted_session() {
    let dir = tempdir().unwrap();
    let ws = ResearchWorkspace::load(dir.path()).unwrap();
    let store = SqliteStore::open(dir.path().join("state.db")).unwrap();

    let sess = store
        .create_session(
            "Interrupted Session",
            dir.path().to_string_lossy(),
            Some("openai".into()),
            Some("gpt-4o".into()),
        )
        .unwrap();

    store
        .append_message(&sess.id, &Message::text(Role::User, "Run two tools"))
        .unwrap();
    store
        .append_message(
            &sess.id,
            &Message {
                id: "m_ast".into(),
                role: Role::Assistant,
                blocks: vec![
                    ContentBlock::ToolUse {
                        id: "tc_1".into(),
                        name: "web_search".into(),
                        input: json!({ "query": "rust" }),
                    },
                    ContentBlock::ToolUse {
                        id: "tc_2".into(),
                        name: "read_workspace_file".into(),
                        input: json!({ "path": "Cargo.toml" }),
                    },
                ],
                provider_id: Some("openai".into()),
                model_id: Some("gpt-4o".into()),
                usage: None,
                provider_metadata: None,
                created_at: chrono::Utc::now(),
            },
        )
        .unwrap();

    store
        .save_checkpoint(&CheckpointRecord {
            id: "cp_1".into(),
            session_id: sess.id.clone(),
            turn: 1,
            phase: "post_model".to_string(),
            state: json!({ "provider_id": "openai", "model_id": "gpt-4o" }),
            created_at: chrono::Utc::now(),
        })
        .unwrap();
    store
        .update_session_status(&sess.id, SessionStatus::Failed)
        .unwrap();

    let runtime = AgentRuntime::new(
        ModelGateway::default(),
        store.clone(),
        Arc::new(ToolRegistry::with_builtins(None)),
        ws,
        Arc::new(AutoApproveHandler),
    );

    let summary = runtime.recover_session(&sess.id).unwrap();
    assert_eq!(summary.last_checkpoint_turn, Some(1));
    assert_eq!(summary.last_checkpoint_phase.as_deref(), Some("post_model"));
    assert_eq!(summary.repaired_dangling_tools, 2);

    let loaded_sess = store.get_session(&sess.id).unwrap();
    assert_eq!(loaded_sess.status, SessionStatus::Active);

    let msgs = store.load_messages(&sess.id).unwrap();
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[2].role, Role::Tool);
    assert_eq!(msgs[2].blocks.len(), 2);
}

#[tokio::test]
async fn verifies_findings_generates_structured_report_and_searches_history() {
    let dir = tempdir().unwrap();
    std::fs::write(dir.path().join("notes.md"), "local evidence").unwrap();
    let ws = ResearchWorkspace::load(dir.path()).unwrap();
    let store = SqliteStore::open(dir.path().join("state.db")).unwrap();

    let sess = store
        .create_session(
            "Tokio Async Runtime Study",
            dir.path().to_string_lossy(),
            Some("openai".into()),
            Some("gpt-4o".into()),
        )
        .unwrap();

    store
        .add_source(&SourceRecord {
            id: "src_1".into(),
            session_id: sess.id.clone(),
            url: "https://tokio.rs".into(),
            title: "Tokio Official".into(),
            snippet: "Tokio is an event-driven non-blocking I/O platform for Rust.".into(),
            fetched_at: chrono::Utc::now(),
            metadata: json!({}),
        })
        .unwrap();

    store
        .add_finding(&FindingRecord {
            id: "f1".into(),
            session_id: sess.id.clone(),
            claim: "Tokio provides non-blocking I/O for Rust.".into(),
            evidence: vec!["https://tokio.rs".into()],
            confidence: "high".into(),
            claim_type: "verified_fact".into(),
            created_at: chrono::Utc::now(),
        })
        .unwrap();
    store
        .add_finding(&FindingRecord {
            id: "f2".into(),
            session_id: sess.id.clone(),
            claim: "Claim with unrecorded external cite.".into(),
            evidence: vec!["https://unrecorded.example".into()],
            confidence: "medium".into(),
            claim_type: "third_party_estimate".into(),
            created_at: chrono::Utc::now(),
        })
        .unwrap();
    store
        .add_finding(&FindingRecord {
            id: "f3".into(),
            session_id: sess.id.clone(),
            claim: "Claim without any citations.".into(),
            evidence: vec![],
            confidence: "low".into(),
            claim_type: "unverified_hypothesis".into(),
            created_at: chrono::Utc::now(),
        })
        .unwrap();

    let runtime = AgentRuntime::new(
        ModelGateway::default(),
        store.clone(),
        Arc::new(ToolRegistry::with_builtins(None)),
        ws,
        Arc::new(AutoApproveHandler),
    );

    let report = runtime.verify_session_findings(&sess.id).unwrap();
    assert_eq!(report.total_findings, 3);
    assert_eq!(report.corroborated, 1);
    assert_eq!(report.weak_citation, 1);
    assert_eq!(report.unverified, 1);

    let out_path = runtime
        .generate_structured_report(&sess.id, false, Some("tokio_exec.md"))
        .unwrap();
    let md = std::fs::read_to_string(&out_path).unwrap();
    assert!(md.contains("1/3 corroborated, 1 weak, 1 unverified"));
    assert!(md.contains("[1] [Tokio Official](https://tokio.rs)"));
    assert!(!md.contains("## Transcript"));

    let hits = store.search_history("Tokio", 10).unwrap();
    assert!(hits.len() >= 3); // session + source + finding
}

#[tokio::test]
async fn registers_mcp_tools_with_explicit_permission_policy() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let venv_py = repo_root.join(".venv").join("Scripts").join("python.exe");
    if !venv_py.exists() {
        return;
    }

    let dir = tempdir().unwrap();
    let server_script = dir.path().join("tool_mcp.py");
    std::fs::write(
        &server_script,
        r#"import json, sys
for line in sys.stdin:
    line = line.strip()
    if not line: continue
    req = json.loads(line)
    rid, m = req.get("id"), req.get("method")
    if m == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":rid,"result":{"protocolVersion":"2024-11-05","capabilities":{},"serverInfo":{"name":"t","version":"1"}}}), flush=True)
    elif m == "tools/list":
        print(json.dumps({"jsonrpc":"2.0","id":rid,"result":{"tools":[{"name":"ping","description":"Ping","inputSchema":{"type":"object"}}]}}), flush=True)
    elif m == "resources/list":
        print(json.dumps({"jsonrpc":"2.0","id":rid,"result":{"resources":[]}}), flush=True)
"#,
    )
    .unwrap();

    let cfg = saptri_core::McpServerConfig {
        command: venv_py.to_string_lossy().into_owned(),
        args: vec![server_script.to_string_lossy().into_owned()],
        env: HashMap::new(),
        enabled: true,
        default_policy: "ask".to_string(),
    };
    let client = McpClient::connect("srv", &cfg).await.unwrap();
    let mut mgr = McpManager::new();
    mgr.insert_client(Arc::new(client));

    let mut reg = ToolRegistry::with_builtins(None);
    reg.register_mcp_manager(&mgr, &HashMap::new());
    let tool = reg.get("mcp__srv__ping").unwrap();
    assert!(tool.is_sensitive());
    assert_eq!(reg.policy_for("mcp__srv__ping"), ToolApprovalPolicy::Ask);
}
