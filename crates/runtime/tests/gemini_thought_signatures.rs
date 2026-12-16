use saptri_core::{ApiProtocol, ProviderKind, ResearchWorkspace};
use saptri_providers::{ModelGateway, ProviderRegistry, RetryPolicy};
use saptri_runtime::AgentRuntime;
use saptri_storage::SqliteStore;
use saptri_tools::{AutoApproveHandler, ToolRegistry};
use saptri_vault::CredentialVault;
use secrecy::SecretString;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

async fn read_http_post_json(sock: &mut TcpStream) -> Value {
    let mut data = Vec::new();
    let mut buf = [0u8; 2048];
    let mut expected_total: Option<usize> = None;
    let mut hdr_end_pos: Option<usize> = None;

    loop {
        match tokio::time::timeout(Duration::from_millis(500), sock.read(&mut buf)).await {
            Ok(Ok(0)) | Err(_) => break,
            Ok(Ok(n)) => {
                data.extend_from_slice(&buf[..n]);
                if hdr_end_pos.is_none() {
                    if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                        hdr_end_pos = Some(pos + 4);
                        let hdr_str = String::from_utf8_lossy(&data[..pos]).to_ascii_lowercase();
                        let cl = hdr_str
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        expected_total = Some(pos + 4 + cl);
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

    let body_start = hdr_end_pos.unwrap_or(0);
    serde_json::from_slice(&data[body_start..]).unwrap_or(Value::Null)
}

async fn write_sse_response(sock: &mut TcpStream, events: &[Value]) {
    let mut sse = String::new();
    for ev in events {
        sse.push_str("data: ");
        sse.push_str(&ev.to_string());
        sse.push_str("\n\n");
    }
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        sse.len(),
        sse
    );
    let _ = sock.write_all(resp.as_bytes()).await;
    let _ = sock.shutdown().await;
}

#[tokio::test]
async fn gemini_preserves_thought_signature_and_unknown_fields_through_tool_cycle() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let recorded_requests: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let reqs_clone = Arc::clone(&recorded_requests);

    tokio::spawn(async move {
        // Turn 1: Gemini returns thought + functionCall with thoughtSignature + unknown future field
        if let Ok((mut sock, _)) = listener.accept().await {
            let body = read_http_post_json(&mut sock).await;
            reqs_clone.lock().unwrap().push(body);

            let chunk1 = json!({
                "candidates": [{
                    "content": {
                        "role": "model",
                        "parts": [
                            {
                                "thought": true,
                                "text": "Inspecting README.md first.",
                                "thoughtSignature": "sig_thought_turn1"
                            },
                            {
                                "functionCall": {
                                    "name": "read_workspace_file",
                                    "args": { "path": "README.md" }
                                },
                                "thoughtSignature": "sig_fc_turn1_encrypted",
                                "customFutureField": { "trace": 42 }
                            }
                        ]
                    },
                    "finishReason": "STOP"
                }],
                "usageMetadata": {
                    "promptTokenCount": 50,
                    "candidatesTokenCount": 20,
                    "totalTokenCount": 70
                }
            });
            write_sse_response(&mut sock, &[chunk1]).await;
        }

        // Turn 2: Validate incoming Gemini request strictly enforces thoughtSignature
        if let Ok((mut sock, _)) = listener.accept().await {
            let body = read_http_post_json(&mut sock).await;
            reqs_clone.lock().unwrap().push(body.clone());

            let has_sig = body
                .pointer("/contents/1/parts/1/thoughtSignature")
                .and_then(|v| v.as_str())
                == Some("sig_fc_turn1_encrypted");

            if !has_sig {
                let err_body = json!({
                    "error": {
                        "code": 400,
                        "message": "Function call is missing a thought_signature in functionCall parts.",
                        "status": "INVALID_ARGUMENT"
                    }
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    err_body.len(),
                    err_body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
                return;
            }

            let chunk2 = json!({
                "candidates": [{
                    "content": {
                        "role": "model",
                        "parts": [{ "text": "README says ResearchOS Gemini test." }]
                    },
                    "finishReason": "STOP"
                }],
                "usageMetadata": {
                    "promptTokenCount": 90,
                    "candidatesTokenCount": 12,
                    "totalTokenCount": 102
                }
            });
            write_sse_response(&mut sock, &[chunk2]).await;
        }
    });

    let dir = tempdir().unwrap();
    std::fs::write(dir.path().join("README.md"), "ResearchOS Gemini test.").unwrap();
    let ws = ResearchWorkspace::load(dir.path()).unwrap();
    let store = SqliteStore::open(dir.path().join("state.db")).unwrap();
    let vault = CredentialVault::new(dir.path(), "tester").unwrap();
    vault
        .set_credential("gemini", &SecretString::from("AIza-test-key".to_string()))
        .unwrap();

    let mut reg = ProviderRegistry::load(dir.path()).unwrap();
    reg.add_or_update_provider(
        "gemini",
        ProviderKind::GoogleGemini,
        Some(ApiProtocol::GoogleGemini),
        Some(format!("http://{addr}")),
        None,
        None,
    )
    .unwrap();
    reg.add_manual_model("gemini", "gemini-3-flash-preview", None, None)
        .unwrap();

    let gateway = ModelGateway::new(RetryPolicy {
        max_retries: 0,
        ..RetryPolicy::default()
    });
    let runtime = AgentRuntime::new(
        gateway,
        store.clone(),
        Arc::new(ToolRegistry::with_builtins(None)),
        ws,
        Arc::new(AutoApproveHandler),
    );
    let sess = store
        .create_session("Gemini Signature Test", dir.path().to_string_lossy(), None, None)
        .unwrap();

    let (tx, _rx) = mpsc::unbounded_channel();
    let answer = runtime
        .run_turn(
            &sess.id,
            "Read README.md and tell me what it says.",
            &reg,
            &vault,
            "gemini",
            "gemini-3-flash-preview",
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();

    assert_eq!(answer, "README says ResearchOS Gemini test.");

    let reqs = recorded_requests.lock().unwrap();
    assert_eq!(reqs.len(), 2);

    // Inspect Turn 2 payload sent to Gemini
    let turn2 = &reqs[1];
    assert_eq!(turn2.pointer("/contents/1/role").and_then(|v| v.as_str()), Some("model"));
    assert_eq!(
        turn2
            .pointer("/contents/1/parts/0/thoughtSignature")
            .and_then(|v| v.as_str()),
        Some("sig_thought_turn1")
    );
    assert_eq!(
        turn2
            .pointer("/contents/1/parts/1/thoughtSignature")
            .and_then(|v| v.as_str()),
        Some("sig_fc_turn1_encrypted")
    );
    assert_eq!(
        turn2.pointer("/contents/1/parts/1/customFutureField/trace").and_then(|v| v.as_u64()),
        Some(42)
    );
    assert_eq!(turn2.pointer("/contents/2/role").and_then(|v| v.as_str()), Some("user"));
    assert_eq!(
        turn2
            .pointer("/contents/2/parts/0/functionResponse/name")
            .and_then(|v| v.as_str()),
        Some("read_workspace_file")
    );
    assert_eq!(
        turn2
            .pointer("/contents/2/parts/0/functionResponse/response/result")
            .and_then(|v| v.as_str()),
        Some("ResearchOS Gemini test.")
    );
    // Synthetic internal IDs must NOT leak into Gemini functionResponse
    assert!(turn2
        .pointer("/contents/2/parts/0/functionResponse/id")
        .is_none());

    // Confirm SQLite persisted provider_metadata cleanly across load_messages
    let persisted = store.load_messages(&sess.id).unwrap();
    let assistant_with_fc = &persisted[1];
    assert_eq!(
        assistant_with_fc
            .provider_metadata
            .as_ref()
            .and_then(|m| m.pointer("/gemini/parts/1/thoughtSignature"))
            .and_then(|v| v.as_str()),
        Some("sig_fc_turn1_encrypted")
    );
}

#[tokio::test]
async fn gemini_parallel_function_calls_preserve_ordering_and_signature_placement() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let recorded_requests: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let reqs_clone = Arc::clone(&recorded_requests);

    tokio::spawn(async move {
        // Turn 1: Parallel functionCalls where ONLY the first carries thoughtSignature
        if let Ok((mut sock, _)) = listener.accept().await {
            let body = read_http_post_json(&mut sock).await;
            reqs_clone.lock().unwrap().push(body);

            let chunk = json!({
                "candidates": [{
                    "content": {
                        "role": "model",
                        "parts": [
                            {
                                "functionCall": {
                                    "id": "call_A",
                                    "name": "read_workspace_file",
                                    "args": { "path": "a.txt" }
                                },
                                "thoughtSignature": "sig_parallel_head"
                            },
                            {
                                "functionCall": {
                                    "id": "call_B",
                                    "name": "read_workspace_file",
                                    "args": { "path": "b.txt" }
                                }
                            },
                            {
                                "functionCall": {
                                    "id": "call_C",
                                    "name": "record_finding",
                                    "args": {
                                        "claim": "Both files exist",
                                        "evidence": ["a.txt", "b.txt"],
                                        "confidence": "high"
                                    }
                                }
                            }
                        ]
                    },
                    "finishReason": "STOP"
                }]
            });
            write_sse_response(&mut sock, &[chunk]).await;
        }

        // Turn 2: Continuation
        if let Ok((mut sock, _)) = listener.accept().await {
            let body = read_http_post_json(&mut sock).await;
            reqs_clone.lock().unwrap().push(body);
            let chunk = json!({
                "candidates": [{
                    "content": {
                        "role": "model",
                        "parts": [{ "text": "Combined A and B successfully." }]
                    },
                    "finishReason": "STOP"
                }]
            });
            write_sse_response(&mut sock, &[chunk]).await;
        }
    });

    let dir = tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "Alpha content").unwrap();
    std::fs::write(dir.path().join("b.txt"), "Beta content").unwrap();
    let ws = ResearchWorkspace::load(dir.path()).unwrap();
    let store = SqliteStore::open(dir.path().join("state.db")).unwrap();
    let vault = CredentialVault::new(dir.path(), "tester").unwrap();
    vault
        .set_credential("gemini", &SecretString::from("AIza-test-key".to_string()))
        .unwrap();

    let mut reg = ProviderRegistry::load(dir.path()).unwrap();
    reg.add_or_update_provider(
        "gemini",
        ProviderKind::GoogleGemini,
        Some(ApiProtocol::GoogleGemini),
        Some(format!("http://{addr}")),
        None,
        None,
    )
    .unwrap();
    reg.add_manual_model("gemini", "gemini-4-pro", None, None)
        .unwrap();

    let gateway = ModelGateway::new(RetryPolicy {
        max_retries: 0,
        ..RetryPolicy::default()
    });
    let runtime = AgentRuntime::new(
        gateway,
        store.clone(),
        Arc::new(ToolRegistry::with_builtins(None)),
        ws,
        Arc::new(AutoApproveHandler),
    );
    let sess = store
        .create_session("Gemini Parallel Test", dir.path().to_string_lossy(), None, None)
        .unwrap();

    let (tx, _rx) = mpsc::unbounded_channel();
    let ans = runtime
        .run_turn(
            &sess.id,
            "Read a.txt and b.txt in parallel and record finding.",
            &reg,
            &vault,
            "gemini",
            "gemini-4-pro",
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();

    assert_eq!(ans, "Combined A and B successfully.");

    let reqs = recorded_requests.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    let turn2 = &reqs[1];

    // Verify model parts kept thoughtSignature ONLY on first call, never duplicated
    let model_parts = turn2
        .pointer("/contents/1/parts")
        .and_then(|v| v.as_array())
        .unwrap();
    assert_eq!(model_parts.len(), 3);
    assert_eq!(
        model_parts[0].get("thoughtSignature").and_then(|v| v.as_str()),
        Some("sig_parallel_head")
    );
    assert!(model_parts[1].get("thoughtSignature").is_none());
    assert!(model_parts[2].get("thoughtSignature").is_none());

    // Verify parallel functionResponse parts kept exact ordering & real IDs
    let resp_parts = turn2
        .pointer("/contents/2/parts")
        .and_then(|v| v.as_array())
        .unwrap();
    assert_eq!(resp_parts.len(), 3);
    assert_eq!(
        resp_parts[0].pointer("/functionResponse/id").and_then(|v| v.as_str()),
        Some("call_A")
    );
    assert_eq!(
        resp_parts[0]
            .pointer("/functionResponse/response/result")
            .and_then(|v| v.as_str()),
        Some("Alpha content")
    );
    assert_eq!(
        resp_parts[1].pointer("/functionResponse/id").and_then(|v| v.as_str()),
        Some("call_B")
    );
    assert_eq!(
        resp_parts[1]
            .pointer("/functionResponse/response/result")
            .and_then(|v| v.as_str()),
        Some("Beta content")
    );
    assert_eq!(
        resp_parts[2].pointer("/functionResponse/id").and_then(|v| v.as_str()),
        Some("call_C")
    );
    assert_eq!(
        resp_parts[2].pointer("/functionResponse/name").and_then(|v| v.as_str()),
        Some("record_finding")
    );
}
