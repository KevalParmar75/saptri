mod connect;
mod ui;

use anyhow::Result;
use async_trait::async_trait;
use clap::{Parser, Subcommand};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use saptri_core::{
    McpServerConfig, ProviderKind, ResearchError, ResearchWorkspace, Session, ToolApprovalPolicy,
};
use saptri_mcp::{McpClient, McpManager};
use saptri_providers::{ModelGateway, ProviderRegistry, RetryPolicy};
use saptri_runtime::{AgentRuntime, RuntimeEvent};
use saptri_storage::SqliteStore;
use saptri_tools::{
    discover_obscura_binary, ApprovalDecision, ApprovalHandler, ApprovalRequest, ToolRegistry,
    WorkerConfig,
};
use saptri_vault::{CredentialSource, CredentialVault};
use rustyline::error::ReadlineError;
use rustyline::DefaultEditor;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Parser)]
#[command(name = "saptri", version, about = "Saptri — Rust-first, BYOK autonomous research runtime")]
struct Cli {
    /// Research project directory (defaults to current directory)
    #[arg(long, short = 'w')]
    workspace: Option<PathBuf>,

    /// Credential isolation user profile
    #[arg(long, default_value = "default")]
    user: String,

    /// Resume an existing session ID or prefix
    #[arg(long, short = 'r')]
    resume: Option<String>,

    /// Disable the full-screen TUI and use the plain sequential console REPL
    #[arg(long)]
    plain: bool,

    #[command(subcommand)]
    command: Option<TopCommand>,
}

#[derive(Subcommand)]
enum TopCommand {
    /// Configure a BYOK model provider interactively
    Connect {
        #[arg(long)]
        provider: Option<String>,
    },
    /// List persisted research sessions
    Sessions,
    /// Run a single non-interactive prompt and exit
    Ask {
        prompt: String,
    },
    /// Start the optional local HTTP/SSE API and dashboard server
    Serve {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 8484)]
        port: u16,
    },
    /// Verify installation, Obscura browser runtime, config vault, and workspace health
    Doctor,
}

struct InteractiveApprovalHandler;

#[async_trait]
impl ApprovalHandler for InteractiveApprovalHandler {
    async fn request_approval(&self, req: &ApprovalRequest) -> ApprovalDecision {
        // Yield briefly so the background event printer flushes `[tool -> ...]` before the prompt.
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        let args_str =
            serde_json::to_string_pretty(&req.args).unwrap_or_else(|_| req.args.to_string());
        let name = req.tool_name.clone();
        let reason = req.reason.clone();
        let sensitive = req.sensitive;

        tokio::task::spawn_blocking(move || {
            println!("\n[Approval Required] Tool `{name}` ({reason})\n{args_str}");
            if sensitive {
                print!("Approve once? [y/N]: ");
            } else {
                print!("Approve execution? [y=once / a=always this session / N=deny]: ");
            }
            let _ = io::stdout().flush();

            let raw = if io::stdin().is_terminal() {
                read_tty_line_clean().unwrap_or_default()
            } else {
                let mut buf = String::new();
                let _ = io::stdin().read_line(&mut buf);
                buf
            };
            parse_approval_input(&raw, sensitive)
        })
        .await
        .unwrap_or(ApprovalDecision::DenyOnce)
    }
}

fn read_tty_line_clean() -> Result<String> {
    if enable_raw_mode().is_err() {
        let mut buf = String::new();
        io::stdin().read_line(&mut buf)?;
        return Ok(buf);
    }
    // Drain any buffered key-release events from earlier input
    while event::poll(std::time::Duration::from_millis(10)).unwrap_or(false) {
        let _ = event::read();
    }
    let mut buf = String::new();
    let res = loop {
        match event::read() {
            Ok(Event::Key(KeyEvent { code, kind, .. })) => {
                if kind != KeyEventKind::Press {
                    continue;
                }
                match code {
                    KeyCode::Enter => {
                        println!();
                        break Ok(buf);
                    }
                    KeyCode::Backspace => {
                        if buf.pop().is_some() {
                            print!("\x08 \x08");
                            let _ = io::stdout().flush();
                        }
                    }
                    KeyCode::Esc => {
                        println!();
                        break Ok("n".to_string());
                    }
                    KeyCode::Char(c) => {
                        buf.push(c);
                        print!("{c}");
                        let _ = io::stdout().flush();
                    }
                    _ => {}
                }
            }
            Ok(_) => {}
            Err(e) => break Err(anyhow::anyhow!(e)),
        }
    };
    let _ = disable_raw_mode();
    res
}

fn parse_approval_input(raw: &str, sensitive: bool) -> ApprovalDecision {
    match raw.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" | "once" => ApprovalDecision::ApproveOnce,
        "a" | "always" | "session" if !sensitive => ApprovalDecision::ApproveForSession,
        "a" | "always" | "session" => ApprovalDecision::ApproveOnce,
        _ => ApprovalDecision::DenyOnce,
    }
}

pub(crate) struct AppState {
    pub workspace: ResearchWorkspace,
    pub registry: ProviderRegistry,
    pub vault: CredentialVault,
    pub store: SqliteStore,
    pub gateway: ModelGateway,
    pub tools: Arc<ToolRegistry>,
    pub mcp: McpManager,
    pub active_session: Session,
    pub active_provider: Option<String>,
    pub active_model: Option<String>,
}

impl AppState {
    pub(crate) fn build_runtime(&self) -> AgentRuntime {
        AgentRuntime::new(
            self.gateway.clone(),
            self.store.clone(),
            Arc::clone(&self.tools),
            self.workspace.clone(),
            Arc::new(InteractiveApprovalHandler),
        )
    }

    fn reload_tools(&mut self) {
        let worker_cfg = WorkerConfig::discover(
            &self.workspace.root,
            self.workspace.config.crawl_worker_command.as_deref(),
        );
        let mut reg = ToolRegistry::with_worker_and_project(worker_cfg, &self.workspace.config);
        reg.register_mcp_manager(&self.mcp, &self.workspace.config.tool_policies);
        self.tools = Arc::new(reg);
    }
}

fn copy_dir_if_dest_missing(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    if !src.is_dir() || dst.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &dst_path)?;
        } else if ty.is_file() {
            let _ = std::fs::copy(entry.path(), dst_path)?;
        }
    }
    Ok(())
}

fn copy_dir_recursive(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &dst_path)?;
        } else if ty.is_file() && !dst_path.exists() {
            let _ = std::fs::copy(entry.path(), dst_path)?;
        }
    }
    Ok(())
}

fn config_base_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("SAPTRI_HOME").or_else(|_| std::env::var("RESEARCHOS_HOME")) {
        return PathBuf::from(dir);
    }
    if let Some(proj) = directories::ProjectDirs::from("io", "saptri", "Saptri") {
        let saptri_dir = proj.config_dir().to_path_buf();
        if !saptri_dir.exists() {
            if let Some(legacy) = directories::ProjectDirs::from("io", "researchos", "ResearchOS") {
                let _ = copy_dir_if_dest_missing(legacy.config_dir(), &saptri_dir);
            }
        }
        return saptri_dir;
    }
    PathBuf::from(".saptri")
}

fn dir_on_path(target_dir: &std::path::Path) -> bool {
    let normalize = |p: &std::path::Path| -> String {
        let resolved = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let s = resolved.to_string_lossy().into_owned();
        let trimmed = s.trim_end_matches(['\\', '/']);
        if cfg!(windows) {
            trimmed
                .trim_start_matches(r"\\?\")
                .to_ascii_lowercase()
        } else {
            trimmed.to_string()
        }
    };
    let target = normalize(target_dir);
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|p| normalize(&p) == target))
        .unwrap_or(false)
}

fn run_doctor(workspace_dir: &std::path::Path, user_id: &str) -> Result<()> {
    let exe = std::env::current_exe().ok();
    let cfg_dir = config_base_dir();
    let workspace = ResearchWorkspace::load(workspace_dir)?;
    let registry = ProviderRegistry::load(&cfg_dir)?;
    let vault = CredentialVault::new(&cfg_dir, user_id)?;
    let worker_cfg = WorkerConfig::discover(
        &workspace.root,
        workspace.config.crawl_worker_command.as_deref(),
    );

    println!("Saptri v{}", env!("CARGO_PKG_VERSION"));
    println!("------------------------------------------------------------");
    match exe.as_ref() {
        Some(path) => {
            println!("Binary        : {}", path.display());
            if let Some(parent) = path.parent() {
                let on_path = if dir_on_path(parent) { "yes" } else { "no" };
                println!("Install on PATH: {on_path} ({})", parent.display());
            }
        }
        None => println!("Binary        : unavailable"),
    }

    match discover_obscura_binary() {
        Some(obs_path) => {
            let ver = match std::process::Command::new(&obs_path)
                .arg("--version")
                .output()
            {
                Ok(out) if out.status.success() => {
                    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if s.is_empty() {
                        "ok".to_string()
                    } else {
                        s
                    }
                }
                Ok(out) => format!("failed (exit {})", out.status),
                Err(e) => format!("failed to launch ({e})"),
            };
            println!("Obscura       : {} ({ver})", obs_path.display());
        }
        None => {
            println!("Obscura       : NOT FOUND (JS/anti-bot escalation unavailable)");
            println!("                Run installer or set OBSCURA_BIN to bundle Obscura.");
        }
    }

    println!("Crawler       : {}", worker_cfg.label());
    println!(
        "Search        : {}",
        if workspace.config.search_providers.is_empty() {
            "none".to_string()
        } else {
            workspace.config.search_providers.join(", ")
        }
    );
    println!("Config / Vault: {} (profile: {user_id})", cfg_dir.display());
    let cfg_file_present =
        workspace.root.join("saptri.toml").exists() || workspace.root.join("researchos.toml").exists();
    println!(
        "Workspace     : {} (saptri.toml={}, RESEARCH.md={})",
        workspace.root.display(),
        if cfg_file_present { "yes" } else { "no" },
        if workspace.instructions.is_some() {
            "yes"
        } else {
            "no"
        }
    );

    let providers = registry.list_providers();
    let default_pid = registry.default_provider_id().unwrap_or("-");
    println!("Providers     : {} configured (default: {default_pid})", providers.len());
    for p in providers {
        let cred_status = if !p.requires_api_key {
            "not required"
        } else {
            match vault.resolve_credential(&p.id, p.env_var_name.as_deref()) {
                Ok(Some((_, CredentialSource::EncryptedVault))) => "vault (encrypted)",
                Ok(Some((_, CredentialSource::EnvironmentVariable(_)))) => "env var",
                Ok(None) => "missing key",
                Err(_) => "vault error",
            }
        };
        let model = p.default_model.as_deref().unwrap_or("none");
        let star = if p.id == default_pid { "*" } else { " " };
        println!("  {star} {:<16} model={:<34} key={cred_status}", p.id, model);
    }

    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    let cli = Cli::parse();
    let workspace_dir = cli
        .workspace
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    if matches!(cli.command, Some(TopCommand::Doctor)) {
        return run_doctor(&workspace_dir, &cli.user);
    }
    let workspace = ResearchWorkspace::load(&workspace_dir)?;
    let data_dir = workspace.ensure_data_dir()?;

    let cfg_dir = config_base_dir();
    let registry = ProviderRegistry::load(&cfg_dir)?;
    let vault = CredentialVault::new(&cfg_dir, &cli.user)?;
    let saptri_db = data_dir.join("saptri.db");
    let legacy_db = data_dir.join("researchos.db");
    if !saptri_db.exists() && legacy_db.exists() {
        let _ = std::fs::copy(&legacy_db, &saptri_db);
    }
    let store = SqliteStore::open(saptri_db)?;
    let gateway = ModelGateway::with_limits(
        RetryPolicy {
            request_timeout: std::time::Duration::from_secs(
                workspace.config.request_timeout_secs.max(10),
            ),
            ..RetryPolicy::default()
        },
        workspace.config.max_provider_concurrency,
        workspace.config.provider_rpm_limit,
    );

    let worker_cfg = WorkerConfig::discover(
        &workspace.root,
        workspace.config.crawl_worker_command.as_deref(),
    );
    let mut mcp = McpManager::new();
    let mcp_report = mcp.connect_from_config(&workspace.config.mcp_servers).await;
    for (name, res) in mcp_report {
        if let Err(e) = res {
            eprintln!("[warning] MCP server '{name}' failed to connect: {e}");
        }
    }
    let mut tools_reg = ToolRegistry::with_worker_and_project(worker_cfg, &workspace.config);
    tools_reg.register_mcp_manager(&mcp, &workspace.config.tool_policies);
    let tools = Arc::new(tools_reg);

    let default_provider = workspace
        .config
        .default_provider
        .clone()
        .or_else(|| registry.default_provider_id().map(String::from));
    let default_model = workspace.config.default_model.clone().or_else(|| {
        default_provider
            .as_deref()
            .and_then(|pid| registry.get_provider(pid))
            .and_then(|p| p.default_model.clone())
    });

    let active_session = if let Some(ref prefix) = cli.resume {
        store.get_session(prefix)?
    } else {
        let _ = store.prune_empty_sessions(None);
        store.create_session(
            "New Research Session",
            workspace.root.to_string_lossy(),
            default_provider.clone(),
            default_model.clone(),
        )?
    };

    let active_provider = active_session
        .provider_id
        .clone()
        .or(default_provider);
    let active_model = active_session.model_id.clone().or(default_model);

    let mut state = AppState {
        workspace,
        registry,
        vault,
        store,
        gateway,
        tools,
        mcp,
        active_session,
        active_provider,
        active_model,
    };

    match cli.command {
        Some(TopCommand::Connect { provider }) => {
            let pre = provider.as_deref().and_then(ProviderKind::from_str_loose);
            connect::run_connect_wizard(&mut state.registry, &state.vault, &state.gateway, pre)
                .await?;
            return Ok(());
        }
        Some(TopCommand::Sessions) => {
            print_sessions(&state.store, &state.active_session.id)?;
            return Ok(());
        }
        Some(TopCommand::Ask { prompt }) => {
            run_research_prompt(&mut state, &prompt).await?;
            return Ok(());
        }
        Some(TopCommand::Serve { host, port }) => {
            let addr: std::net::SocketAddr = format!("{host}:{port}").parse()?;
            let srv_state = saptri_server::ServerState {
                workspace: state.workspace.clone(),
                config_dir: config_base_dir(),
                user_id: cli.user.clone(),
                store: state.store.clone(),
                gateway: state.gateway.clone(),
                tools: Arc::clone(&state.tools),
            };
            println!("Saptri HTTP/SSE server running at http://{addr}");
            saptri_server::serve(srv_state, addr).await?;
            return Ok(());
        }
        Some(TopCommand::Doctor) => unreachable!("handled prior to workspace initialization"),
        None => {}
    }

    if !cli.plain && io::stdin().is_terminal() && io::stdout().is_terminal() {
        ui::run_tui(state).await
    } else {
        run_interactive_repl(&mut state).await
    }
}

async fn run_interactive_repl(state: &mut AppState) -> Result<()> {
    print_banner(state);

    let mut rl = DefaultEditor::new()?;
    loop {
        let prompt_str = format!(
            "\nsaptri [{}:{}] > ",
            state.active_provider.as_deref().unwrap_or("no-provider"),
            state.active_model.as_deref().unwrap_or("no-model"),
        );

        match rl.readline(&prompt_str) {
            Ok(line) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let _ = rl.add_history_entry(trimmed);

                if trimmed.starts_with('/') {
                    match handle_slash_command(state, trimmed).await {
                        Ok(true) => break,
                        Ok(false) => {}
                        Err(e) => println!("Error: {e}"),
                    }
                } else if let Err(e) = run_research_prompt(state, trimmed).await {
                    println!("Error: {e}");
                }
            }
            Err(ReadlineError::Interrupted) => {
                println!("(Use /quit to exit, or Ctrl+C during generation to cancel a stream)");
            }
            Err(ReadlineError::Eof) => {
                println!("Goodbye.");
                break;
            }
            Err(e) => {
                println!("Readline error: {e}");
                break;
            }
        }
    }
    Ok(())
}

async fn handle_slash_command(state: &mut AppState, raw: &str) -> Result<bool> {
    let mut parts = raw.splitn(2, char::is_whitespace);
    let cmd = parts.next().unwrap_or("");
    let arg = parts.next().unwrap_or("").trim();

    match cmd {
        "/help" | "/?" => {
            println!(
                "\nAvailable Commands:\n\
                 /help                      Show this help message\n\
                 /connect [subcmd]          Configure BYOK providers (list | add <kind> | test <id> | remove <id>)\n\
                 /models [discover|add <m>] List, discover, or manually add models\n\
                 /model [provider/model]    Switch active provider or model mid-session\n\
                 /plan <goal>               Generate & save a structured research plan\n\
                 /research <topic>          Run an autonomous research turn (same as plain prompt)\n\
                 /sessions                  List persisted research sessions\n\
                 /resume <id_prefix>        Resume a saved session (auto-recovers if needed)\n\
                 /recover                   Inspect checkpoint & repair dangling tool calls\n\
                 /cancel                    Mark active session cancelled / check cancellation\n\
                 /status                    Show session, provider, capabilities, tokens & tools\n\
                 /sources                   Show saved sources & findings for this session\n\
                 /verify                    Verify findings against saved session citations\n\
                 /report [filename.md]      Generate structured executive report in reports/\n\
                 /history [query]           Search across past sessions, findings, and sources\n\
                 /mcp [subcmd]              Manage MCP servers (list|add|remove|resources|read)\n\
                 /export                    Export full session report + transcript to reports/\n\
                 /config [init|policy ...]  Manage saptri.toml, RESEARCH.md & tool policies\n\
                 /quit | /exit              Exit Saptri"
            );
        }
        "/quit" | "/exit" => {
            println!("Session {} saved. Goodbye.", &state.active_session.id[..8]);
            return Ok(true);
        }
        "/connect" => handle_connect(state, arg).await?,
        "/models" => handle_models(state, arg).await?,
        "/model" => handle_model_switch(state, arg)?,
        "/plan" => {
            if arg.is_empty() {
                if let Some(plan) = state.store.load_plan(&state.active_session.id)? {
                    println!("\nActive Research Plan — Goal: {}", plan.goal);
                    for (i, step) in plan.steps.iter().enumerate() {
                        println!("  {}. [{}] {} — {}", i + 1, step.status, step.title, step.rationale);
                    }
                } else {
                    println!("No plan in current session. Usage: /plan <research goal>");
                }
            } else {
                let (pid, mid) = require_provider_model(state)?;
                let runtime = state.build_runtime();
                println!("Generating research plan with {pid}/{mid}...");
                let cancel = CancellationToken::new();
                let plan = tokio::select! {
                    _ = tokio::signal::ctrl_c() => {
                        cancel.cancel();
                        println!("\nPlan generation cancelled.");
                        return Ok(false);
                    }
                    res = runtime.generate_plan(&state.active_session.id, arg, &state.registry, &state.vault, &pid, &mid, cancel.clone()) => res?,
                };
                println!("\nPlan saved — Goal: {}", plan.goal);
                for (i, step) in plan.steps.iter().enumerate() {
                    println!("  {}. [{}] {} — {}", i + 1, step.status, step.title, step.rationale);
                }
            }
        }
        "/research" => {
            if arg.is_empty() {
                println!("Usage: /research <topic or question>");
            } else {
                run_autonomous_research(state, arg).await?;
            }
        }
        "/sessions" => {
            print_sessions(&state.store, &state.active_session.id)?;
        }
        "/resume" => {
            if arg.is_empty() {
                println!("Usage: /resume <session_id_or_prefix>");
            } else {
                let loaded = state.store.get_session(arg)?;
                let runtime = state.build_runtime();
                let rec = runtime.recover_session(&loaded.id)?;
                let loaded = state.store.get_session(&loaded.id)?;
                let msgs = state.store.load_messages(&loaded.id)?;
                if let Some(p) = loaded.provider_id.clone() {
                    state.active_provider = Some(p);
                }
                if let Some(m) = loaded.model_id.clone() {
                    state.active_model = Some(m);
                }
                state.active_session = loaded.clone();
                println!(
                    "Resumed session {} ('{}') with {} messages. Provider/Model: {}/{}",
                    &loaded.id[..8],
                    loaded.title,
                    msgs.len(),
                    state.active_provider.as_deref().unwrap_or("-"),
                    state.active_model.as_deref().unwrap_or("-")
                );
                if rec.repaired_dangling_tools > 0 {
                    println!(
                        "  [recovery] Repaired {} dangling tool call(s) (checkpoint turn={:?} phase={:?}).",
                        rec.repaired_dangling_tools,
                        rec.last_checkpoint_turn,
                        rec.last_checkpoint_phase
                    );
                }
                for m in msgs.iter().rev().take(4).rev() {
                    let preview: String = m.text_content().chars().take(120).collect();
                    if !preview.is_empty() {
                        println!("  [{:?}] {}", m.role, preview.replace('\n', " "));
                    }
                }
            }
        }
        "/recover" => {
            let runtime = state.build_runtime();
            let rec = runtime.recover_session(&state.active_session.id)?;
            state.active_session = state.store.get_session(&state.active_session.id)?;
            println!(
                "Session {} recovered (checkpoint turn={:?}, phase={:?}, repaired_dangling_tools={}).",
                &rec.session_id[..8],
                rec.last_checkpoint_turn,
                rec.last_checkpoint_phase,
                rec.repaired_dangling_tools
            );
        }
        "/cancel" => {
            state.store.update_session_status(
                &state.active_session.id,
                saptri_core::SessionStatus::Cancelled,
            )?;
            state.active_session = state.store.get_session(&state.active_session.id)?;
            println!(
                "Session {} marked cancelled. (Tip: press Ctrl+C during an active stream to abort immediately.)",
                &state.active_session.id[..8]
            );
        }
        "/status" => print_status(state)?,
        "/sources" => print_sources_and_findings(&state.store, &state.active_session.id)?,
        "/verify" => {
            let runtime = state.build_runtime();
            let rep = runtime.verify_session_findings(&state.active_session.id)?;
            println!(
                "\nVerification Audit: {}/{} corroborated, {} weak_citation, {} unverified",
                rep.corroborated, rep.total_findings, rep.weak_citation, rep.unverified
            );
            for item in rep.items {
                println!(
                    "  - [{} | {}] {}\n    {}",
                    item.status,
                    item.confidence,
                    item.claim,
                    if item.matched_sources.is_empty() {
                        item.note
                    } else {
                        item.matched_sources.join(", ")
                    }
                );
            }
        }
        "/report" => {
            let runtime = state.build_runtime();
            let filename = if arg.is_empty() { None } else { Some(arg) };
            let path = runtime.generate_structured_report(
                &state.active_session.id,
                false,
                filename,
            )?;
            println!("Generated structured report at {}", path.display());
        }
        "/history" => {
            let hits = state.store.search_history(arg, 20)?;
            if hits.is_empty() {
                println!("No history entries matching '{}'.", arg);
            } else {
                println!("\nResearch History ({} matches):", hits.len());
                for h in hits {
                    println!(
                        "  - [{}] {} | {} — {}",
                        h.kind,
                        &h.session_id[..8],
                        h.session_title,
                        h.snippet.chars().take(100).collect::<String>()
                    );
                }
            }
        }
        "/mcp" => handle_mcp(state, arg).await?,
        "/export" => {
            let runtime = state.build_runtime();
            let path = runtime.export_session_markdown(&state.active_session.id)?;
            println!("Exported session report to {}", path.display());
        }
        "/config" => handle_config(state, arg)?,
        _ => {
            println!("Unknown command '{cmd}'. Type /help to see available commands.");
        }
    }
    Ok(false)
}

async fn handle_connect(state: &mut AppState, arg: &str) -> Result<()> {
    let mut parts = arg.split_whitespace();
    match parts.next() {
        Some("list") => {
            let providers = state.registry.list_providers();
            if providers.is_empty() {
                println!("No providers configured yet. Run /connect to add one.");
                return Ok(());
            }
            println!("\nConfigured Providers:");
            for p in providers {
                let cred_status = match state
                    .vault
                    .resolve_credential(&p.id, p.env_var_name.as_deref())?
                {
                    Some((_, CredentialSource::EncryptedVault)) => "vault(encrypted)".to_string(),
                    Some((_, CredentialSource::EnvironmentVariable(v))) => format!("env({v})"),
                    None if !p.requires_api_key => "no-key-needed".to_string(),
                    None => "missing-key".to_string(),
                };
                println!(
                    "  - {} [{}] protocol={:?} url={} default_model={} auth={}",
                    p.id,
                    p.display_name,
                    p.protocol,
                    p.base_url,
                    p.default_model.as_deref().unwrap_or("-"),
                    cred_status
                );
            }
        }
        Some("remove") => {
            let id = parts.next().unwrap_or("");
            if id.is_empty() {
                println!("Usage: /connect remove <provider_id>");
                return Ok(());
            }
            let key_removed = state.vault.remove_credential(id)?;
            let prov_removed = state.registry.remove_provider(id)?;
            if state.active_provider.as_deref() == Some(id) {
                state.active_provider = state.registry.default_provider_id().map(String::from);
                state.active_model = state
                    .active_provider
                    .as_deref()
                    .and_then(|pid| state.registry.get_provider(pid))
                    .and_then(|p| p.default_model.clone());
            }
            println!(
                "Removed provider '{id}' (config_removed={prov_removed}, credential_removed={key_removed})."
            );
        }
        Some("test") => {
            let id = parts
                .next()
                .map(String::from)
                .or_else(|| state.active_provider.clone())
                .unwrap_or_default();
            if id.is_empty() {
                println!("Usage: /connect test <provider_id>");
                return Ok(());
            }
            if let Some(cfg) = state.registry.get_provider(&id) {
                let msg = state
                    .gateway
                    .test_provider(cfg, &state.vault, None, CancellationToken::new())
                    .await?;
                println!("{msg}");
            } else {
                println!("Provider '{id}' not found.");
            }
        }
        Some("add") => {
            let kind = parts.next().and_then(ProviderKind::from_str_loose);
            if let Some((pid, mid)) =
                connect::run_connect_wizard(&mut state.registry, &state.vault, &state.gateway, kind)
                    .await?
            {
                state.active_provider = Some(pid);
                if mid.is_some() {
                    state.active_model = mid;
                }
            }
        }
        _ => {
            if let Some((pid, mid)) =
                connect::run_connect_wizard(&mut state.registry, &state.vault, &state.gateway, None)
                    .await?
            {
                state.active_provider = Some(pid);
                if mid.is_some() {
                    state.active_model = mid;
                }
            }
        }
    }
    Ok(())
}

async fn handle_models(state: &mut AppState, arg: &str) -> Result<()> {
    let pid = match state.active_provider.clone() {
        Some(p) => p,
        None => {
            println!("No active provider. Run /connect first.");
            return Ok(());
        }
    };

    let mut parts = arg.split_whitespace();
    match parts.next() {
        Some("discover") => {
            let cfg = state
                .registry
                .get_provider(&pid)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("provider '{pid}' not found"))?;
            let discovered = state
                .gateway
                .discover_models(&cfg, &state.vault, CancellationToken::new())
                .await?;
            let merged = state.registry.merge_discovered_models(&pid, discovered)?;
            println!("Discovered and cached {} models for '{pid}'.", merged.len());
        }
        Some("add") => {
            let model_id = parts.next().unwrap_or("");
            if model_id.is_empty() {
                println!("Usage: /models add <model_id>");
                return Ok(());
            }
            let desc = state.registry.add_manual_model(&pid, model_id, None, None)?;
            println!("Added manual model '{}' to '{}'.", desc.id, pid);
            return Ok(());
        }
        _ => {}
    }

    let cfg = state
        .registry
        .get_provider(&pid)
        .ok_or_else(|| anyhow::anyhow!("provider '{pid}' not found"))?;
    if cfg.models.is_empty() {
        println!(
            "No models cached for '{pid}'. Run `/models discover` or `/models add <model_id>`."
        );
        return Ok(());
    }
    println!("\nModels for '{pid}':");
    for m in &cfg.models {
        let active_mark = if state.active_model.as_deref() == Some(&m.id) {
            "*"
        } else {
            " "
        };
        let c = &m.capabilities;
        println!(
            "  {active_mark} {} [tools:{} stream:{} json:{} vision:{} reason:{}]",
            m.id,
            yesno(c.tool_calling),
            yesno(c.streaming),
            yesno(c.json_schema),
            yesno(c.vision),
            yesno(c.reasoning_controls)
        );
    }
    Ok(())
}

pub(crate) fn handle_model_switch(state: &mut AppState, arg: &str) -> Result<()> {
    if arg.is_empty() {
        println!(
            "Active: provider='{}', model='{}'.\nUsage: /model <model_id> OR /model <provider_id>/<model_id>",
            state.active_provider.as_deref().unwrap_or("-"),
            state.active_model.as_deref().unwrap_or("-")
        );
        return Ok(());
    }

    let (new_provider, new_model) = if let Some(active_p) = state.active_provider.as_deref() {
        let active_has_exact = state
            .registry
            .get_provider(active_p)
            .map(|cfg| cfg.models.iter().any(|m| m.id == arg))
            .unwrap_or(false);
        if active_has_exact {
            (active_p.to_string(), arg.to_string())
        } else if let Some((p, m)) = arg.split_once('/') {
            if let Some(target_cfg) = state.registry.get_provider(p) {
                if target_cfg.models.iter().any(|x| x.id == arg) {
                    (p.to_string(), arg.to_string())
                } else {
                    (p.to_string(), m.to_string())
                }
            } else {
                (active_p.to_string(), arg.to_string())
            }
        } else {
            (active_p.to_string(), arg.to_string())
        }
    } else if let Some((p, m)) = arg.split_once('/') {
        if let Some(target_cfg) = state.registry.get_provider(p) {
            if target_cfg.models.iter().any(|x| x.id == arg) {
                (p.to_string(), arg.to_string())
            } else {
                (p.to_string(), m.to_string())
            }
        } else {
            anyhow::bail!("no active provider; run /connect first");
        }
    } else {
        anyhow::bail!("no active provider; run /connect first");
    };

    state.registry.set_default_model(&new_provider, &new_model)?;
    state.store.update_session_model(
        &state.active_session.id,
        Some(&new_provider),
        Some(&new_model),
    )?;
    state.active_provider = Some(new_provider.clone());
    state.active_model = Some(new_model.clone());
    println!(
        "Switched active session {} to {new_provider}/{new_model} (conversation state preserved).",
        &state.active_session.id[..8]
    );
    Ok(())
}

pub(crate) fn handle_config(state: &mut AppState, arg: &str) -> Result<()> {
    let mut parts = arg.split_whitespace();
    match parts.next() {
        Some("init") => {
            state.workspace.save_config()?;
            let research_md = state.workspace.root.join("RESEARCH.md");
            if !research_md.exists() {
                std::fs::write(
                    &research_md,
                    "# Research Instructions\n\n\
                     - Always verify claims against primary sources.\n\
                     - Record key sources and findings using structured tools.\n",
                )?;
            }
            state.workspace = ResearchWorkspace::load(&state.workspace.root)?;
            println!(
                "Initialized saptri.toml and RESEARCH.md in {}",
                state.workspace.root.display()
            );
        }
        Some("policy") => {
            let tool = parts.next().unwrap_or("");
            let pol = parts.next().unwrap_or("");
            if tool.is_empty() || !matches!(pol, "allow" | "ask" | "deny") {
                println!("Usage: /config policy <tool_name> <allow|ask|deny>");
                return Ok(());
            }
            state
                .workspace
                .config
                .tool_policies
                .insert(tool.to_string(), pol.to_string());
            state.workspace.save_config()?;
            state.reload_tools();
            println!("Updated policy for '{tool}' -> '{pol}' in saptri.toml.");
        }
        _ => {
            println!("\nProject Workspace Configuration:");
            println!("  Root: {}", state.workspace.root.display());
            println!("  Name: {}", state.workspace.config.name);
            println!("  Max turns: {}", state.workspace.config.max_turns);
            println!(
                "  Max tool concurrency: {}",
                state.workspace.config.max_tool_concurrency
            );
            println!(
                "  RESEARCH.md loaded: {}",
                if state.workspace.instructions.is_some() {
                    "yes"
                } else {
                    "no (run `/config init` to create)"
                }
            );
            println!("  Crawl worker: {}", state.tools.worker_label());
            println!("  Tools & Policies:");
            for (name, pol, desc) in state.tools.list_summary() {
                println!("    - {name} [{pol:?}]: {desc}");
            }
        }
    }
    Ok(())
}

async fn run_research_prompt(state: &mut AppState, prompt: &str) -> Result<()> {
    run_runtime_exec(state, prompt, false).await
}

async fn run_autonomous_research(state: &mut AppState, topic: &str) -> Result<()> {
    run_runtime_exec(state, topic, true).await
}

async fn run_runtime_exec(state: &mut AppState, input: &str, autonomous_plan: bool) -> Result<()> {
    let (pid, mid) = require_provider_model(state)?;
    let runtime = state.build_runtime();
    let cancel = CancellationToken::new();
    let cancel_for_ctrlc = cancel.clone();

    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<RuntimeEvent>();

    let printer = tokio::spawn(async move {
        let mut printed_reasoning_hdr = false;
        let mut in_text = false;
        while let Some(ev) = ev_rx.recv().await {
            match ev {
                RuntimeEvent::TurnStarted {
                    turn,
                    provider_id,
                    model_id,
                } => {
                    printed_reasoning_hdr = false;
                    in_text = false;
                    println!("\n--- [Turn {turn} | {provider_id}/{model_id}] ---");
                }
                RuntimeEvent::ReasoningDelta(r) => {
                    if !printed_reasoning_hdr {
                        print!("[thinking] ");
                        printed_reasoning_hdr = true;
                    }
                    print!("{r}");
                    let _ = io::stdout().flush();
                }
                RuntimeEvent::TextDelta(t) => {
                    if printed_reasoning_hdr && !in_text {
                        println!();
                    }
                    in_text = true;
                    print!("{t}");
                    let _ = io::stdout().flush();
                }
                RuntimeEvent::ToolCallRequested { name, input, .. } => {
                    if in_text {
                        println!();
                        in_text = false;
                    }
                    println!("[tool -> {name}] {input}");
                }
                RuntimeEvent::ToolExecutionFinished {
                    name,
                    is_error,
                    preview,
                    ..
                } => {
                    let tag = if is_error { "ERR" } else { "OK" };
                    println!("[tool <- {name} ({tag})] {}", preview.replace('\n', " "));
                }
                RuntimeEvent::PlanUpdated(plan) => {
                    println!("\n[plan] {}", plan.goal);
                    for (i, step) in plan.steps.iter().enumerate() {
                        println!("  {}. [{}] {}", i + 1, step.status, step.title);
                    }
                }
                RuntimeEvent::Usage(rec) => {
                    let cost_str = rec
                        .estimated_cost_usd
                        .map(|c| format!(" cost=${c:.6}"))
                        .unwrap_or_default();
                    println!(
                        "\n[usage | turn={} | {}/{}] in={} out={} total={}{}",
                        rec.turn_id,
                        rec.provider_id,
                        rec.model_id,
                        rec.usage.input_tokens,
                        rec.usage.output_tokens,
                        rec.usage.total_tokens,
                        cost_str
                    );
                }
                RuntimeEvent::Warning(w) => {
                    println!("\n[warning] {w}");
                }
                RuntimeEvent::Completed { .. } => {
                    if in_text {
                        println!();
                    }
                }
                RuntimeEvent::Cancelled => {
                    println!("\n[cancelled]");
                }
                RuntimeEvent::ToolObserved { .. } | RuntimeEvent::SourcesUpdated(_) => {}
            }
        }
    });

    let ctrl_c_task = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            cancel_for_ctrlc.cancel();
        }
    });

    let res = if autonomous_plan {
        runtime
            .run_research(
                &state.active_session.id,
                input,
                &state.registry,
                &state.vault,
                &pid,
                &mid,
                ev_tx,
                cancel,
            )
            .await
    } else {
        runtime
            .run_turn(
                &state.active_session.id,
                input,
                &state.registry,
                &state.vault,
                &pid,
                &mid,
                ev_tx,
                cancel,
            )
            .await
    };

    ctrl_c_task.abort();
    let _ = printer.await;
    state.active_session = state.store.get_session(&state.active_session.id)?;

    match res {
        Ok(_) => Ok(()),
        Err(ResearchError::Cancelled) => {
            println!("Execution cancelled cleanly. Session state is saved; continue or /resume anytime.");
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

fn require_provider_model(state: &AppState) -> Result<(String, String)> {
    let pid = state.active_provider.clone().ok_or_else(|| {
        anyhow::anyhow!("no provider selected — run `/connect` first to configure BYOK credentials")
    })?;
    let mid = state.active_model.clone().ok_or_else(|| {
        anyhow::anyhow!("no model selected — run `/models discover` or `/model <model_id>`")
    })?;
    Ok((pid, mid))
}

fn print_banner(state: &AppState) {
    println!("============================================================");
    println!("  Saptri v{} — Rust-First BYOK Research Runtime", env!("CARGO_PKG_VERSION"));
    println!("============================================================");
    println!("  Workspace : {}", state.workspace.root.display());
    println!("  Session   : {} ({})", &state.active_session.id[..8], state.active_session.title);
    println!(
        "  Provider  : {} | Model: {}",
        state.active_provider.as_deref().unwrap_or("<none — run /connect>"),
        state.active_model.as_deref().unwrap_or("<none>")
    );
    println!("  Type /help for commands, /connect to add a key, or enter a prompt.");
}

fn print_sessions(store: &SqliteStore, active_id: &str) -> Result<()> {
    let list = store.list_sessions(25)?;
    if list.is_empty() {
        println!("No persisted sessions found.");
        return Ok(());
    }
    println!("\nPersisted Sessions:");
    for s in list {
        let marker = if s.id == active_id { "*" } else { " " };
        println!(
            "  {marker} {} | {:9} | {}/{} | {}",
            &s.id[..8],
            s.status.as_str(),
            s.provider_id.as_deref().unwrap_or("-"),
            s.model_id.as_deref().unwrap_or("-"),
            s.title
        );
    }
    Ok(())
}

fn print_status(state: &AppState) -> Result<()> {
    let usage = state.store.session_token_totals(&state.active_session.id)?;
    let msgs = state.store.load_messages(&state.active_session.id)?;
    let sources = state.store.list_sources(&state.active_session.id)?;
    let findings = state.store.list_findings(&state.active_session.id)?;
    println!("\nSession Status:");
    println!("  Session ID : {}", state.active_session.id);
    println!("  Title      : {}", state.active_session.title);
    println!("  Status     : {}", state.active_session.status.as_str());
    println!("  Messages   : {} | Sources: {} | Findings: {}", msgs.len(), sources.len(), findings.len());
    println!(
        "  Tokens     : {} in / {} out ({} total)",
        usage.input_tokens, usage.output_tokens, usage.total_tokens
    );
    if let (Some(pid), Some(mid)) = (&state.active_provider, &state.active_model) {
        let caps = state.registry.model_capabilities(pid, mid);
        println!("  Active     : {pid}/{mid}");
        println!(
            "  Capabilities: tools={} stream={} json_schema={} vision={} reasoning={}",
            caps.tool_calling, caps.streaming, caps.json_schema, caps.vision, caps.reasoning_controls
        );
    }
    println!("  Crawl      : {}", state.tools.worker_label());
    println!("  Tools:");
    for (name, pol, _) in state.tools.list_summary() {
        let pol_str = match pol {
            ToolApprovalPolicy::Allow => "allow",
            ToolApprovalPolicy::Ask => "ask",
            ToolApprovalPolicy::Deny => "deny",
        };
        println!("    - {name} ({pol_str})");
    }
    Ok(())
}

fn print_sources_and_findings(store: &SqliteStore, session_id: &str) -> Result<()> {
    let sources = store.list_sources(session_id)?;
    let findings = store.list_findings(session_id)?;
    println!("\nSources ({}):", sources.len());
    for s in &sources {
        println!("  - [{}] {} ({})", &s.id[..8], s.title, s.url);
    }
    println!("\nFindings ({}):", findings.len());
    for f in &findings {
        println!(
            "  - [{}] ({}) {} [evidence: {}]",
            &f.id[..8],
            f.confidence,
            f.claim,
            f.evidence.join(", ")
        );
    }
    Ok(())
}

fn yesno(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

pub(crate) async fn handle_mcp(state: &mut AppState, arg: &str) -> Result<()> {
    let mut parts = arg.split_whitespace();
    match parts.next() {
        None | Some("list") => {
            let clients = state.mcp.clients();
            if clients.is_empty() {
                println!("No MCP servers connected. Use `/mcp add <name> <command> [args...]`");
                return Ok(());
            }
            println!("\nConnected MCP Servers:");
            for c in clients {
                println!(
                    "  - {} (tools={}, resources={}, default_policy={:?})",
                    c.server_name(),
                    c.tools().len(),
                    c.resources().len(),
                    c.default_policy()
                );
                for t in c.tools() {
                    println!("      tool: {} — {}", t.name, t.description);
                }
            }
        }
        Some("add") => {
            let name = parts.next().unwrap_or("");
            let cmd = parts.next().unwrap_or("");
            if name.is_empty() || cmd.is_empty() {
                println!("Usage: /mcp add <server_name> <command> [args...]");
                return Ok(());
            }
            let args: Vec<String> = parts.map(String::from).collect();
            let cfg = McpServerConfig {
                command: cmd.to_string(),
                args,
                env: std::collections::HashMap::new(),
                enabled: true,
                default_policy: "ask".to_string(),
            };
            let client = McpClient::connect(name, &cfg).await?;
            let count = client.tools().len();
            state.mcp.insert_client(Arc::new(client));
            state
                .workspace
                .config
                .mcp_servers
                .insert(name.to_string(), cfg);
            state.workspace.save_config()?;
            state.reload_tools();
            println!(
                "Connected MCP server '{name}' ({count} tool(s) registered with 'ask' policy) and saved to saptri.toml."
            );
        }
        Some("remove") => {
            let name = parts.next().unwrap_or("");
            if name.is_empty() {
                println!("Usage: /mcp remove <server_name>");
                return Ok(());
            }
            let disc = state.mcp.disconnect(name);
            let cfg_rem = state.workspace.config.mcp_servers.remove(name).is_some();
            if cfg_rem {
                state.workspace.save_config()?;
            }
            state.reload_tools();
            println!("Removed MCP server '{name}' (disconnected={disc}, config_removed={cfg_rem}).");
        }
        Some("resources") => {
            let name = parts.next();
            let resources = if let Some(n) = name {
                state
                    .mcp
                    .get(n)
                    .map(|c| c.resources().to_vec())
                    .unwrap_or_default()
            } else {
                state.mcp.all_resources()
            };
            if resources.is_empty() {
                println!("No MCP resources found.");
            } else {
                for r in resources {
                    println!("  - [{}] {} ({})", r.server_name, r.name, r.uri);
                }
            }
        }
        Some("read") => {
            let name = parts.next().unwrap_or("");
            let uri = parts.next().unwrap_or("");
            if name.is_empty() || uri.is_empty() {
                println!("Usage: /mcp read <server_name> <resource_uri>");
                return Ok(());
            }
            let client = state
                .mcp
                .get(name)
                .ok_or_else(|| anyhow::anyhow!("MCP server '{name}' is not connected"))?;
            let content = client.read_resource(uri).await?;
            println!("{content}");
        }
        _ => {
            println!(
                "Usage:\n  /mcp list\n  /mcp add <name> <command> [args...]\n  /mcp remove <name>\n  /mcp resources [name]\n  /mcp read <name> <uri>"
            );
        }
    }
    Ok(())
}
