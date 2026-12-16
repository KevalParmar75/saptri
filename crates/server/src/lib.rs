use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{
        sse::{Event, KeepAlive, Sse},
        Html, IntoResponse, Json,
    },
    routing::{get, post},
    Router,
};
use futures::stream::Stream;
use saptri_core::{ResearchWorkspace, Result};
use saptri_providers::{ModelGateway, ProviderRegistry};
use saptri_runtime::{AgentRuntime, RuntimeEvent};
use saptri_storage::SqliteStore;
use saptri_tools::{AutoApproveHandler, ToolRegistry, WorkerConfig};
use saptri_vault::{CredentialSource, CredentialVault};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tower_http::cors::{Any, CorsLayer};

#[derive(Clone)]
pub struct ServerState {
    pub workspace: ResearchWorkspace,
    pub config_dir: std::path::PathBuf,
    pub user_id: String,
    pub store: SqliteStore,
    pub gateway: ModelGateway,
    pub tools: Arc<ToolRegistry>,
}

#[derive(Deserialize)]
pub struct CreateSessionReq {
    pub title: Option<String>,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
}

#[derive(Deserialize)]
pub struct ChatReq {
    pub prompt: String,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    #[serde(default)]
    pub research_mode: bool,
}

#[derive(Deserialize)]
pub struct HistoryQuery {
    #[serde(default)]
    pub q: String,
}

#[derive(Serialize)]
struct ProviderSummary {
    id: String,
    display_name: String,
    protocol: String,
    base_url: String,
    default_model: Option<String>,
    has_credentials: bool,
}

pub fn build_router(state: ServerState) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        .route("/", get(index_html))
        .route("/health", get(health))
        .route("/api/providers", get(list_providers))
        .route("/api/sessions", get(list_sessions).post(create_session))
        .route("/api/sessions/:id", get(get_session_detail))
        .route("/api/sessions/:id/verify", get(verify_session))
        .route("/api/sessions/:id/chat", post(chat_sse))
        .route("/api/history", get(search_history))
        .layer(cors)
        .with_state(state)
}

pub async fn serve(state: ServerState, addr: SocketAddr) -> Result<()> {
    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("Saptri HTTP/SSE server listening on http://{addr}");
    axum::serve(listener, app).await?;
    Ok(())
}

pub fn build_default_state(
    workspace: ResearchWorkspace,
    config_dir: std::path::PathBuf,
    user_id: String,
    store: SqliteStore,
    gateway: ModelGateway,
) -> ServerState {
    let worker_cfg = WorkerConfig::discover(
        &workspace.root,
        workspace.config.crawl_worker_command.as_deref(),
    );
    let tools = Arc::new(ToolRegistry::with_worker_and_project(
        worker_cfg,
        &workspace.config,
    ));
    ServerState {
        workspace,
        config_dir,
        user_id,
        store,
        gateway,
        tools,
    }
}

async fn health() -> Json<Value> {
    Json(json!({
        "ok": true,
        "service": "saptri-server",
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

async fn list_providers(State(st): State<ServerState>) -> impl IntoResponse {
    let Ok(registry) = ProviderRegistry::load(&st.config_dir) else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": "failed to load provider registry" })),
        )
            .into_response();
    };
    let Ok(vault) = CredentialVault::new(&st.config_dir, &st.user_id) else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": "failed to open credential vault" })),
        )
            .into_response();
    };

    let mut out = Vec::new();
    for p in registry.list_providers() {
        let has_creds = !p.requires_api_key
            || matches!(
                vault.resolve_credential(&p.id, p.env_var_name.as_deref()),
                Ok(Some((_, CredentialSource::EncryptedVault | CredentialSource::EnvironmentVariable(_))))
            );
        out.push(ProviderSummary {
            id: p.id.clone(),
            display_name: p.display_name.clone(),
            protocol: format!("{:?}", p.protocol),
            base_url: p.base_url.clone(),
            default_model: p.default_model.clone(),
            has_credentials: has_creds,
        });
    }
    Json(json!({ "providers": out })).into_response()
}

async fn list_sessions(State(st): State<ServerState>) -> impl IntoResponse {
    match st.store.list_sessions(50) {
        Ok(sessions) => Json(json!({ "sessions": sessions })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn create_session(
    State(st): State<ServerState>,
    Json(req): Json<CreateSessionReq>,
) -> impl IntoResponse {
    let title = req
        .title
        .unwrap_or_else(|| "Web Research Session".to_string());
    match st.store.create_session(
        title,
        st.workspace.root.to_string_lossy(),
        req.provider_id,
        req.model_id,
    ) {
        Ok(sess) => (StatusCode::CREATED, Json(json!({ "session": sess }))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn get_session_detail(
    State(st): State<ServerState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let sess = match st.store.get_session(&id) {
        Ok(s) => s,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "session not found" })),
            )
                .into_response()
        }
    };
    let messages = st.store.load_messages(&sess.id).unwrap_or_default();
    let sources = st.store.list_sources(&sess.id).unwrap_or_default();
    let findings = st.store.list_findings(&sess.id).unwrap_or_default();
    let plan = st.store.load_plan(&sess.id).unwrap_or(None);
    let usage = st.store.session_token_totals(&sess.id).unwrap_or_default();
    Json(json!({
        "session": sess,
        "messages": messages,
        "sources": sources,
        "findings": findings,
        "plan": plan,
        "usage": usage,
    }))
    .into_response()
}

async fn verify_session(
    State(st): State<ServerState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let runtime = AgentRuntime::new(
        st.gateway.clone(),
        st.store.clone(),
        Arc::clone(&st.tools),
        st.workspace.clone(),
        Arc::new(AutoApproveHandler),
    );
    match runtime.verify_session_findings(&id) {
        Ok(rep) => Json(json!({
            "total": rep.total_findings,
            "corroborated": rep.corroborated,
            "weak_citation": rep.weak_citation,
            "unverified": rep.unverified,
            "items": rep.items.into_iter().map(|i| json!({
                "claim": i.claim,
                "confidence": i.confidence,
                "status": i.status,
                "matched_sources": i.matched_sources,
                "note": i.note,
            })).collect::<Vec<_>>()
        }))
        .into_response(),
        Err(e) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn search_history(
    State(st): State<ServerState>,
    Query(q): Query<HistoryQuery>,
) -> impl IntoResponse {
    match st.store.search_history(&q.q, 30) {
        Ok(hits) => Json(json!({ "hits": hits })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn chat_sse(
    State(st): State<ServerState>,
    Path(id): Path<String>,
    Json(req): Json<ChatReq>,
) -> std::result::Result<Sse<impl Stream<Item = std::result::Result<Event, Infallible>>>, (StatusCode, Json<Value>)> {
    let session = st.store.get_session(&id).map_err(|e| {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": e.to_string() })),
        )
    })?;

    let registry = ProviderRegistry::load(&st.config_dir).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
    })?;
    let vault = CredentialVault::new(&st.config_dir, &st.user_id).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
    })?;

    let provider_id = req
        .provider_id
        .or(session.provider_id)
        .or_else(|| registry.default_provider_id().map(String::from))
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "no provider configured" })),
            )
        })?;
    let model_id = req
        .model_id
        .or(session.model_id)
        .or_else(|| {
            registry
                .get_provider(&provider_id)
                .and_then(|p| p.default_model.clone())
        })
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "no model configured" })),
            )
        })?;

    let runtime = Arc::new(AgentRuntime::new(
        st.gateway.clone(),
        st.store.clone(),
        Arc::clone(&st.tools),
        st.workspace.clone(),
        Arc::new(AutoApproveHandler),
    ));

    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<RuntimeEvent>();
    let (out_tx, out_rx) = mpsc::channel::<std::result::Result<Event, Infallible>>(128);
    let sid = session.id.clone();

    tokio::spawn(async move {
        let cancel = CancellationToken::new();
        let rt_clone = Arc::clone(&runtime);
        let prompt = req.prompt;
        let run_handle = tokio::spawn(async move {
            if req.research_mode {
                rt_clone
                    .run_research(
                        &sid,
                        &prompt,
                        &registry,
                        &vault,
                        &provider_id,
                        &model_id,
                        ev_tx,
                        cancel,
                    )
                    .await
            } else {
                rt_clone
                    .run_turn(
                        &sid,
                        &prompt,
                        &registry,
                        &vault,
                        &provider_id,
                        &model_id,
                        ev_tx,
                        cancel,
                    )
                    .await
            }
        });

        while let Some(ev) = ev_rx.recv().await {
            let (ev_name, payload) = match ev {
                RuntimeEvent::TurnStarted {
                    turn,
                    provider_id,
                    model_id,
                } => (
                    "turn_started",
                    json!({ "turn": turn, "provider_id": provider_id, "model_id": model_id }),
                ),
                RuntimeEvent::TextDelta(t) => ("text_delta", json!({ "text": t })),
                RuntimeEvent::ReasoningDelta(r) => ("reasoning_delta", json!({ "text": r })),
                RuntimeEvent::ToolCallRequested { id, name, input } => (
                    "tool_call",
                    json!({ "id": id, "name": name, "input": input }),
                ),
                RuntimeEvent::ToolExecutionFinished {
                    id,
                    name,
                    is_error,
                    preview,
                } => (
                    "tool_result",
                    json!({ "id": id, "name": name, "is_error": is_error, "preview": preview }),
                ),
                RuntimeEvent::ToolObserved { call_id, record } => (
                    "tool_observed",
                    json!({ "call_id": call_id, "record": record }),
                ),
                RuntimeEvent::SourcesUpdated(count) => (
                    "sources_updated",
                    json!({ "count": count }),
                ),
                RuntimeEvent::PlanUpdated(plan) => ("plan_updated", json!(plan)),
                RuntimeEvent::Usage(u) => ("usage", json!(u)),
                RuntimeEvent::Warning(w) => ("warning", json!({ "message": w })),
                RuntimeEvent::Completed { turns, final_text } => (
                    "completed",
                    json!({ "turns": turns, "final_text": final_text }),
                ),
                RuntimeEvent::Cancelled => ("cancelled", json!({})),
            };
            let _ = out_tx
                .send(Ok(Event::default().event(ev_name).data(payload.to_string())))
                .await;
        }

        if let Ok(Err(e)) = run_handle.await {
            let _ = out_tx
                .send(Ok(Event::default()
                    .event("error")
                    .data(json!({ "error": e.to_string() }).to_string())))
                .await;
        }
    });

    let stream = futures::stream::unfold(out_rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });

    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

async fn index_html() -> Html<&'static str> {
    Html(DASHBOARD_HTML)
}

const DASHBOARD_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<title>Saptri Dashboard</title>
<style>
  body { font-family: system-ui, -apple-system, sans-serif; margin: 0; background: #0f172a; color: #e2e8f0; display: grid; grid-template-columns: 280px 1fr; height: 100vh; }
  aside { background: #1e293b; padding: 16px; border-right: 1px solid #334155; overflow-y: auto; }
  main { display: flex; flex-direction: column; padding: 20px; overflow: hidden; }
  h1, h2 { margin: 0 0 12px; font-size: 16px; color: #38bdf8; }
  .item { padding: 8px 10px; border-radius: 6px; cursor: pointer; margin-bottom: 6px; background: #0f172a; font-size: 13px; }
  .item:hover { background: #334155; }
  #log { flex: 1; overflow-y: auto; background: #020617; padding: 14px; border-radius: 8px; border: 1px solid #334155; white-space: pre-wrap; font-family: ui-monospace, monospace; font-size: 13px; }
  form { display: flex; gap: 8px; margin-top: 12px; }
  input, select, button { padding: 10px; border-radius: 6px; border: 1px solid #334155; background: #1e293b; color: #f8fafc; }
  input { flex: 1; }
  button { background: #0284c7; border-color: #0284c7; cursor: pointer; font-weight: 600; }
</style>
</head>
<body>
<aside>
  <h1>Saptri</h1>
  <button onclick="newSession()" style="width:100%;margin-bottom:12px;">+ New Session</button>
  <h2>Providers</h2>
  <div id="providers"></div>
  <h2 style="margin-top:16px;">Sessions</h2>
  <div id="sessions"></div>
</aside>
<main>
  <h1 id="title">Select or create a session</h1>
  <div id="log"></div>
  <form onsubmit="sendPrompt(event)">
    <input id="prompt" placeholder="Ask a research question..." />
    <label style="display:flex;align-items:center;gap:4px;font-size:13px;"><input type="checkbox" id="rmode"/> /research</label>
    <button type="submit">Send</button>
  </form>
</main>
<script>
let currentSession = null;
async function refresh() {
  const p = await (await fetch('/api/providers')).json();
  document.getElementById('providers').innerHTML = (p.providers||[]).map(x => `<div class="item"><b>${x.id}</b> (${x.default_model||'-'})<br><small>${x.has_credentials?'ready':'missing key'}</small></div>`).join('');
  const s = await (await fetch('/api/sessions')).json();
  document.getElementById('sessions').innerHTML = (s.sessions||[]).map(x => `<div class="item" onclick="loadSession('${x.id}')"><b>${x.title}</b><br><small>${x.id.slice(0,8)} • ${x.status}</small></div>`).join('');
}
async function newSession() {
  const r = await (await fetch('/api/sessions', {method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({})})).json();
  currentSession = r.session.id;
  await refresh();
  await loadSession(currentSession);
}
async function loadSession(id) {
  currentSession = id;
  const d = await (await fetch(`/api/sessions/${id}`)).json();
  document.getElementById('title').textContent = `${d.session.title} (${d.session.id.slice(0,8)})`;
  const log = document.getElementById('log');
  log.textContent = (d.messages||[]).map(m => `[${m.role}] ${(m.blocks||[]).map(b => b.text || b.content || b.name || '').join(' ')}`).join('\n\n');
}
async function sendPrompt(e) {
  e.preventDefault();
  if (!currentSession) await newSession();
  const prompt = document.getElementById('prompt').value;
  const research_mode = document.getElementById('rmode').checked;
  document.getElementById('prompt').value = '';
  const log = document.getElementById('log');
  log.textContent += `\n\n[user] ${prompt}\n\n[assistant] `;
  const res = await fetch(`/api/sessions/${currentSession}/chat`, {
    method: 'POST', headers: {'Content-Type':'application/json'},
    body: JSON.stringify({ prompt, research_mode })
  });
  const reader = res.body.getReader();
  const dec = new TextDecoder();
  while (true) {
    const {value, done} = await reader.read();
    if (done) break;
    for (const line of dec.decode(value).split('\n')) {
      if (line.startsWith('data:')) {
        try {
          const obj = JSON.parse(line.slice(5));
          if (obj.text) log.textContent += obj.text;
          else if (obj.name) log.textContent += `\n[tool:${obj.name}] `;
        } catch {}
      }
    }
  }
  await refresh();
}
refresh();
</script>
</body>
</html>"#;
