use saptri_core::{
    wrap_untrusted_source, McpServerConfig, ResearchError, Result, ToolApprovalPolicy,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

const SENSITIVE_ENV_KEYS: &[&str] = &[
    "SAPTRI_MASTER_KEY",
    "RESEARCHOS_MASTER_KEY",
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "GEMINI_API_KEY",
    "OPENROUTER_API_KEY",
    "DEEPSEEK_API_KEY",
    "GROQ_API_KEY",
    "MISTRAL_API_KEY",
    "XAI_API_KEY",
    "NVIDIA_API_KEY",
    "CUSTOM_API_KEY",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpToolDescriptor {
    pub server_name: String,
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpResourceDescriptor {
    pub server_name: String,
    pub uri: String,
    pub name: String,
    pub description: Option<String>,
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone)]
pub struct McpCallResult {
    pub text: String,
    pub is_error: bool,
    pub raw: Value,
}

struct StdioTransport {
    _child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl StdioTransport {
    async fn spawn(server_name: &str, cfg: &McpServerConfig) -> Result<Self> {
        let mut cmd = Command::new(&cfg.command);
        cmd.args(&cfg.args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());

        for key in SENSITIVE_ENV_KEYS {
            cmd.env_remove(key);
        }
        for (k, v) in &cfg.env {
            if !SENSITIVE_ENV_KEYS.contains(&k.as_str()) {
                cmd.env(k, v);
            }
        }

        let mut child = cmd.spawn().map_err(|e| ResearchError::Tool {
            tool: format!("mcp:{server_name}"),
            message: format!("failed to spawn MCP server '{}': {e}", cfg.command),
        })?;

        let stdin = child.stdin.take().ok_or_else(|| ResearchError::Tool {
            tool: format!("mcp:{server_name}"),
            message: "MCP server stdin unavailable".to_string(),
        })?;
        let stdout = child.stdout.take().ok_or_else(|| ResearchError::Tool {
            tool: format!("mcp:{server_name}"),
            message: "MCP server stdout unavailable".to_string(),
        })?;

        Ok(Self {
            _child: child,
            stdin,
            stdout: BufReader::new(stdout),
        })
    }

    async fn send_json(&mut self, msg: &Value) -> Result<()> {
        let mut line = serde_json::to_string(msg)?;
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await?;
        self.stdin.flush().await?;
        Ok(())
    }

    async fn request(&mut self, id: u64, method: &str, params: Value) -> Result<Value> {
        let req = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        self.send_json(&req).await?;

        let deadline = Duration::from_secs(30);
        loop {
            let mut line = String::new();
            let n = tokio::time::timeout(deadline, self.stdout.read_line(&mut line))
                .await
                .map_err(|_| ResearchError::Tool {
                    tool: "mcp".to_string(),
                    message: format!("MCP request '{method}' timed out after 30s"),
                })??;
            if n == 0 {
                return Err(ResearchError::Tool {
                    tool: "mcp".to_string(),
                    message: format!("MCP server closed stdout during '{method}'"),
                });
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let val: Value = match serde_json::from_str(trimmed) {
                Ok(v) => v,
                Err(_) => continue,
            };
            // Skip server-initiated notifications without matching id
            if val.get("id").and_then(|v| v.as_u64()) != Some(id) {
                continue;
            }
            if let Some(err) = val.get("error") {
                let msg = err
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown MCP RPC error");
                return Err(ResearchError::Tool {
                    tool: "mcp".to_string(),
                    message: format!("MCP '{method}' error: {msg}"),
                });
            }
            return Ok(val.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

pub struct McpClient {
    server_name: String,
    default_policy: ToolApprovalPolicy,
    transport: Mutex<StdioTransport>,
    next_id: AtomicU64,
    tools: Vec<McpToolDescriptor>,
    resources: Vec<McpResourceDescriptor>,
}

impl McpClient {
    pub async fn connect(server_name: impl Into<String>, cfg: &McpServerConfig) -> Result<Self> {
        let server_name = server_name.into();
        let default_policy = match cfg.default_policy.trim().to_ascii_lowercase().as_str() {
            "allow" => ToolApprovalPolicy::Allow,
            "deny" => ToolApprovalPolicy::Deny,
            _ => ToolApprovalPolicy::Ask,
        };

        let mut transport = StdioTransport::spawn(&server_name, cfg).await?;
        let _init = transport
            .request(
                1,
                "initialize",
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": {
                        "name": "Saptri",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            )
            .await?;

        transport
            .send_json(&json!({
                "jsonrpc": "2.0",
                "method": "notifications/initialized"
            }))
            .await?;

        let tools_res = transport.request(2, "tools/list", json!({})).await?;
        let tools = tools_res
            .get("tools")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| {
                        let name = t.get("name")?.as_str()?.to_string();
                        let description = t
                            .get("description")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let input_schema = t
                            .get("inputSchema")
                            .cloned()
                            .unwrap_or_else(|| json!({ "type": "object" }));
                        Some(McpToolDescriptor {
                            server_name: server_name.clone(),
                            name,
                            description,
                            input_schema,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        // resources/list is optional on MCP servers
        let resources = match transport.request(3, "resources/list", json!({})).await {
            Ok(res) => res
                .get("resources")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|r| {
                            Some(McpResourceDescriptor {
                                server_name: server_name.clone(),
                                uri: r.get("uri")?.as_str()?.to_string(),
                                name: r
                                    .get("name")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("resource")
                                    .to_string(),
                                description: r
                                    .get("description")
                                    .and_then(|v| v.as_str())
                                    .map(String::from),
                                mime_type: r
                                    .get("mimeType")
                                    .and_then(|v| v.as_str())
                                    .map(String::from),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        };

        Ok(Self {
            server_name,
            default_policy,
            transport: Mutex::new(transport),
            next_id: AtomicU64::new(4),
            tools,
            resources,
        })
    }

    pub fn server_name(&self) -> &str {
        &self.server_name
    }

    pub fn default_policy(&self) -> ToolApprovalPolicy {
        self.default_policy
    }

    pub fn tools(&self) -> &[McpToolDescriptor] {
        &self.tools
    }

    pub fn resources(&self) -> &[McpResourceDescriptor] {
        &self.resources
    }

    pub async fn call_tool(&self, tool_name: &str, arguments: Value) -> Result<McpCallResult> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut guard = self.transport.lock().await;
        let res = guard
            .request(
                id,
                "tools/call",
                json!({
                    "name": tool_name,
                    "arguments": arguments,
                }),
            )
            .await?;

        let is_error = res.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
        let text = extract_mcp_content_text(&res);
        let wrapped = wrap_untrusted_source(&format!("mcp://{}/{}", self.server_name, tool_name), &text);
        Ok(McpCallResult {
            text: wrapped,
            is_error,
            raw: res,
        })
    }

    pub async fn read_resource(&self, uri: &str) -> Result<String> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut guard = self.transport.lock().await;
        let res = guard
            .request(id, "resources/read", json!({ "uri": uri }))
            .await?;
        let text = res
            .get("contents")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|c| {
                        c.get("text")
                            .and_then(|v| v.as_str())
                            .map(String::from)
                            .or_else(|| c.get("blob").and_then(|v| v.as_str()).map(String::from))
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_else(|| res.to_string());
        Ok(wrap_untrusted_source(&format!("mcp://{}/{}", self.server_name, uri), &text))
    }
}

fn extract_mcp_content_text(res: &Value) -> String {
    if let Some(arr) = res.get("content").and_then(|v| v.as_array()) {
        let parts: Vec<String> = arr
            .iter()
            .filter_map(|item| {
                if let Some(t) = item.get("text").and_then(|v| v.as_str()) {
                    return Some(t.to_string());
                }
                if let Some(res_text) = item.pointer("/resource/text").and_then(|v| v.as_str()) {
                    return Some(res_text.to_string());
                }
                Some(item.to_string())
            })
            .collect();
        if !parts.is_empty() {
            return parts.join("\n");
        }
    }
    res.to_string()
}

#[derive(Default)]
pub struct McpManager {
    clients: BTreeMap<String, Arc<McpClient>>,
}

impl McpManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn connect_from_config(
        &mut self,
        configs: &std::collections::HashMap<String, McpServerConfig>,
    ) -> Vec<(String, Result<usize>)> {
        let mut report = Vec::new();
        for (name, cfg) in configs {
            if !cfg.enabled {
                continue;
            }
            match McpClient::connect(name.clone(), cfg).await {
                Ok(client) => {
                    let count = client.tools().len();
                    self.clients.insert(name.clone(), Arc::new(client));
                    report.push((name.clone(), Ok(count)));
                }
                Err(e) => {
                    report.push((name.clone(), Err(e)));
                }
            }
        }
        report
    }

    pub fn insert_client(&mut self, client: Arc<McpClient>) {
        self.clients.insert(client.server_name().to_string(), client);
    }

    pub fn disconnect(&mut self, name: &str) -> bool {
        self.clients.remove(name).is_some()
    }

    pub fn get(&self, name: &str) -> Option<Arc<McpClient>> {
        self.clients.get(name).cloned()
    }

    pub fn clients(&self) -> Vec<Arc<McpClient>> {
        self.clients.values().cloned().collect()
    }

    pub fn all_tools(&self) -> Vec<(Arc<McpClient>, McpToolDescriptor)> {
        let mut out = Vec::new();
        for c in self.clients.values() {
            for t in c.tools() {
                out.push((Arc::clone(c), t.clone()));
            }
        }
        out
    }

    pub fn all_resources(&self) -> Vec<McpResourceDescriptor> {
        let mut out = Vec::new();
        for c in self.clients.values() {
            out.extend(c.resources().iter().cloned());
        }
        out
    }
}
