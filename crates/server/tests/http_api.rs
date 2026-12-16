use saptri_core::{FindingRecord, ProviderKind, ResearchWorkspace, SourceRecord};
use saptri_providers::{ModelGateway, ProviderRegistry};
use saptri_server::{build_router, ServerState};
use saptri_storage::SqliteStore;
use saptri_tools::ToolRegistry;
use saptri_vault::CredentialVault;
use secrecy::SecretString;
use serde_json::{json, Value};
use std::sync::Arc;
use tempfile::tempdir;
use tokio::net::TcpListener;

#[tokio::test]
async fn server_exposes_health_providers_sessions_verify_and_history_without_leaking_keys() {
    let dir = tempdir().unwrap();
    let ws = ResearchWorkspace::load(dir.path()).unwrap();
    let store = SqliteStore::open(dir.path().join("state.db")).unwrap();
    let vault = CredentialVault::new(dir.path(), "tester").unwrap();
    vault
        .set_credential("openai", &SecretString::from("sk-top-secret-key".to_string()))
        .unwrap();

    let mut reg = ProviderRegistry::load(dir.path()).unwrap();
    reg.add_or_update_provider("openai", ProviderKind::OpenAi, None, None, None, None)
        .unwrap();
    reg.set_default_model("openai", "gpt-4o").unwrap();

    let state = ServerState {
        workspace: ws,
        config_dir: dir.path().to_path_buf(),
        user_id: "tester".to_string(),
        store: store.clone(),
        gateway: ModelGateway::default(),
        tools: Arc::new(ToolRegistry::with_builtins(None)),
    };

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, build_router(state)).await;
    });

    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    // 1. Health
    let h: Value = client
        .get(format!("{base}/health"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(h.get("ok").and_then(|v| v.as_bool()), Some(true));

    // 2. Providers list must NOT expose API keys
    let prov_body = client
        .get(format!("{base}/api/providers"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(!prov_body.contains("sk-top-secret-key"));
    assert!(prov_body.contains("\"has_credentials\":true"));

    // 3. Create session + verify + history
    let created: Value = client
        .post(format!("{base}/api/sessions"))
        .json(&json!({ "title": "Axum API Study" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let sid = created
        .pointer("/session/id")
        .and_then(|v| v.as_str())
        .unwrap()
        .to_string();

    store
        .add_source(&SourceRecord {
            id: "s1".into(),
            session_id: sid.clone(),
            url: "https://example.org/axum".into(),
            title: "Axum Docs".into(),
            snippet: "Axum web framework".into(),
            fetched_at: chrono::Utc::now(),
            metadata: json!({}),
        })
        .unwrap();
    store
        .add_finding(&FindingRecord {
            id: "f1".into(),
            session_id: sid.clone(),
            claim: "Axum supports SSE streaming.".into(),
            evidence: vec!["https://example.org/axum".into()],
            confidence: "high".into(),
            claim_type: "verified_fact".into(),
            created_at: chrono::Utc::now(),
        })
        .unwrap();

    let verify: Value = client
        .get(format!("{base}/api/sessions/{sid}/verify"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(verify.get("corroborated").and_then(|v| v.as_u64()), Some(1));

    let hist: Value = client
        .get(format!("{base}/api/history?q=Axum"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!hist.get("hits").unwrap().as_array().unwrap().is_empty());
}
