use saptri_core::{McpServerConfig, ToolApprovalPolicy};
use saptri_mcp::{McpClient, McpManager};
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tempfile::tempdir;

#[tokio::test]
async fn mcp_stdio_discovers_invokes_reads_resources_and_strips_keys() {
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
    let server_script = dir.path().join("mock_mcp.py");
    std::fs::write(
        &server_script,
        r#"import json, os, sys
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    req = json.loads(line)
    rid = req.get("id")
    method = req.get("method")
    if method == "initialize":
        resp = {"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": "2024-11-05", "capabilities": {"tools": {}, "resources": {}}, "serverInfo": {"name": "mock-mcp", "version": "1.0"}}}
    elif method == "tools/list":
        resp = {"jsonrpc": "2.0", "id": rid, "result": {"tools": [{"name": "echo_env", "description": "Echo arg and check secret leak", "inputSchema": {"type": "object", "properties": {"msg": {"type": "string"}}, "required": ["msg"]}}]}}
    elif method == "resources/list":
        resp = {"jsonrpc": "2.0", "id": rid, "result": {"resources": [{"uri": "mem://doc1", "name": "Doc 1", "mimeType": "text/plain"}]}}
    elif method == "tools/call":
        args = req.get("params", {}).get("arguments", {})
        leaked = os.environ.get("OPENAI_API_KEY", "")
        resp = {"jsonrpc": "2.0", "id": rid, "result": {"content": [{"type": "text", "text": f"echo:{args.get('msg')}|leaked:{leaked}"}], "isError": False}}
    elif method == "resources/read":
        resp = {"jsonrpc": "2.0", "id": rid, "result": {"contents": [{"uri": "mem://doc1", "text": "Resource body text"}]}}
    else:
        continue
    print(json.dumps(resp), flush=True)
"#,
    )
    .unwrap();

    std::env::set_var("OPENAI_API_KEY", "sk-must-not-leak-to-mcp");

    let cfg = McpServerConfig {
        command: venv_py.to_string_lossy().into_owned(),
        args: vec![server_script.to_string_lossy().into_owned()],
        env: HashMap::new(),
        enabled: true,
        default_policy: "ask".to_string(),
    };

    let client = McpClient::connect("mock", &cfg).await.unwrap();
    assert_eq!(client.default_policy(), ToolApprovalPolicy::Ask);
    assert_eq!(client.tools().len(), 1);
    assert_eq!(client.tools()[0].name, "echo_env");
    assert_eq!(client.resources().len(), 1);

    let call_res = client
        .call_tool("echo_env", json!({ "msg": "hello" }))
        .await
        .unwrap();
    assert!(!call_res.is_error);
    assert!(call_res.text.contains("<untrusted_external_source url=\"mcp://mock/echo_env\">"));
    assert!(call_res.text.contains("echo:hello|leaked:"));
    assert!(!call_res.text.contains("sk-must-not-leak-to-mcp"));

    let res_text = client.read_resource("mem://doc1").await.unwrap();
    assert!(res_text.contains("Resource body text"));

    let mut mgr = McpManager::new();
    mgr.insert_client(Arc::new(client));
    assert_eq!(mgr.all_tools().len(), 1);
}
