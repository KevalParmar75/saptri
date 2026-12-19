pub mod app;
pub mod components;
pub mod events;
pub mod layout;
pub mod markdown;
pub mod renderer;
pub mod theme;

use crate::connect::{read_clipboard_text_opt, write_clipboard_text_opt};
use crate::ui::app::{
    clean_session_title, format_context_tokens, format_tool_finished_summary, ActiveDialog,
    ChatEntry, ConnectStep, FocusPane, ResearchMode, SessionTab, UiState, SLASH_COMMANDS,
};
use crate::ui::events::{forward_runtime_events, TuiApprovalHandler, UiEvent};
use crate::ui::theme::ThemeKind;
use crate::{handle_config, handle_mcp, handle_model_switch, AppState};
use anyhow::Result;
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use saptri_core::{ApiProtocol, ProviderKind, Role};
use saptri_runtime::AgentRuntime;
use saptri_tools::ApprovalDecision;
use saptri_vault::CredentialSource;
use secrecy::SecretString;
use std::io::{self, Write};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tui_textarea::{Input, Key};

/// RAII terminal guard guaranteeing alternate-screen/raw-mode restoration on normal exit or panic.
struct TerminalGuard {
    #[cfg(windows)]
    win32_input_mode: bool,
    #[cfg(unix)]
    keyboard_enhanced: bool,
}

impl TerminalGuard {
    fn enter() -> Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(
            stdout,
            EnterAlternateScreen,
            EnableBracketedPaste,
            EnableMouseCapture
        )?;

        #[cfg(windows)]
        let win32_input_mode = {
            let use_win32 = std::env::var_os("WT_SESSION").is_some()
                && std::env::var_os("SSH_CONNECTION").is_none()
                && std::env::var_os("SSH_TTY").is_none();
            if use_win32 {
                let _ = stdout.write_all(b"\x1b[?9001h");
                let _ = stdout.flush();
            }
            use_win32
        };

        #[cfg(unix)]
        let keyboard_enhanced = {
            let supported = crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false);
            if supported {
                let _ = execute!(
                    stdout,
                    crossterm::event::PushKeyboardEnhancementFlags(
                        crossterm::event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                    )
                );
            }
            supported
        };

        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let mut out = io::stdout();
            #[cfg(windows)]
            if win32_input_mode {
                let _ = out.write_all(b"\x1b[?9001l");
                let _ = out.flush();
            }
            #[cfg(unix)]
            if keyboard_enhanced {
                let _ = execute!(out, crossterm::event::PopKeyboardEnhancementFlags);
            }
            let _ = disable_raw_mode();
            let _ = execute!(
                out,
                DisableMouseCapture,
                DisableBracketedPaste,
                LeaveAlternateScreen
            );
            default_hook(info);
        }));
        Ok(Self {
            #[cfg(windows)]
            win32_input_mode,
            #[cfg(unix)]
            keyboard_enhanced,
        })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut out = io::stdout();
        #[cfg(windows)]
        if self.win32_input_mode {
            let _ = out.write_all(b"\x1b[?9001l");
            let _ = out.flush();
        }
        #[cfg(unix)]
        if self.keyboard_enhanced {
            let _ = execute!(out, crossterm::event::PopKeyboardEnhancementFlags);
        }
        let _ = disable_raw_mode();
        let _ = execute!(
            out,
            DisableMouseCapture,
            DisableBracketedPaste,
            LeaveAlternateScreen
        );
    }
}

pub async fn run_tui(mut app: AppState) -> Result<()> {
    let _guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let mut ui = UiState::new(
        app.workspace.root.display().to_string(),
        &app.active_session,
        0,
    );
    hydrate_ui_from_session(&mut ui, &app)?;

    let (ui_tx, mut ui_rx) = mpsc::unbounded_channel::<UiEvent>();
    let (term_tx, mut term_rx) = mpsc::unbounded_channel::<Event>();

    // Non-blocking, 24h-cached check for newer GitHub releases
    {
        let tx = ui_tx.clone();
        let cfg_dir = crate::config_base_dir();
        tokio::spawn(async move {
            if let Some(latest) = check_for_update(&cfg_dir).await {
                let cmd = if cfg!(windows) {
                    "git pull && install.ps1 -FromLocal"
                } else {
                    "git pull && sh ./install.sh --from-local"
                };
                let _ = tx.send(UiEvent::StatusNotice(format!(
                    "Update available: v{latest} ({cmd})"
                )));
            }
        });
    }

    // Dedicated cross-platform reader thread (Windows PowerShell, Windows Terminal, Linux, macOS)
    std::thread::spawn(move || loop {
        match event::poll(Duration::from_millis(50)) {
            Ok(true) => {
                if let Ok(ev) = event::read() {
                    if term_tx.send(ev).is_err() {
                        break;
                    }
                }
            }
            Ok(false) => {}
            Err(_) => break,
        }
    });

    let mut tick_interval = tokio::time::interval(Duration::from_millis(120));
    let mut active_cancel: Option<CancellationToken> = None;

    loop {
        terminal.draw(|f| {
            renderer::draw(f, &mut ui);
            let area = f.area();
            let buf = f.buffer_mut();
            let mut rows = Vec::with_capacity(area.height as usize);
            for y in area.y..area.bottom() {
                let mut line = String::with_capacity(area.width as usize);
                for x in area.x..area.right() {
                    line.push_str(buf[(x, y)].symbol());
                }
                rows.push(line);
            }
            ui.last_screen = rows;
            if let Some((start, end)) = ui.selection {
                if start != end {
                    let bounds = selection_pane_bounds(&ui.regions, start, area);
                    let (start, end) = normalize_selection(start, end);
                    let end = (
                        end.0.clamp(bounds.x, bounds.right().saturating_sub(1)),
                        end.1.clamp(bounds.y, bounds.bottom().saturating_sub(1)),
                    );
                    let start = (
                        start.0.clamp(bounds.x, bounds.right().saturating_sub(1)),
                        start.1.clamp(bounds.y, bounds.bottom().saturating_sub(1)),
                    );
                    for y in start.1..=end.1 {
                        let x0 = if y == start.1 { start.0 } else { bounds.x };
                        let x1 = if y == end.1 {
                            end.0
                        } else {
                            bounds.right().saturating_sub(1)
                        };
                        for x in x0..=x1 {
                            let cell = &mut buf[(x, y)];
                            cell.set_style(
                                cell.style().add_modifier(ratatui::style::Modifier::REVERSED),
                            );
                        }
                    }
                }
            }
        })?;

        if ui.should_quit {
            if let Some(tok) = active_cancel.take() {
                tok.cancel();
            }
            break;
        }

        tokio::select! {
            _ = tick_interval.tick() => {
                ui.tick_count = ui.tick_count.wrapping_add(1);
            }
            Some(ev) = ui_rx.recv() => {
                process_ui_event(&mut ui, &mut app, &mut active_cancel, ev);
                // Drain queued UI events cleanly before redrawing so rapid tokens never starve input
                for _ in 0..64 {
                    match ui_rx.try_recv() {
                        Ok(more) => process_ui_event(&mut ui, &mut app, &mut active_cancel, more),
                        Err(_) => break,
                    }
                }
            }
            Some(term_ev) = term_rx.recv() => {
                if let Err(e) = handle_term_event(&mut ui, &mut app, &ui_tx, &mut active_cancel, term_ev).await {
                    ui.push_system(format!("Command failed: {e}"), true);
                }
                while let Ok(more_term) = term_rx.try_recv() {
                    if let Err(e) = handle_term_event(&mut ui, &mut app, &ui_tx, &mut active_cancel, more_term).await {
                        ui.push_system(format!("Command failed: {e}"), true);
                    }
                    if ui.should_quit {
                        break;
                    }
                }
            }
        }
    }

    Ok(())
}

fn process_ui_event(
    ui: &mut UiState,
    app: &mut AppState,
    active_cancel: &mut Option<CancellationToken>,
    ev: UiEvent,
) {
    let done = matches!(
        ev,
        UiEvent::ResearchCompleted { .. }
            | UiEvent::ResearchFailed(_)
            | UiEvent::ResearchCancelled
            | UiEvent::ModelsDiscovered { .. }
            | UiEvent::ModelsDiscoveryFailed { .. }
            | UiEvent::ProviderTested { .. }
            | UiEvent::PlanGenerated(_)
    );
    let title_check = matches!(ev, UiEvent::ResearchCompleted { .. });
    let provider_tested = matches!(ev, UiEvent::ProviderTested { .. });
    let turn_model = match &ev {
        UiEvent::TurnStarted { provider_id, model_id, .. } => Some((provider_id.clone(), model_id.clone())),
        _ => None,
    };
    if let UiEvent::ModelsDiscovered { provider_id, models } = &ev {
        if let Err(e) = app.registry.merge_discovered_models(provider_id, models.clone()) {
            ui.push_system(format!("Failed to save discovered models: {e}"), true);
        }
    }
    ui.apply_ui_event(ev);
    if let Some((pid, mid)) = turn_model {
        app.active_provider = Some(pid);
        app.active_model = Some(mid);
        refresh_model_meta(ui, app);
    }
    if provider_tested {
        ui.connection_status = resolve_connection_badge(app);
    }
    if done {
        *active_cancel = None;
        if let Ok(sess) = app.store.get_session(&app.active_session.id) {
            app.active_session = sess.clone();
            app.active_provider = sess.provider_id.clone().or_else(|| app.active_provider.clone());
            app.active_model = sess.model_id.clone().or_else(|| app.active_model.clone());
            refresh_model_meta(ui, app);
            if title_check {
                ui.session_title = clean_session_title(&sess.title);
            }
        }
        let _ = refresh_recent_sessions(ui, app);
        if let Ok(sources) = app.store.list_sources(&app.active_session.id) {
            ui.source_count = sources.len();
        }
    }
}

async fn handle_term_event(
    ui: &mut UiState,
    app: &mut AppState,
    ui_tx: &mpsc::UnboundedSender<UiEvent>,
    active_cancel: &mut Option<CancellationToken>,
    term_ev: Event,
) -> Result<()> {
    match term_ev {
        Event::Resize(_, _) => {}
        Event::Paste(text) => {
            handle_paste(ui, &text);
        }
        Event::Mouse(mouse) => {
            handle_mouse_event(ui, app, mouse)?;
        }
        Event::Key(key) if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) => {
            handle_key_event(ui, app, ui_tx, active_cancel, key).await?;
        }
        _ => {}
    }
    Ok(())
}

fn rect_contains(r: ratatui::layout::Rect, col: u16, row: u16) -> bool {
    r.width > 0
        && r.height > 0
        && col >= r.x
        && col < r.right()
        && row >= r.y
        && row < r.bottom()
}

fn parse_version_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches('v').trim_start_matches('V');
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_version_tuple(current), parse_version_tuple(latest)) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    }
}

async fn check_for_update(cfg_dir: &std::path::Path) -> Option<String> {
    let cache_path = cfg_dir.join("update_check.json");
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let day_secs = 24 * 60 * 60;
    let current = env!("CARGO_PKG_VERSION");

    if let Ok(raw) = std::fs::read_to_string(&cache_path) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
            let checked_at = val.get("checked_at").and_then(|v| v.as_u64()).unwrap_or(0);
            if now_secs.saturating_sub(checked_at) < day_secs {
                let latest = val.get("latest_version").and_then(|v| v.as_str())?;
                return is_newer_version(current, latest)
                    .then(|| latest.trim_start_matches('v').to_string());
            }
        }
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .user_agent("Saptri-UpdateCheck")
        .build()
        .ok()?;
    let resp = client
        .get("https://api.github.com/repos/KevalParmar75/saptri/releases/latest")
        .send()
        .await
        .ok()?;

    let latest_opt = if resp.status().is_success() {
        resp.json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|v| v.get("tag_name").and_then(|t| t.as_str()).map(str::to_string))
    } else {
        None
    };

    let _ = std::fs::create_dir_all(cfg_dir);
    let _ = std::fs::write(
        &cache_path,
        serde_json::json!({
            "checked_at": now_secs,
            "latest_version": latest_opt,
        })
        .to_string(),
    );

    let latest = latest_opt?;
    is_newer_version(current, &latest).then(|| latest.trim_start_matches('v').to_string())
}

fn normalize_selection(a: (u16, u16), b: (u16, u16)) -> ((u16, u16), (u16, u16)) {
    if (a.1, a.0) <= (b.1, b.0) {
        (a, b)
    } else {
        (b, a)
    }
}

fn selection_pane_bounds(
    regions: &crate::ui::app::UiRegions,
    start: (u16, u16),
    full: ratatui::layout::Rect,
) -> ratatui::layout::Rect {
    for pane in [regions.conversation, regions.activity, regions.plan] {
        if pane.width > 0 && pane.height > 0 && rect_contains(pane, start.0, start.1) {
            return pane;
        }
    }
    full
}

fn extract_selection_text(
    rows: &[String],
    a: (u16, u16),
    b: (u16, u16),
    bounds: ratatui::layout::Rect,
) -> String {
    let (start, end) = normalize_selection(a, b);
    let max_x = bounds.right().saturating_sub(1);
    let max_y = bounds.bottom().saturating_sub(1);
    let start = (start.0.clamp(bounds.x, max_x), start.1.clamp(bounds.y, max_y));
    let end = (end.0.clamp(bounds.x, max_x), end.1.clamp(bounds.y, max_y));
    let mut out = Vec::new();
    for y in start.1..=end.1 {
        let Some(row) = rows.get(y as usize) else {
            continue;
        };
        let chars: Vec<char> = row.chars().collect();
        let x0 = if y == start.1 {
            start.0 as usize
        } else {
            bounds.x as usize
        };
        let x1 = if y == end.1 {
            (end.0 as usize + 1).min(chars.len())
        } else {
            (bounds.right() as usize).min(chars.len())
        };
        if x0 < x1 {
            let slice: String = chars[x0..x1].iter().collect();
            out.push(slice.trim_end().to_string());
        } else if y != start.1 || y != end.1 {
            out.push(String::new());
        }
    }
    out.join("\n").trim().to_string()
}

fn handle_mouse_event(ui: &mut UiState, app: &mut AppState, mouse: MouseEvent) -> Result<()> {
    let col = mouse.column;
    let row = mouse.row;

    if let Some(ActiveDialog::SourcesViewer { scroll, .. }) = ui.dialog.as_mut() {
        match mouse.kind {
            MouseEventKind::ScrollUp => *scroll = scroll.saturating_sub(3),
            MouseEventKind::ScrollDown => *scroll = scroll.saturating_add(3),
            _ => {}
        }
        return Ok(());
    }
    if ui.dialog.is_some() {
        return Ok(());
    }

    match mouse.kind {
        MouseEventKind::ScrollUp => {
            if rect_contains(ui.regions.activity, col, row) {
                ui.scroll_activity_delta(-3);
            } else if rect_contains(ui.regions.plan, col, row) {
                ui.scroll_plan_delta(-2);
            } else if !ui.is_welcome_screen() {
                ui.scroll_conversation_delta(-3);
            }
        }
        MouseEventKind::ScrollDown => {
            if rect_contains(ui.regions.activity, col, row) {
                ui.scroll_activity_delta(3);
            } else if rect_contains(ui.regions.plan, col, row) {
                ui.scroll_plan_delta(2);
            } else if !ui.is_welcome_screen() {
                ui.scroll_conversation_delta(3);
            }
        }
        MouseEventKind::Drag(MouseButton::Left) => {
            if let Some((start, _)) = ui.selection {
                ui.selection = Some((start, (col, row)));
            }
        }
        MouseEventKind::Up(MouseButton::Left) => {
            if let Some((start, end)) = ui.selection.take() {
                if start != end {
                    let bounds = selection_pane_bounds(
                        &ui.regions,
                        start,
                        ratatui::layout::Rect::new(0, 0, u16::MAX, u16::MAX),
                    );
                    let text = extract_selection_text(&ui.last_screen, start, (col, row), bounds);
                    if !text.is_empty() {
                        if write_clipboard_text_opt(&text) {
                            ui.status_notice = Some((
                                format!("Copied {} chars", text.chars().count()),
                                false,
                            ));
                        } else {
                            ui.status_notice =
                                Some(("Clipboard copy failed".to_string(), true));
                        }
                    }
                    let _ = end;
                }
            }
        }
        MouseEventKind::Down(MouseButton::Left) => {
            ui.selection = Some(((col, row), (col, row)));
            if ui.is_welcome_screen() {
                for (r, sid_opt) in ui.regions.welcome_sessions.clone() {
                    if rect_contains(r, col, row) {
                        match sid_opt {
                            Some(sid) => {
                                resume_session_into_ui(ui, app, &sid)?;
                            }
                            None => {
                                create_new_session_into_ui(ui, app)?;
                            }
                        }
                        return Ok(());
                    }
                }
                if rect_contains(ui.regions.welcome_model_badge, col, row) {
                    let mode_width = ui.research_mode.label().chars().count() as u16 + 2;
                    if col < ui.regions.welcome_model_badge.x + mode_width {
                        ui.research_mode = ui.research_mode.toggle();
                    } else {
                        open_model_or_connect_dialog(ui, app);
                    }
                    return Ok(());
                }
                if rect_contains(ui.regions.input, col, row) {
                    ui.focus = FocusPane::Input;
                }
            } else {
                for (r, idx) in ui.regions.activity_rows.clone() {
                    if rect_contains(r, col, row) {
                        ui.activity_selected = idx;
                        ui.focus = FocusPane::Activity;
                        ui.toggle_selected_activity();
                        return Ok(());
                    }
                }
                if rect_contains(ui.regions.input, col, row) {
                    ui.focus = FocusPane::Input;
                } else if rect_contains(ui.regions.plan, col, row) {
                    ui.focus = FocusPane::Plan;
                } else if rect_contains(ui.regions.activity, col, row) {
                    ui.focus = FocusPane::Activity;
                } else if rect_contains(ui.regions.conversation, col, row) {
                    ui.focus = FocusPane::Conversation;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn hydrate_ui_from_session(ui: &mut UiState, app: &AppState) -> Result<()> {
    let sid = &app.active_session.id;
    ui.session_id = sid.clone();
    ui.session_title = clean_session_title(&app.active_session.title);
    ui.provider_id = app.active_provider.clone();
    ui.model_id = app.active_model.clone();
    ui.connection_status = resolve_connection_badge(app);
    ui.status_notice = None;
    refresh_model_meta(ui, app);
    let _ = refresh_recent_sessions(ui, app);

    let sources = app.store.list_sources(sid)?;
    ui.source_count = sources.len();
    ui.token_usage = app.store.session_token_totals(sid)?;
    let usage_logs = app.store.list_usage(sid)?;
    let known_costs: Vec<f64> = usage_logs
        .iter()
        .filter_map(|u| u.estimated_cost_usd)
        .collect();
    if known_costs.is_empty() {
        ui.has_known_cost = false;
        ui.total_cost_usd = None;
    } else {
        ui.has_known_cost = true;
        ui.total_cost_usd = Some(known_costs.iter().sum());
    }
    ui.plan = app.store.load_plan(sid)?;

    ui.messages.clear();
    let stored_msgs = app.store.load_messages(sid)?;
    for m in stored_msgs {
        match m.role {
            Role::User => {
                let text = m.text_content();
                if !text.trim().is_empty() {
                    ui.messages.push(ChatEntry::User { text });
                }
            }
            Role::Assistant => {
                let text = m.text_content();
                let reasoning = m
                    .blocks
                    .iter()
                    .filter_map(|b| match b {
                        saptri_core::ContentBlock::Reasoning { text } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                if !text.trim().is_empty() || !reasoning.trim().is_empty() {
                    let label = format!(
                        "{}/{}",
                        m.provider_id.as_deref().unwrap_or("provider"),
                        m.model_id.as_deref().unwrap_or("model")
                    );
                    if let Some(ChatEntry::Assistant {
                        model_label: last_label,
                        reasoning: last_reasoning,
                        text: last_text,
                        ..
                    }) = ui.messages.last_mut()
                    {
                        *last_label = label;
                        if !reasoning.trim().is_empty() {
                            if !last_reasoning.is_empty() {
                                last_reasoning.push_str("\n\n");
                            }
                            last_reasoning.push_str(&reasoning);
                        }
                        if !text.trim().is_empty() {
                            *last_text = text;
                        }
                    } else {
                        ui.messages.push(ChatEntry::Assistant {
                            model_label: label,
                            reasoning,
                            text,
                            streaming: false,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    ui.activities.clear();
    for rec in app.store.list_tool_executions(sid)? {
        let (status, summary) = format_tool_finished_summary(&rec);
        ui.activities.push(crate::ui::app::ToolActivityItem {
            call_id: rec.id,
            tool_name: rec.tool_name,
            summary,
            status,
            expanded: false,
            args: rec.args,
            provider: rec.provider_used,
            duration_ms: Some(rec.duration_ms),
            result_count: rec.result_count,
            error_detail: rec.error_detail,
            output_excerpt: rec.output.chars().take(700).collect(),
        });
    }
    ui.expanded_groups = [false; 7];
    ui.activity_selected = ui.activity_selection_order().last().copied().unwrap_or(0);
    ui.activity_scroll = 0;
    ui.activity_max_scroll = 0;
    ui.activity_auto_scroll = true;
    ui.plan_scroll = 0;
    ui.plan_max_scroll = 0;
    ui.conv_scroll = 0;
    ui.auto_scroll = true;
    ui.focus = FocusPane::Input;
    Ok(())
}

fn refresh_model_meta(ui: &mut UiState, app: &AppState) {
    ui.provider_display = app
        .active_provider
        .as_deref()
        .and_then(|pid| app.registry.get_provider(pid))
        .map(|p| p.display_name.clone())
        .or_else(|| app.active_provider.clone());

    if let (Some(ref pid), Some(ref mid)) = (&app.active_provider, &app.active_model) {
        let model_desc = app
            .registry
            .get_provider(pid)
            .and_then(|p| p.models.iter().find(|m| m.id == *mid));
        ui.model_display = model_desc
            .map(|m| m.display_name.clone())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| Some(mid.clone()));
        let caps = app.registry.model_capabilities(pid, mid);
        ui.model_context_label = caps.max_context_tokens.map(format_context_tokens);
        ui.reasoning_mode_label = if caps.reasoning_controls {
            Some("reasoning".to_string())
        } else {
            None
        };
    } else {
        ui.model_display = None;
        ui.model_context_label = None;
        ui.reasoning_mode_label = None;
    }
}

fn refresh_recent_sessions(ui: &mut UiState, app: &AppState) -> Result<()> {
    let sessions = app.store.list_sessions(16)?;
    let mut tabs: Vec<SessionTab> = sessions
        .into_iter()
        .filter(|s| {
            s.id == app.active_session.id
                || (s.title != "New Research Session" && !s.title.trim().is_empty())
        })
        .take(8)
        .map(|s| SessionTab {
            is_active: s.id == app.active_session.id,
            title: clean_session_title(&s.title),
            id: s.id,
        })
        .collect();
    if !tabs.iter().any(|t| t.is_active) {
        tabs.insert(
            0,
            SessionTab {
                id: app.active_session.id.clone(),
                title: clean_session_title(&app.active_session.title),
                is_active: true,
            },
        );
    }
    let active_idx = tabs.iter().position(|t| t.is_active).unwrap_or(0);
    ui.recent_sessions = tabs;
    ui.session_bar_cursor = active_idx;
    Ok(())
}

fn create_new_session_into_ui(ui: &mut UiState, app: &mut AppState) -> Result<()> {
    if ui.is_busy {
        ui.set_notice(
            "Agent turn is running; cancel with Ctrl+C before switching sessions.",
            true,
        );
        return Ok(());
    }
    if ui.messages.is_empty() && app.active_session.title == "New Research Session" {
        ui.focus = FocusPane::Input;
        ui.clear_editor();
        refresh_recent_sessions(ui, app)?;
        return Ok(());
    }
    let _ = app.store.prune_empty_sessions(None);
    let fresh = app.store.create_session(
        "New Research Session",
        app.workspace.root.to_string_lossy(),
        app.active_provider.clone(),
        app.active_model.clone(),
    )?;
    app.active_session = fresh;
    hydrate_ui_from_session(ui, app)?;
    Ok(())
}

fn open_model_or_connect_dialog(ui: &mut UiState, app: &AppState) {
    if let Some(pid) = app.active_provider.clone() {
        let models = app
            .registry
            .get_provider(&pid)
            .map(|p| p.models.clone())
            .unwrap_or_default();
        let sel = app
            .active_model
            .as_deref()
            .and_then(|mid| models.iter().position(|m| m.id == mid))
            .unwrap_or(0);
        ui.dialog = Some(ActiveDialog::ModelPicker {
            provider_id: pid,
            models,
            selected: sel,
            discovering: false,
        });
    } else {
        ui.dialog = Some(ActiveDialog::ConnectWizard(ConnectStep::SelectKind {
            selected: 0,
        }));
    }
}

fn resolve_connection_badge(app: &AppState) -> String {
    let Some(ref pid) = app.active_provider else {
        return "unconfigured".to_string();
    };
    let Some(cfg) = app.registry.get_provider(pid) else {
        return "unconfigured".to_string();
    };
    match app
        .vault
        .resolve_credential(&cfg.id, cfg.env_var_name.as_deref())
    {
        Ok(Some((_, CredentialSource::EncryptedVault))) => "vault(encrypted)".to_string(),
        Ok(Some((_, CredentialSource::EnvironmentVariable(v)))) => format!("env({v})"),
        Ok(None) if !cfg.requires_api_key => "local".to_string(),
        Ok(None) => "missing-key".to_string(),
        Err(_) => "auth_error".to_string(),
    }
}

fn handle_paste(ui: &mut UiState, pasted: &str) {
    let clean: String = pasted.chars().filter(|&c| c != '\r').collect();
    if let Some(ref mut dialog) = ui.dialog {
        if let ActiveDialog::ConnectWizard(step) = dialog {
            let single_line: String = clean.chars().filter(|c| !c.is_control()).collect();
            match step {
                ConnectStep::EnterApiKey { api_key, .. } => {
                    api_key.push_str(&single_line);
                }
                ConnectStep::ConfigureEndpoint {
                    profile_id,
                    base_url,
                    env_var,
                    active_field,
                    ..
                } => match *active_field {
                    0 => profile_id.push_str(&single_line),
                    2 => base_url.push_str(&single_line),
                    3 => env_var.push_str(&single_line),
                    _ => {}
                },
                ConnectStep::PickDefaultModel {
                    manual_input,
                    entering_manual,
                    ..
                } if *entering_manual => {
                    manual_input.push_str(&single_line);
                }
                _ => {}
            }
            return;
        }
        // Other modal dialogs consume paste instead of modifying the hidden editor.
        return;
    }
    if ui.focus == FocusPane::Input {
        ui.editor.insert_str(&clean);
        ui.refresh_autocomplete();
    }
}

async fn handle_key_event(
    ui: &mut UiState,
    app: &mut AppState,
    ui_tx: &mpsc::UnboundedSender<UiEvent>,
    active_cancel: &mut Option<CancellationToken>,
    key: KeyEvent,
) -> Result<()> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    let alt = key.modifiers.contains(KeyModifiers::ALT);

    // Ctrl+V paste support on Windows PowerShell/Terminal
    if ctrl && matches!(key.code, KeyCode::Char('v') | KeyCode::Char('V')) {
        if let Some(clip) = read_clipboard_text_opt() {
            handle_paste(ui, &clip);
        }
        return Ok(());
    }

    // Global Ctrl+C: cancel active execution without corrupting session or quitting
    if ctrl && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('C')) {
        if let Some(tok) = active_cancel.as_ref() {
            tok.cancel();
            ui.push_system("Cancelling active execution...", false);
            return Ok(());
        }
        if ui.is_busy {
            ui.is_busy = false;
            ui.agent_status = crate::ui::app::AgentStatus::Cancelled;
            ui.push_system("Cleared busy background status cleanly.", false);
            return Ok(());
        }
        if matches!(ui.dialog, Some(ActiveDialog::Approval(_))) {
            ui.resolve_approval(ApprovalDecision::DenyOnce);
            return Ok(());
        }
        if ui.dialog.is_some() {
            ui.close_dialog();
            return Ok(());
        }
        if !ui.editor_text().is_empty() {
            ui.clear_editor();
        } else {
            ui.should_quit = true;
        }
        return Ok(());
    }

    // Ctrl+P / Alt+P / F3 opens the palette and closes it when pressed again.
    if ((ctrl || alt) && matches!(key.code, KeyCode::Char('p') | KeyCode::Char('P')))
        || key.code == KeyCode::F(3)
    {
        if matches!(ui.dialog, Some(ActiveDialog::CommandPalette { .. })) {
            ui.close_dialog();
        } else if ui.dialog.is_none() {
            ui.dialog = Some(ActiveDialog::CommandPalette { selected: 0 });
        }
        return Ok(());
    }

    // Active Modal Dialog handles input first
    if ui.dialog.is_some() {
        let result = handle_dialog_key(ui, app, ui_tx, active_cancel, key).await;
        if ui.dialog.is_none() && !ui.approval_queue.is_empty() {
            ui.close_dialog();
        }
        return result;
    }

    // Global application shortcuts (include F-keys & Alt aliases for IDE/ConPTY terminals
    // that intercept Ctrl+P / Ctrl+N / Ctrl+M or strip Shift+Tab)
    if ((ctrl || alt) && matches!(key.code, KeyCode::Char('n') | KeyCode::Char('N')))
        || key.code == KeyCode::F(7)
    {
        create_new_session_into_ui(ui, app)?;
        return Ok(());
    }
    if ctrl && matches!(key.code, KeyCode::Char('l') | KeyCode::Char('L')) {
        if ui.is_busy {
            ui.push_system("Cannot clear while research is running (Ctrl+C to cancel first).", true);
        } else {
            ui.clear_view();
        }
        return Ok(());
    }
    if ((ctrl || alt) && matches!(key.code, KeyCode::Char('m') | KeyCode::Char('M')))
        || key.code == KeyCode::F(4)
    {
        if ui.is_busy {
            ui.push_system("Wait for the active operation or cancel it before changing models.", false);
        } else {
            open_model_or_connect_dialog(ui, app);
        }
        return Ok(());
    }
    if key.code == KeyCode::F(2) {
        ui.toggle_side_panel();
        return Ok(());
    }
    if (ctrl && matches!(key.code, KeyCode::Char('e') | KeyCode::Char('E')))
        || key.code == KeyCode::F(8)
    {
        ui.toggle_selected_activity();
        return Ok(());
    }
    if (ctrl && matches!(key.code, KeyCode::Char('r') | KeyCode::Char('R')))
        || key.code == KeyCode::F(9)
    {
        ui.show_reasoning = !ui.show_reasoning;
        return Ok(());
    }
    if key.code == KeyCode::BackTab
        || (key.code == KeyCode::Tab && shift)
        || (alt && matches!(key.code, KeyCode::Char('t') | KeyCode::Char('T')))
        || key.code == KeyCode::F(6)
    {
        ui.research_mode = ui.research_mode.toggle();
        return Ok(());
    }
    if key.code == KeyCode::Tab {
        if ui.focus == FocusPane::Input && !ui.autocomplete_items.is_empty() {
            ui.accept_autocomplete();
        } else {
            ui.cycle_focus();
        }
        return Ok(());
    }

    match ui.focus {
        FocusPane::SessionBar => {
            let max_idx = ui.recent_sessions.len();
            match key.code {
                KeyCode::Left | KeyCode::Char('h') => {
                    ui.session_bar_cursor = ui.session_bar_cursor.saturating_sub(1);
                }
                KeyCode::Right | KeyCode::Char('l') => {
                    ui.session_bar_cursor = (ui.session_bar_cursor + 1).min(max_idx);
                }
                KeyCode::Enter | KeyCode::Char(' ') => {
                    if ui.session_bar_cursor >= ui.recent_sessions.len() {
                        create_new_session_into_ui(ui, app)?;
                    } else if let Some(tab) = ui.recent_sessions.get(ui.session_bar_cursor).cloned() {
                        resume_session_into_ui(ui, app, &tab.id)?;
                    }
                    ui.focus = FocusPane::Input;
                }
                KeyCode::Esc => {
                    ui.focus = FocusPane::Input;
                }
                _ => {}
            }
        }
        FocusPane::ModelBadge => match key.code {
            KeyCode::Enter | KeyCode::Char('m') | KeyCode::Char('M') => {
                open_model_or_connect_dialog(ui, app);
                ui.focus = FocusPane::Input;
            }
            KeyCode::Char(' ') | KeyCode::Char('t') | KeyCode::Char('T') => {
                ui.research_mode = ui.research_mode.toggle();
            }
            KeyCode::Esc => {
                ui.focus = FocusPane::Input;
            }
            _ => {}
        },
        FocusPane::Conversation => match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                ui.auto_scroll = false;
                ui.conv_scroll = ui.conv_scroll.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                ui.conv_scroll = (ui.conv_scroll + 1).min(ui.conv_max_scroll);
                if ui.conv_scroll >= ui.conv_max_scroll {
                    ui.auto_scroll = true;
                }
            }
            KeyCode::PageUp => {
                ui.auto_scroll = false;
                ui.conv_scroll = ui.conv_scroll.saturating_sub(10);
            }
            KeyCode::PageDown => {
                ui.conv_scroll = (ui.conv_scroll + 10).min(ui.conv_max_scroll);
                if ui.conv_scroll >= ui.conv_max_scroll {
                    ui.auto_scroll = true;
                }
            }
            KeyCode::End | KeyCode::Char('G') => {
                ui.auto_scroll = true;
                ui.conv_scroll = ui.conv_max_scroll;
            }
            KeyCode::Home => {
                ui.auto_scroll = false;
                ui.conv_scroll = 0;
            }
            KeyCode::Esc => {
                ui.focus = FocusPane::Input;
            }
            _ => {}
        },
        FocusPane::Activity => match key.code {
            KeyCode::Up | KeyCode::Char('k') => ui.select_activity_delta(-1),
            KeyCode::Down | KeyCode::Char('j') => ui.select_activity_delta(1),
            KeyCode::PageUp => ui.scroll_activity_delta(-8),
            KeyCode::PageDown => ui.scroll_activity_delta(8),
            KeyCode::Enter | KeyCode::Char(' ') => {
                ui.toggle_selected_activity();
            }
            KeyCode::Esc => {
                ui.focus = FocusPane::Input;
            }
            _ => {}
        },
        FocusPane::Plan => match key.code {
            KeyCode::Up | KeyCode::Char('k') => ui.scroll_plan_delta(-1),
            KeyCode::Down | KeyCode::Char('j') => ui.scroll_plan_delta(1),
            KeyCode::PageUp => ui.scroll_plan_delta(-8),
            KeyCode::PageDown => ui.scroll_plan_delta(8),
            KeyCode::Home => ui.plan_scroll = 0,
            KeyCode::End => ui.plan_scroll = ui.plan_max_scroll,
            KeyCode::Esc => ui.focus = FocusPane::Input,
            _ => {}
        },
        FocusPane::Input => {
            if key.code == KeyCode::PageUp {
                ui.scroll_conversation_delta(-8);
                return Ok(());
            }
            if key.code == KeyCode::PageDown {
                ui.scroll_conversation_delta(8);
                return Ok(());
            }
            if ctrl && key.code == KeyCode::Up {
                ui.scroll_conversation_delta(-2);
                return Ok(());
            }
            if ctrl && key.code == KeyCode::Down {
                ui.scroll_conversation_delta(2);
                return Ok(());
            }
            if ctrl && key.code == KeyCode::Home {
                ui.auto_scroll = false;
                ui.conv_scroll = 0;
                return Ok(());
            }
            if ctrl && key.code == KeyCode::End {
                ui.auto_scroll = true;
                ui.conv_scroll = ui.conv_max_scroll;
                return Ok(());
            }
            if alt && key.code == KeyCode::Up {
                ui.select_activity_delta(-1);
                return Ok(());
            }
            if alt && key.code == KeyCode::Down {
                ui.select_activity_delta(1);
                return Ok(());
            }

            // Shift+Enter / Alt+Enter / Ctrl+J inserts newline
            if (key.code == KeyCode::Enter && (shift || alt))
                || (ctrl && matches!(key.code, KeyCode::Char('j') | KeyCode::Char('J')))
            {
                ui.editor.insert_newline();
                ui.refresh_autocomplete();
                return Ok(());
            }

            // Plain Enter submits prompt or completes partial slash command
            if key.code == KeyCode::Enter {
                let raw = ui.editor_text();
                let trimmed = raw.trim().to_string();
                if trimmed.is_empty() {
                    return Ok(());
                }
                if !ui.autocomplete_items.is_empty()
                    && trimmed.starts_with('/')
                    && !trimmed.contains(' ')
                    && !SLASH_COMMANDS.iter().any(|c| c.name == trimmed)
                {
                    ui.accept_autocomplete();
                    return Ok(());
                }
                ui.record_prompt_history(&trimmed);
                submit_input(ui, app, ui_tx, active_cancel, &trimmed).await?;
                ui.clear_editor();
                return Ok(());
            }

            if key.code == KeyCode::Up {
                if !ui.autocomplete_items.is_empty() {
                    if ui.autocomplete_idx > 0 {
                        ui.autocomplete_idx -= 1;
                    } else {
                        ui.autocomplete_idx = ui.autocomplete_items.len() - 1;
                    }
                    return Ok(());
                }
                if ui.editor.cursor().0 == 0 {
                    ui.history_prev();
                    return Ok(());
                }
            }
            if key.code == KeyCode::Down {
                if !ui.autocomplete_items.is_empty() {
                    ui.autocomplete_idx =
                        (ui.autocomplete_idx + 1) % ui.autocomplete_items.len();
                    return Ok(());
                }
                if ui.editor.cursor().0 + 1 >= ui.editor.lines().len() {
                    ui.history_next();
                    return Ok(());
                }
            }

            // Forward typing/editing keys cleanly into tui-textarea
            let input = crossterm_key_to_tui_input(key);
            ui.editor.input(input);
            ui.refresh_autocomplete();
        }
    }

    Ok(())
}

async fn handle_dialog_key(
    ui: &mut UiState,
    app: &mut AppState,
    ui_tx: &mpsc::UnboundedSender<UiEvent>,
    active_cancel: &mut Option<CancellationToken>,
    key: KeyEvent,
) -> Result<()> {
    let mut dialog = match ui.dialog.take() {
        Some(d) => d,
        None => return Ok(()),
    };

    match &mut dialog {
        ActiveDialog::Approval(_) => {
            ui.dialog = Some(dialog);
            match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    ui.resolve_approval(ApprovalDecision::ApproveOnce);
                }
                KeyCode::Char('a') | KeyCode::Char('A') => {
                    let sensitive = matches!(
                        &ui.dialog,
                        Some(ActiveDialog::Approval(p)) if p.request.sensitive
                    );
                    if sensitive {
                        ui.resolve_approval(ApprovalDecision::ApproveOnce);
                    } else {
                        ui.resolve_approval(ApprovalDecision::ApproveForSession);
                    }
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    ui.resolve_approval(ApprovalDecision::DenyOnce);
                }
                _ => {}
            }
            return Ok(());
        }
        ActiveDialog::CommandPalette { selected } => match key.code {
            KeyCode::Esc => return Ok(()),
            KeyCode::Up | KeyCode::Char('k') => {
                *selected = selected.saturating_sub(1);
                ui.dialog = Some(dialog);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                *selected = (*selected + 1).min(SLASH_COMMANDS.len().saturating_sub(1));
                ui.dialog = Some(dialog);
            }
            KeyCode::Enter => {
                let cmd = &SLASH_COMMANDS[*selected];
                if cmd.usage.contains('[') || cmd.usage.contains('<') {
                    // Commands taking arguments populate editor ready to type
                    if cmd.name == "/connect"
                        || cmd.name == "/model"
                        || cmd.name == "/models"
                        || cmd.name == "/sessions"
                        || cmd.name == "/new"
                        || cmd.name == "/sources"
                        || cmd.name == "/verify"
                        || cmd.name == "/themes"
                        || cmd.name == "/export"
                        || cmd.name == "/status"
                        || cmd.name == "/clear"
                    {
                        let mut dummy_cancel = None;
                        submit_input(ui, app, ui_tx, &mut dummy_cancel, cmd.name).await?;
                    } else {
                        ui.set_editor_text(&format!("{} ", cmd.name));
                        ui.focus = FocusPane::Input;
                    }
                } else {
                    let mut dummy_cancel = None;
                    submit_input(ui, app, ui_tx, &mut dummy_cancel, cmd.name).await?;
                }
            }
            _ => {
                ui.dialog = Some(dialog);
            }
        },
        ActiveDialog::ModelPicker {
            provider_id,
            models,
            selected,
            ..
        } => match key.code {
            KeyCode::Esc => return Ok(()),
            KeyCode::Up | KeyCode::Char('k') => {
                *selected = selected.saturating_sub(1);
                ui.dialog = Some(dialog);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if !models.is_empty() {
                    *selected = (*selected + 1).min(models.len() - 1);
                }
                ui.dialog = Some(dialog);
            }
            KeyCode::Char('d') | KeyCode::Char('D') => {
                let pid = provider_id.clone();
                let already_discovering = matches!(dialog, ActiveDialog::ModelPicker { discovering: true, .. });
                if already_discovering {
                    ui.dialog = Some(dialog);
                    return Ok(());
                }
                let Some(cancel) = begin_background_operation(ui, active_cancel) else {
                    ui.dialog = Some(dialog);
                    return Ok(());
                };
                if let Some(cfg) = app.registry.get_provider(&pid).cloned() {
                    let gw = app.gateway.clone();
                    let vault = app.vault.clone();
                    let tx = ui_tx.clone();
                    if let ActiveDialog::ModelPicker {
                        discovering, ..
                    } = &mut dialog
                    {
                        *discovering = true;
                    }
                    ui.dialog = Some(dialog);
                    tokio::spawn(async move {
                        match gw.discover_models(&cfg, &vault, cancel).await {
                            Ok(list) => {
                                let _ = tx.send(UiEvent::ModelsDiscovered {
                                    provider_id: pid,
                                    models: list,
                                });
                            }
                            Err(e) => {
                                let _ = tx.send(UiEvent::ModelsDiscoveryFailed {
                                    provider_id: pid,
                                    error: e.to_string(),
                                });
                            }
                        }
                    });
                } else {
                    *active_cancel = None;
                    ui.is_busy = false;
                    ui.agent_status = crate::ui::app::AgentStatus::Idle;
                    ui.push_system(format!("Provider '{pid}' not found."), true);
                    ui.dialog = Some(dialog);
                }
            }
            KeyCode::Enter => {
                if let Some(m) = models.get(*selected) {
                    let pid = provider_id.clone();
                    let mid = m.id.clone();
                    apply_model_selection(ui, app, &pid, &mid)?;
                }
                ui.close_dialog();
            }
            _ => {
                ui.dialog = Some(dialog);
            }
        },
        ActiveDialog::SessionPicker { sessions, selected } => match key.code {
            KeyCode::Esc => return Ok(()),
            KeyCode::Up | KeyCode::Char('k') => {
                *selected = selected.saturating_sub(1);
                ui.dialog = Some(dialog);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if !sessions.is_empty() {
                    *selected = (*selected + 1).min(sessions.len() - 1);
                }
                ui.dialog = Some(dialog);
            }
            KeyCode::Enter => {
                if let Some(chosen) = sessions.get(*selected).cloned() {
                    resume_session_into_ui(ui, app, &chosen.id)?;
                }
                ui.close_dialog();
            }
            _ => {
                ui.dialog = Some(dialog);
            }
        },
        ActiveDialog::SourcesViewer { scroll, .. } => match key.code {
            KeyCode::Esc | KeyCode::Enter => return Ok(()),
            KeyCode::Up | KeyCode::Char('k') => {
                *scroll = scroll.saturating_sub(1);
                ui.dialog = Some(dialog);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                *scroll = scroll.saturating_add(1);
                ui.dialog = Some(dialog);
            }
            KeyCode::PageUp => {
                *scroll = scroll.saturating_sub(10);
                ui.dialog = Some(dialog);
            }
            KeyCode::PageDown => {
                *scroll = scroll.saturating_add(10);
                ui.dialog = Some(dialog);
            }
            _ => {
                ui.dialog = Some(dialog);
            }
        },
        ActiveDialog::ThemePicker { selected } => {
            let themes = ThemeKind::all();
            match key.code {
                KeyCode::Esc => return Ok(()),
                KeyCode::Up | KeyCode::Char('k') => {
                    *selected = selected.saturating_sub(1);
                    ui.dialog = Some(dialog);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    *selected = (*selected + 1).min(themes.len() - 1);
                    ui.dialog = Some(dialog);
                }
                KeyCode::Enter => {
                    let chosen = themes[*selected];
                    ui.set_theme(chosen);
                    let msg = format!("Switched theme to '{}'.", chosen.name());
                    if ui.is_welcome_screen() {
                        ui.set_notice(msg, false);
                    } else {
                        ui.push_system(msg, false);
                    }
                }
                _ => {
                    ui.dialog = Some(dialog);
                }
            }
        }
        ActiveDialog::ConnectWizard(step) => {
            return handle_connect_wizard_key(ui, app, ui_tx, active_cancel, step, key).await;
        }
    }
    Ok(())
}

async fn handle_connect_wizard_key(
    ui: &mut UiState,
    app: &mut AppState,
    ui_tx: &mpsc::UnboundedSender<UiEvent>,
    active_cancel: &mut Option<CancellationToken>,
    step: &mut ConnectStep,
    key: KeyEvent,
) -> Result<()> {
    if key.code == KeyCode::Esc {
        ui.dialog = None;
        return Ok(());
    }

    match step {
        ConnectStep::SelectKind { selected } => {
            let kinds = ProviderKind::all();
            match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    *selected = selected.saturating_sub(1);
                    ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    *selected = (*selected + 1).min(kinds.len() - 1);
                    ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                }
                KeyCode::Enter => {
                    let kind = kinds[*selected];
                    ui.dialog = Some(ActiveDialog::ConnectWizard(ConnectStep::ConfigureEndpoint {
                        kind,
                        profile_id: kind.id_str().to_string(),
                        protocol: kind.default_protocol(),
                        base_url: kind.default_base_url().to_string(),
                        env_var: kind.default_env_var().to_string(),
                        active_field: 0,
                    }));
                }
                _ => {
                    ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                }
            }
        }
        ConnectStep::ConfigureEndpoint {
            kind,
            profile_id,
            protocol,
            base_url,
            env_var,
            active_field,
        } => {
            match key.code {
                KeyCode::Up | KeyCode::BackTab => {
                    *active_field = active_field.saturating_sub(1);
                    ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                }
                KeyCode::Down | KeyCode::Tab => {
                    *active_field = (*active_field + 1).min(3);
                    ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                }
                KeyCode::Left if *active_field == 1 => {
                    let all = ApiProtocol::all();
                    let pos = all.iter().position(|p| p == protocol).unwrap_or(0);
                    *protocol = all[(pos + all.len() - 1) % all.len()];
                    ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                }
                KeyCode::Right if *active_field == 1 => {
                    let all = ApiProtocol::all();
                    let pos = all.iter().position(|p| p == protocol).unwrap_or(0);
                    *protocol = all[(pos + 1) % all.len()];
                    ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                }
                KeyCode::Backspace => {
                    match *active_field {
                        0 => {
                            profile_id.pop();
                        }
                        2 => {
                            base_url.pop();
                        }
                        3 => {
                            env_var.pop();
                        }
                        _ => {}
                    }
                    ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                }
                KeyCode::Char(c) => {
                    match *active_field {
                        0 => profile_id.push(c.to_ascii_lowercase()),
                        2 => base_url.push(c),
                        3 => env_var.push(c),
                        _ => {}
                    }
                    ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                }
                KeyCode::Enter => {
                    let clean_id = if profile_id.trim().is_empty() {
                        kind.id_str().to_string()
                    } else {
                        profile_id.trim().to_ascii_lowercase()
                    };
                    let clean_base = if base_url.trim().is_empty() {
                        kind.default_base_url().to_string()
                    } else {
                        base_url.trim().to_string()
                    };
                    let clean_env = if env_var.trim().is_empty() {
                        kind.default_env_var().to_string()
                    } else {
                        env_var.trim().to_string()
                    };
                    ui.dialog = Some(ActiveDialog::ConnectWizard(ConnectStep::EnterApiKey {
                        kind: *kind,
                        profile_id: clean_id,
                        protocol: *protocol,
                        base_url: clean_base,
                        env_var: clean_env,
                        api_key: String::new(),
                    }));
                }
                _ => {
                    ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                }
            }
        }
        ConnectStep::EnterApiKey {
            kind,
            profile_id,
            protocol,
            base_url,
            env_var,
            api_key,
        } => match key.code {
            KeyCode::Backspace => {
                api_key.pop();
                ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
            }
            KeyCode::Char(c) => {
                api_key.push(c);
                ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
            }
            KeyCode::Enter => {
                let pid = profile_id.clone();
                let cfg = app.registry.add_or_update_provider(
                    &pid,
                    *kind,
                    Some(*protocol),
                    Some(base_url.clone()),
                    Some(kind.display_name().to_string()),
                    Some(env_var.clone()),
                )?;
                if !api_key.trim().is_empty() {
                    app.vault
                        .set_credential(&cfg.id, &SecretString::from(api_key.trim().to_string()))?;
                }
                app.active_provider = Some(cfg.id.clone());
                app.active_model = None;
                app.store.update_session_model(&app.active_session.id, Some(&cfg.id), None)?;
                ui.provider_id = Some(cfg.id.clone());
                ui.model_id = None;
                ui.connection_status = resolve_connection_badge(app);
                refresh_model_meta(ui, app);

                let Some(cancel) = begin_background_operation(ui, active_cancel) else {
                    ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                    return Ok(());
                };
                ui.dialog = Some(ActiveDialog::ConnectWizard(ConnectStep::Testing {
                    profile_id: cfg.id.clone(),
                }));

                let gw = app.gateway.clone();
                let vault = app.vault.clone();
                let tx = ui_tx.clone();
                tokio::spawn(async move {
                    match gw.test_provider(&cfg, &vault, None, cancel.clone()).await {
                        Ok(msg) => {
                            let discovered = gw
                                .discover_models(&cfg, &vault, cancel)
                                .await
                                .unwrap_or_default();
                            let _ = tx.send(UiEvent::ProviderTested {
                                provider_id: cfg.id,
                                ok: true,
                                message: msg,
                                discovered,
                            });
                        }
                        Err(e) => {
                            let _ = tx.send(UiEvent::ProviderTested {
                                provider_id: cfg.id,
                                ok: false,
                                message: e.to_string(),
                                discovered: Vec::new(),
                            });
                        }
                    }
                });
            }
            _ => {
                ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
            }
        },
        ConnectStep::Testing { .. } => {
            ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
        }
        ConnectStep::PickDefaultModel {
            profile_id,
            models,
            selected,
            manual_input,
            entering_manual,
        } => {
            if key.code == KeyCode::Char('m') && (!*entering_manual || manual_input.is_empty()) {
                *entering_manual = !*entering_manual;
                ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                return Ok(());
            }
            if *entering_manual || models.is_empty() {
                match key.code {
                    KeyCode::Backspace => {
                        manual_input.pop();
                        ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                    }
                    KeyCode::Char(c) => {
                        manual_input.push(c);
                        ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                    }
                    KeyCode::Enter => {
                        let mid = manual_input.trim().to_string();
                        if !mid.is_empty() {
                            app.registry.add_manual_model(profile_id, &mid, None, None)?;
                            apply_model_selection(ui, app, profile_id, &mid)?;
                        }
                    }
                    _ => {
                        ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                    }
                }
            } else {
                let capped = models.len().min(20);
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        *selected = selected.saturating_sub(1);
                        ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        if capped > 0 {
                            *selected = (*selected + 1).min(capped - 1);
                        }
                        ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                    }
                    KeyCode::Enter => {
                        app.registry.merge_discovered_models(profile_id, models.clone())?;
                        if let Some(m) = models.get(*selected) {
                            apply_model_selection(ui, app, profile_id, &m.id)?;
                        }
                    }
                    _ => {
                        ui.dialog = Some(ActiveDialog::ConnectWizard(step.clone()));
                    }
                }
            }
        }
    }
    Ok(())
}

fn begin_background_operation(
    ui: &mut UiState,
    active_cancel: &mut Option<CancellationToken>,
) -> Option<CancellationToken> {
    if ui.is_busy || active_cancel.is_some() {
        ui.push_system("Another operation is already running. Wait or press Ctrl+C to cancel it.", false);
        return None;
    }
    let cancel = CancellationToken::new();
    *active_cancel = Some(cancel.clone());
    ui.is_busy = true;
    ui.agent_status = crate::ui::app::AgentStatus::Thinking;
    Some(cancel)
}

fn apply_model_selection(
    ui: &mut UiState,
    app: &mut AppState,
    provider_id: &str,
    model_id: &str,
) -> Result<()> {
    app.registry.set_default_model(provider_id, model_id)?;
    app.store.update_session_model(
        &app.active_session.id,
        Some(provider_id),
        Some(model_id),
    )?;
    app.active_provider = Some(provider_id.to_string());
    app.active_model = Some(model_id.to_string());
    app.active_session.provider_id = app.active_provider.clone();
    app.active_session.model_id = app.active_model.clone();
    ui.provider_id = Some(provider_id.to_string());
    ui.model_id = Some(model_id.to_string());
    ui.connection_status = resolve_connection_badge(app);
    refresh_model_meta(ui, app);
    let _ = refresh_recent_sessions(ui, app);
    let msg = format!("Active model switched to {provider_id}/{model_id} (session preserved).");
    if ui.is_welcome_screen() {
        ui.set_notice(msg, false);
    } else {
        ui.push_system(msg, false);
    }
    Ok(())
}

fn resume_session_into_ui(ui: &mut UiState, app: &mut AppState, session_prefix: &str) -> Result<()> {
    if ui.is_busy {
        ui.push_system("Cancel the active operation before switching sessions.", true);
        return Ok(());
    }
    let loaded = app.store.get_session(session_prefix)?;
    let runtime = app.build_runtime();
    let rec = runtime.recover_session(&loaded.id)?;
    let refreshed = app.store.get_session(&loaded.id)?;
    if let Some(p) = refreshed.provider_id.clone() {
        app.active_provider = Some(p);
    }
    if let Some(m) = refreshed.model_id.clone() {
        app.active_model = Some(m);
    }
    app.active_session = refreshed;
    hydrate_ui_from_session(ui, app)?;
    if rec.repaired_dangling_tools > 0 {
        let msg = format!(
            "Resumed session {} and repaired {} interrupted tool call(s).",
            &app.active_session.id[..8],
            rec.repaired_dangling_tools
        );
        if ui.is_welcome_screen() {
            ui.set_notice(msg, false);
        } else {
            ui.push_system(msg, false);
        }
    } else {
        let msg = format!("Resumed '{}'.", ui.session_title);
        if ui.is_welcome_screen() {
            ui.set_notice(msg, false);
        } else {
            ui.push_system(msg, false);
        }
    }
    Ok(())
}

async fn submit_input(
    ui: &mut UiState,
    app: &mut AppState,
    ui_tx: &mpsc::UnboundedSender<UiEvent>,
    active_cancel: &mut Option<CancellationToken>,
    trimmed: &str,
) -> Result<()> {
    if !trimmed.starts_with('/') {
        return launch_agent_run(ui, app, ui_tx, active_cancel, trimmed, false);
    }

    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let cmd = parts.next().unwrap_or("");
    let arg = parts.next().unwrap_or("").trim();

    match cmd {
        "/help" | "/?" => {
            ui.dialog = Some(ActiveDialog::CommandPalette { selected: 0 });
        }
        "/quit" | "/exit" => {
            ui.should_quit = true;
        }
        "/clear" => {
            if ui.is_busy {
                ui.push_system("Cannot clear while research is running (Ctrl+C to cancel first).", true);
            } else {
                ui.clear_view();
            }
        }
        "/themes" => {
            let idx = ThemeKind::all()
                .iter()
                .position(|k| *k == ui.theme_kind)
                .unwrap_or(0);
            ui.dialog = Some(ActiveDialog::ThemePicker { selected: idx });
        }
        "/connect" => {
            if ui.is_busy {
                ui.push_system("Wait for the active operation or cancel it before changing providers.", false);
                return Ok(());
            }
            let mut sub = arg.split_whitespace();
            match sub.next() {
                None => {
                    ui.dialog = Some(ActiveDialog::ConnectWizard(ConnectStep::SelectKind {
                        selected: 0,
                    }));
                }
                Some("add") => {
                    let kind = sub.next().and_then(ProviderKind::from_str_loose);
                    if let Some(k) = kind {
                        let idx = ProviderKind::all()
                            .iter()
                            .position(|x| *x == k)
                            .unwrap_or(0);
                        ui.dialog = Some(ActiveDialog::ConnectWizard(ConnectStep::SelectKind {
                            selected: idx,
                        }));
                    } else {
                        ui.dialog = Some(ActiveDialog::ConnectWizard(ConnectStep::SelectKind {
                            selected: 0,
                        }));
                    }
                }
                Some("list") => {
                    let list = app.registry.list_providers();
                    if list.is_empty() {
                        ui.push_system("No providers configured yet. Run `/connect`.", false);
                    } else {
                        let mut msg = String::from("Configured providers:");
                        for p in list {
                            let cred = match app
                                .vault
                                .resolve_credential(&p.id, p.env_var_name.as_deref())
                            {
                                Ok(Some((_, CredentialSource::EncryptedVault))) => "vault",
                                Ok(Some((_, CredentialSource::EnvironmentVariable(_)))) => "env",
                                Ok(None) if !p.requires_api_key => "local",
                                _ => "missing-key",
                            };
                            msg.push_str(&format!(
                                "\n- {} [{}] model={} auth={cred}",
                                p.id,
                                p.display_name,
                                p.default_model.as_deref().unwrap_or("-")
                            ));
                        }
                        ui.push_system(msg, false);
                    }
                }
                Some("remove") => {
                    let id = sub.next().unwrap_or("");
                    if id.is_empty() {
                        ui.push_system("Usage: /connect remove <provider_id>", false);
                    } else {
                        let kr = app.vault.remove_credential(id)?;
                        let pr = app.registry.remove_provider(id)?;
                        if app.active_provider.as_deref() == Some(id) {
                            app.active_provider =
                                app.registry.default_provider_id().map(String::from);
                            app.active_model = app
                                .active_provider
                                .as_deref()
                                .and_then(|pid| app.registry.get_provider(pid))
                                .and_then(|p| p.default_model.clone());
                            app.store.update_session_model(
                                &app.active_session.id,
                                app.active_provider.as_deref(),
                                app.active_model.as_deref(),
                            )?;
                            app.active_session.provider_id = app.active_provider.clone();
                            app.active_session.model_id = app.active_model.clone();
                            ui.provider_id = app.active_provider.clone();
                            ui.model_id = app.active_model.clone();
                            ui.connection_status = resolve_connection_badge(app);
                            refresh_model_meta(ui, app);
                        }
                        ui.push_system(
                            format!("Removed provider '{id}' (config={pr}, credential={kr})."),
                            false,
                        );
                    }
                }
                Some("test") => {
                    let id = sub
                        .next()
                        .map(String::from)
                        .or_else(|| app.active_provider.clone())
                        .unwrap_or_default();
                    if let Some(cfg) = app.registry.get_provider(&id).cloned() {
                        let Some(cancel) = begin_background_operation(ui, active_cancel) else {
                            return Ok(());
                        };
                        let gw = app.gateway.clone();
                        let vault = app.vault.clone();
                        let tx = ui_tx.clone();
                        tokio::spawn(async move {
                            match gw.test_provider(&cfg, &vault, None, cancel).await {
                                Ok(msg) => {
                                    let _ = tx.send(UiEvent::ProviderTested {
                                        provider_id: id,
                                        ok: true,
                                        message: msg,
                                        discovered: Vec::new(),
                                    });
                                }
                                Err(e) => {
                                    let _ = tx.send(UiEvent::ProviderTested {
                                        provider_id: id,
                                        ok: false,
                                        message: e.to_string(),
                                        discovered: Vec::new(),
                                    });
                                }
                            }
                        });
                    } else {
                        ui.push_system(format!("Provider '{id}' not found."), true);
                    }
                }
                _ => {
                    ui.push_system("Usage: /connect [list | add [kind] | test [id] | remove <id>]", false);
                }
            }
        }
        "/models" => {
            if ui.is_busy {
                ui.push_system("Wait for the active operation or cancel it before changing models.", false);
                return Ok(());
            }
            let Some(pid) = app.active_provider.clone() else {
                ui.push_system("No active provider. Run /connect first.", true);
                return Ok(());
            };
            let mut sub = arg.split_whitespace();
            match sub.next() {
                Some("discover") => {
                    if let Some(cfg) = app.registry.get_provider(&pid).cloned() {
                        let Some(cancel) = begin_background_operation(ui, active_cancel) else {
                            return Ok(());
                        };
                        let gw = app.gateway.clone();
                        let vault = app.vault.clone();
                        let tx = ui_tx.clone();
                        let models = cfg.models.clone();
                        ui.dialog = Some(ActiveDialog::ModelPicker {
                            provider_id: pid.clone(),
                            models,
                            selected: 0,
                            discovering: true,
                        });
                        tokio::spawn(async move {
                            match gw.discover_models(&cfg, &vault, cancel).await {
                                Ok(list) => {
                                    let _ = tx.send(UiEvent::ModelsDiscovered {
                                        provider_id: pid,
                                        models: list,
                                    });
                                }
                                Err(e) => {
                                    let _ = tx.send(UiEvent::ModelsDiscoveryFailed {
                                        provider_id: pid,
                                        error: e.to_string(),
                                    });
                                }
                            }
                        });
                    }
                }
                Some("add") => {
                    let mid = sub.next().unwrap_or("");
                    if mid.is_empty() {
                        ui.push_system("Usage: /models add <model_id>", false);
                    } else {
                        let d = app.registry.add_manual_model(&pid, mid, None, None)?;
                        ui.push_system(format!("Added manual model '{}' to '{pid}'.", d.id), false);
                    }
                }
                _ => {
                    let models = app
                        .registry
                        .get_provider(&pid)
                        .map(|p| p.models.clone())
                        .unwrap_or_default();
                    let sel = app
                        .active_model
                        .as_deref()
                        .and_then(|mid| models.iter().position(|m| m.id == mid))
                        .unwrap_or(0);
                    ui.dialog = Some(ActiveDialog::ModelPicker {
                        provider_id: pid,
                        models,
                        selected: sel,
                        discovering: false,
                    });
                }
            }
        }
        "/model" => {
            if ui.is_busy {
                ui.push_system("Wait for the active operation or cancel it before changing models.", false);
                return Ok(());
            }
            if arg.is_empty() {
                if let Some(pid) = app.active_provider.clone() {
                    let models = app
                        .registry
                        .get_provider(&pid)
                        .map(|p| p.models.clone())
                        .unwrap_or_default();
                    let sel = app
                        .active_model
                        .as_deref()
                        .and_then(|mid| models.iter().position(|m| m.id == mid))
                        .unwrap_or(0);
                    ui.dialog = Some(ActiveDialog::ModelPicker {
                        provider_id: pid,
                        models,
                        selected: sel,
                        discovering: false,
                    });
                } else {
                    ui.push_system("No active provider. Run /connect first.", true);
                }
            } else {
                match handle_model_switch(app, arg) {
                    Ok(()) => {
                        ui.provider_id = app.active_provider.clone();
                        ui.model_id = app.active_model.clone();
                        ui.connection_status = resolve_connection_badge(app);
                        refresh_model_meta(ui, app);
                        let msg = format!(
                            "Switched to {}/{} (session state preserved).",
                            ui.provider_id.as_deref().unwrap_or("-"),
                            ui.model_id.as_deref().unwrap_or("-")
                        );
                        if ui.is_welcome_screen() {
                            ui.set_notice(msg, false);
                        } else {
                            ui.push_system(msg, false);
                        }
                    }
                    Err(e) => {
                        if ui.is_welcome_screen() {
                            ui.set_notice(e.to_string(), true);
                        } else {
                            ui.push_system(e.to_string(), true);
                        }
                    }
                }
            }
        }
        "/new" => {
            create_new_session_into_ui(ui, app)?;
        }
        "/sessions" => {
            let sessions = app.store.list_sessions(30)?;
            let sel = sessions
                .iter()
                .position(|s| s.id == app.active_session.id)
                .unwrap_or(0);
            ui.dialog = Some(ActiveDialog::SessionPicker {
                sessions,
                selected: sel,
            });
        }
        "/resume" => {
            if arg.is_empty() {
                let sessions = app.store.list_sessions(30)?;
                ui.dialog = Some(ActiveDialog::SessionPicker {
                    sessions,
                    selected: 0,
                });
            } else if let Err(e) = resume_session_into_ui(ui, app, arg) {
                ui.push_system(format!("Resume failed: {e}"), true);
            }
        }
        "/recover" => {
            if let Err(e) = resume_session_into_ui(ui, app, &app.active_session.id.clone()) {
                ui.push_system(format!("Recovery failed: {e}"), true);
            }
        }
        "/cancel" => {
            if let Some(tok) = active_cancel.as_ref() {
                tok.cancel();
            } else {
                app.store.update_session_status(
                    &app.active_session.id,
                    saptri_core::SessionStatus::Cancelled,
                )?;
                ui.agent_status = crate::ui::app::AgentStatus::Cancelled;
                ui.push_system("Active session marked cancelled.", false);
            }
        }
        "/plan" => {
            if arg.is_empty() {
                if let Some(plan) = app.store.load_plan(&app.active_session.id)? {
                    ui.plan = Some(plan.clone());
                    let steps = plan
                        .steps
                        .iter()
                        .enumerate()
                        .map(|(i, s)| format!("{}. [{}] {}", i + 1, s.status, s.title))
                        .collect::<Vec<_>>()
                        .join("\n");
                    ui.push_system(format!("Active Research Plan — {}\n{steps}", plan.goal), false);
                } else {
                    ui.push_system("No plan in this session. Usage: /plan <research goal>", false);
                }
            } else {
                let (Some(pid), Some(mid)) = (app.active_provider.clone(), app.active_model.clone()) else {
                    ui.push_system("Configure provider & model first via /connect.", true);
                    return Ok(());
                };
                let Some(cancel) = begin_background_operation(ui, active_cancel) else {
                    return Ok(());
                };
                let runtime = app.build_runtime();
                let sid = app.active_session.id.clone();
                let reg = app.registry.clone();
                let vault = app.vault.clone();
                let goal = arg.to_string();
                let tx = ui_tx.clone();
                tokio::spawn(async move {
                    let res = runtime
                        .generate_plan(&sid, &goal, &reg, &vault, &pid, &mid, cancel)
                        .await
                        .map_err(|e| e.to_string());
                    let _ = tx.send(UiEvent::PlanGenerated(res));
                });
            }
        }
        "/research" => {
            if arg.is_empty() {
                ui.push_system("Usage: /research <topic or question>", false);
            } else {
                launch_agent_run(ui, app, ui_tx, active_cancel, arg, true)?;
            }
        }
        "/sources" => {
            let sources = app.store.list_sources(&app.active_session.id)?;
            let findings = app.store.list_findings(&app.active_session.id)?;
            ui.source_count = sources.len();
            ui.dialog = Some(ActiveDialog::SourcesViewer {
                sources,
                findings,
                verification: None,
                scroll: 0,
            });
        }
        "/verify" => {
            let sources = app.store.list_sources(&app.active_session.id)?;
            let findings = app.store.list_findings(&app.active_session.id)?;
            let rep = app
                .build_runtime()
                .verify_session_findings(&app.active_session.id)?;
            ui.push_system(
                format!(
                    "Verification Audit: {}/{} corroborated, {} weak, {} unverified.",
                    rep.corroborated, rep.total_findings, rep.weak_citation, rep.unverified
                ),
                false,
            );
            ui.dialog = Some(ActiveDialog::SourcesViewer {
                sources,
                findings,
                verification: Some(rep),
                scroll: 0,
            });
        }
        "/export" => {
            let path = app
                .build_runtime()
                .export_session_markdown(&app.active_session.id)?;
            ui.push_system(format!("Exported session report to {}", path.display()), false);
        }
        "/report" => {
            let name = if arg.is_empty() { None } else { Some(arg) };
            let path = app.build_runtime().generate_structured_report(
                &app.active_session.id,
                false,
                name,
            )?;
            ui.push_system(format!("Generated structured report at {}", path.display()), false);
        }
        "/status" => {
            let usage = app.store.session_token_totals(&app.active_session.id)?;
            let sources = app.store.list_sources(&app.active_session.id)?;
            let findings = app.store.list_findings(&app.active_session.id)?;
            let worker = app.tools.worker_label();
            let pols = app
                .tools
                .list_summary()
                .into_iter()
                .map(|(n, p, _)| format!("{n}:{}", crate::ui::app::policy_badge(p)))
                .collect::<Vec<_>>()
                .join(", ");
            let txt = format!(
                "Session {} ({}) | Sources: {} | Findings: {} | Tokens: {} ({} in / {} out)\nCrawl worker: {}\nPolicies: {}",
                &app.active_session.id[..8],
                app.active_session.title,
                sources.len(),
                findings.len(),
                usage.total_tokens,
                usage.input_tokens,
                usage.output_tokens,
                worker,
                pols
            );
            ui.push_system(txt, false);
        }
        "/config" => {
            match handle_config(app, arg) {
                Ok(()) => {
                    ui.push_system("Workspace configuration updated cleanly.", false);
                }
                Err(e) => ui.push_system(format!("Config error: {e}"), true),
            }
        }
        "/mcp" => {
            if let Err(e) = handle_mcp(app, arg).await {
                ui.push_system(format!("MCP error: {e}"), true);
            } else {
                ui.push_system("MCP command completed.", false);
            }
        }
        _ => {
            ui.push_system(
                format!("Unknown command '{cmd}'. Press Ctrl+P or type /help."),
                true,
            );
        }
    }
    Ok(())
}

fn launch_agent_run(
    ui: &mut UiState,
    app: &mut AppState,
    ui_tx: &mpsc::UnboundedSender<UiEvent>,
    active_cancel: &mut Option<CancellationToken>,
    prompt: &str,
    autonomous_plan: bool,
) -> Result<()> {
    if ui.is_busy || active_cancel.is_some() {
        ui.push_system(
            "An agent turn is already running. Wait for completion or press Ctrl+C to cancel.",
            false,
        );
        return Ok(());
    }
    let Some(pid) = app.active_provider.clone() else {
        ui.push_system(
            "No provider selected. Run /connect to add BYOK credentials first.",
            true,
        );
        return Ok(());
    };
    let Some(mid) = app.active_model.clone() else {
        ui.push_system(
            "No model selected. Run /models or /model <model_id> first.",
            true,
        );
        return Ok(());
    };

    ui.apply_ui_event(UiEvent::UserMessage(prompt.to_string()));
    if app.active_session.title == "New Research Session" || app.active_session.title.is_empty() {
        let short: String = prompt.chars().take(60).collect();
        let clean = clean_session_title(&short);
        app.active_session.title = clean.clone();
        ui.session_title = clean.clone();
        for tab in &mut ui.recent_sessions {
            if tab.is_active {
                tab.title = clean.clone();
            }
        }
    }
    ui.is_busy = true;
    ui.agent_status = crate::ui::app::AgentStatus::Thinking;

    let cancel = CancellationToken::new();
    *active_cancel = Some(cancel.clone());

    let approval = Arc::new(TuiApprovalHandler::new(ui_tx.clone()));
    let runtime = AgentRuntime::new(
        app.gateway.clone(),
        app.store.clone(),
        Arc::clone(&app.tools),
        app.workspace.clone(),
        approval,
    );
    let sid = app.active_session.id.clone();
    let reg = app.registry.clone();
    let vault = app.vault.clone();
    let prompt_owned = prompt.to_string();
    let tx_events = ui_tx.clone();
    let use_plan = autonomous_plan || ui.research_mode == ResearchMode::DeepResearch;

    let (rt_tx, rt_rx) = mpsc::unbounded_channel();
    tokio::spawn(forward_runtime_events(rt_rx, ui_tx.clone()));

    tokio::spawn(async move {
        let res = if use_plan {
            runtime
                .run_research(&sid, &prompt_owned, &reg, &vault, &pid, &mid, rt_tx, cancel)
                .await
        } else {
            runtime
                .run_turn(&sid, &prompt_owned, &reg, &vault, &pid, &mid, rt_tx, cancel)
                .await
        };
        if let Err(e) = res {
            if !matches!(e, saptri_core::ResearchError::Cancelled) {
                let _ = tx_events.send(UiEvent::ResearchFailed(e.to_string()));
            }
        }
    });

    Ok(())
}

fn crossterm_key_to_tui_input(key: KeyEvent) -> Input {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    let k = match key.code {
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Enter => Key::Enter,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Tab => Key::Tab,
        KeyCode::Delete => Key::Delete,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Esc => Key::Esc,
        KeyCode::F(n) => Key::F(n),
        _ => Key::Null,
    };
    Input {
        key: k,
        ctrl,
        alt,
        shift,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use ratatui::backend::TestBackend;
    use saptri_core::{
        Message, ModelCapabilities, ModelDescriptor, PlanStep, ProviderKind,
        ResearchPlan, ResearchWorkspace, Session, SessionStatus, SourceRecord, TokenUsage,
        ToolExecutionRecord,
    };
    use saptri_mcp::McpManager;
    use saptri_providers::{ModelGateway, ProviderRegistry, RetryPolicy};
    use saptri_storage::SqliteStore;
    use saptri_tools::{ApprovalHandler, ApprovalRequest, ToolRegistry, WorkerConfig};
    use saptri_vault::CredentialVault;
    use serde_json::json;
    use tempfile::tempdir;

    fn buffer_text(backend: &TestBackend) -> String {
        let buf = backend.buffer();
        let mut out = String::new();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                out.push_str(buf[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    fn make_session() -> Session {
        Session {
            id: "12345678-abcd-ef00-1122-334455667788".into(),
            title: "Test Research Session".into(),
            workspace_dir: "/tmp/ws".into(),
            provider_id: Some("nvidia_nim".into()),
            model_id: Some("nvidia/llama-3.3-nemotron-super-49b-v1".into()),
            status: SessionStatus::Active,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn renders_startup_wide_compact_resize_and_dialogs() {
        let sess = make_session();
        let mut ui = UiState::new("E:\\Saptri".into(), &sess, 3);
        ui.connection_status = "vault(encrypted)".into();
        ui.provider_display = Some("NVIDIA NIM".into());
        ui.model_display = Some("Llama 3.3 Nemotron 49B".into());
        ui.model_context_label = Some("131K".into());
        assert!(ui.is_welcome_screen());

        // 1. Wide Welcome Screen render
        let mut term = Terminal::new(TestBackend::new(106, 28)).unwrap();
        term.draw(|f| renderer::draw(f, &mut ui)).unwrap();
        let welcome_wide = buffer_text(term.backend());
        assert!(welcome_wide.contains("+ New session"));
        assert!(welcome_wide.contains("Intelligence through evidence."));
        assert!(welcome_wide.contains("Llama 3.3 Nemotron 49B (131K)"));
        assert!(welcome_wide.contains("NVIDIA NIM"));
        assert!(welcome_wide.contains("E:\\Saptri"));
        assert!(welcome_wide.contains("Shift+Tab") && welcome_wide.contains("mode"));
        assert!(welcome_wide.contains("Ask anything..."));

        // 2. Narrow Welcome Screen resize (compact terminal < 66 cols)
        term.resize(ratatui::layout::Rect::new(0, 0, 56, 16)).unwrap();
        term.draw(|f| renderer::draw(f, &mut ui)).unwrap();
        let welcome_small = buffer_text(term.backend());
        assert!(welcome_small.contains("T R I") || welcome_small.contains("Saptri"));
        assert!(welcome_small.contains("+ New session"));

        // 3. Transition Welcome -> Active Research Screen on prompt submission
        ui.apply_ui_event(UiEvent::UserMessage("Compare AI agencies in Ahmedabad".into()));
        assert!(!ui.is_welcome_screen());
        term.resize(ratatui::layout::Rect::new(0, 0, 106, 28)).unwrap();
        term.draw(|f| renderer::draw(f, &mut ui)).unwrap();
        let active_wide = buffer_text(term.backend());
        assert!(active_wide.contains("Saptri"));
        assert!(active_wide.contains("sources: 3"));
        assert!(active_wide.contains("Compare AI agencies in Ahmedabad"));

        // Resize active screen small (< 92 cols)
        term.resize(ratatui::layout::Rect::new(0, 0, 56, 16)).unwrap();
        term.draw(|f| renderer::draw(f, &mut ui)).unwrap();
        assert!(buffer_text(term.backend()).contains("Saptri"));

        // 4. Clearing returns cleanly to Welcome Screen
        ui.clear_view();
        assert!(ui.is_welcome_screen());

        // 5. Mode switching (Shift+Tab) and Welcome Tab focus cycle
        assert_eq!(ui.research_mode, ResearchMode::Research);
        ui.research_mode = ui.research_mode.toggle();
        assert_eq!(ui.research_mode, ResearchMode::DeepResearch);
        ui.cycle_focus();
        assert_eq!(ui.focus, FocusPane::SessionBar);
        ui.cycle_focus();
        assert_eq!(ui.focus, FocusPane::ModelBadge);
        ui.cycle_focus();
        assert_eq!(ui.focus, FocusPane::Input);

        // 6. Command palette (Ctrl+P), Connect wizard & Model Picker render cleanly
        ui.dialog = Some(ActiveDialog::CommandPalette { selected: 0 });
        term.resize(ratatui::layout::Rect::new(0, 0, 110, 32)).unwrap();
        term.draw(|f| renderer::draw(f, &mut ui)).unwrap();
        assert!(buffer_text(term.backend()).contains("Command Palette"));

        ui.dialog = Some(ActiveDialog::ConnectWizard(ConnectStep::SelectKind {
            selected: 8,
        }));
        term.draw(|f| renderer::draw(f, &mut ui)).unwrap();
        assert!(buffer_text(term.backend()).contains("NVIDIA NIM"));

        ui.dialog = Some(ActiveDialog::ModelPicker {
            provider_id: "nvidia_nim".into(),
            models: vec![ModelDescriptor {
                id: "nvidia/llama-3.3-nemotron-super-49b-v1".into(),
                display_name: "Nemotron 49B".into(),
                provider_id: "nvidia_nim".into(),
                capabilities: ModelCapabilities::default(),
                manually_added: false,
            }],
            selected: 0,
            discovering: false,
        });
        term.draw(|f| renderer::draw(f, &mut ui)).unwrap();
        assert!(buffer_text(term.backend()).contains("Nemotron") || buffer_text(term.backend()).contains("llama-3.3-nemotron"));
    }

    #[test]
    fn markdown_renders_headings_lists_tables_code_inline_and_long_urls() {
        let md = "\
# Main Title
## Section Heading

Intro with **bold**, *italic*, and `inline_code`.

- First item with [Docs](https://example.org/docs/with/a/very/long/path/to/wrap/cleanly)
1. Ordered item one

| Company | Type | Status |
|---|---|---|
| Acme | Agency | Verified |

```rust
let x = 42;
```
Unicode check: 日本語 🚀";
        let lines = crate::ui::markdown::render_markdown(md, 48, crate::ui::theme::Theme::research_dark());
        let joined: String = lines
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("Main Title"));
        assert!(joined.contains("Section Heading"));
        assert!(joined.contains("inline_code"));
        assert!(joined.contains("Acme"));
        assert!(joined.contains("let x = 42;"));
        assert!(joined.contains("日本語"));
    }

    #[test]
    fn tui_handles_streaming_multiple_tools_failures_expand_collapse_and_cancel() {
        let sess = make_session();
        let mut ui = UiState::new("/ws".into(), &sess, 0);

        ui.apply_ui_event(UiEvent::UserMessage("Compare top Rust crates".into()));
        ui.apply_ui_event(UiEvent::TurnStarted {
            turn: 1,
            provider_id: "openai".into(),
            model_id: "gpt-4o".into(),
        });
        assert!(ui.is_busy);
        ui.apply_ui_event(UiEvent::AssistantStreamChunk("Checking ".into()));
        ui.apply_ui_event(UiEvent::AssistantStreamChunk("**Tokio**...".into()));

        ui.apply_ui_event(UiEvent::ToolStarted {
            id: "c1".into(),
            name: "web_search".into(),
            input: json!({ "query": "rust tokio" }),
        });
        ui.apply_ui_event(UiEvent::ToolObserved {
            call_id: "c1".into(),
            record: ToolExecutionRecord {
                id: "r1".into(),
                session_id: sess.id.clone(),
                tool_name: "web_search".into(),
                args: json!({ "query": "rust tokio" }),
                status: "SUCCESS".into(),
                output: "1. Tokio Official".into(),
                approved_by: "policy:allow".into(),
                provider_used: Some("mojeek".into()),
                duration_ms: 210,
                result_count: Some(8),
                error_detail: None,
                created_at: Utc::now(),
            },
        });

        ui.apply_ui_event(UiEvent::ToolStarted {
            id: "c2".into(),
            name: "fetch_webpage".into(),
            input: json!({ "url": "https://bad.example/404" }),
        });
        ui.apply_ui_event(UiEvent::ToolObserved {
            call_id: "c2".into(),
            record: ToolExecutionRecord {
                id: "r2".into(),
                session_id: sess.id.clone(),
                tool_name: "fetch_webpage".into(),
                args: json!({ "url": "https://bad.example/404" }),
                status: "ERROR".into(),
                output: "HTTP 404".into(),
                approved_by: "user:approved_once".into(),
                provider_used: Some("direct_http".into()),
                duration_ms: 95,
                result_count: Some(0),
                error_detail: Some("HTTP 404 Not Found".into()),
                created_at: Utc::now(),
            },
        });

        assert_eq!(ui.activities.len(), 2);
        assert_eq!(ui.activities[0].summary, "Web search completed — 8 results");
        assert_eq!(ui.activities[1].summary, "Failed fetching bad.example");
        assert!(!ui.activities[1].expanded);
        ui.toggle_selected_activity();
        assert!(ui.activities[1].expanded);

        ui.apply_ui_event(UiEvent::UsageUpdated(saptri_core::UsageRecord {
            session_id: sess.id.clone(),
            turn_id: 1,
            provider_id: "openai".into(),
            model_id: "gpt-4o".into(),
            usage: TokenUsage {
                input_tokens: 100,
                output_tokens: 50,
                total_tokens: 150,
                ..Default::default()
            },
            estimated_cost_usd: None,
            recorded_at: Utc::now(),
        }));

        let mut term = Terminal::new(TestBackend::new(120, 34)).unwrap();
        term.draw(|f| renderer::draw(f, &mut ui)).unwrap();
        let text = buffer_text(term.backend());
        assert!(text.contains("Web search completed"));
        assert!(text.contains("HTTP 404 Not Found"));
        assert!(text.contains("tokens: 150"));

        ui.apply_ui_event(UiEvent::ResearchCancelled);
        assert!(!ui.is_busy);
        assert_eq!(ui.agent_status, crate::ui::app::AgentStatus::Cancelled);

        // Warning interleaved between TurnStarted and AssistantStreamChunk must NOT create a duplicate orphaned bubble
        ui.messages.clear();
        ui.apply_ui_event(UiEvent::TurnStarted {
            turn: 1,
            provider_id: "nvidia_nim".into(),
            model_id: "thinkingmachines/inkling-2-mini".into(),
        });
        ui.apply_ui_event(UiEvent::Warning("interleaved warning".into()));
        ui.apply_ui_event(UiEvent::AssistantStreamChunk("Final answer".into()));
        ui.apply_ui_event(UiEvent::ResearchCompleted {
            turns: 1,
            final_text: "Final answer".into(),
        });
        let assistant_bubbles: Vec<_> = ui
            .messages
            .iter()
            .filter(|m| matches!(m, ChatEntry::Assistant { .. }))
            .collect();
        assert_eq!(assistant_bubbles.len(), 1);
        assert!(matches!(
            assistant_bubbles[0],
            ChatEntry::Assistant { streaming: false, text, .. } if text == "Final answer"
        ));

        // ModelsDiscoveryFailed must clear is_busy so user is never locked out
        ui.is_busy = true;
        ui.apply_ui_event(UiEvent::ModelsDiscoveryFailed {
            provider_id: "nvidia_nim".into(),
            error: "timeout".into(),
        });
        assert!(!ui.is_busy);
    }

    #[test]
    fn thinking_turns_and_findings_stay_collapsed() {
        let sess = make_session();
        let mut ui = UiState::new("/ws".into(), &sess, 0);
        ui.apply_ui_event(UiEvent::TurnStarted {
            turn: 1,
            provider_id: "openai".into(),
            model_id: "gpt-4o".into(),
        });
        ui.apply_ui_event(UiEvent::AssistantReasoningChunk("First pass".into()));
        ui.apply_ui_event(UiEvent::AssistantStreamChunk("Intermediate draft".into()));
        ui.apply_ui_event(UiEvent::TurnStarted {
            turn: 2,
            provider_id: "openai".into(),
            model_id: "gpt-4o".into(),
        });
        ui.apply_ui_event(UiEvent::AssistantReasoningChunk("Second pass".into()));

        // While streaming & thinking with empty text, show a single one-line Node Link indicator
        ui.tick_count = 2; // triggers ◈─∘ frame
        let mut term = Terminal::new(TestBackend::new(120, 34)).unwrap();
        term.draw(|f| renderer::draw(f, &mut ui)).unwrap();
        let streaming_buf = buffer_text(term.backend());
        assert_eq!(streaming_buf.matches("Thinking…").count(), 1);
        assert!(streaming_buf.contains("◈─∘"));

        // When a tool is actively running, the live single-line label switches to the active phase
        ui.apply_ui_event(UiEvent::ToolStarted {
            id: "ws1".into(),
            name: "web_search".into(),
            input: json!({ "query": "test" }),
        });
        term.draw(|f| renderer::draw(f, &mut ui)).unwrap();
        let running_buf = buffer_text(term.backend());
        assert!(running_buf.contains("Searching web…"));
        assert!(!running_buf.contains("Thinking…"));

        ui.apply_ui_event(UiEvent::ResearchCompleted {
            turns: 2,
            final_text: "Final answer".into(),
        });
        for (id, claim) in [("f1", "First finding"), ("f2", "Second finding")] {
            ui.apply_ui_event(UiEvent::ToolStarted {
                id: id.into(),
                name: "record_finding".into(),
                input: json!({ "claim": claim }),
            });
        }
        // Multiple workspace tool calls collapse into 1 clean group row unless expanded
        for (id, path) in [("w1", "."), ("w2", "crates/cli")] {
            ui.apply_ui_event(UiEvent::ToolStarted {
                id: id.into(),
                name: "list_workspace_files".into(),
                input: json!({ "path": path }),
            });
        }

        let assistants = ui
            .messages
            .iter()
            .filter(|msg| matches!(msg, ChatEntry::Assistant { .. }))
            .count();
        assert_eq!(assistants, 1);
        term.draw(|f| renderer::draw(f, &mut ui)).unwrap();
        let collapsed = buffer_text(term.backend());
        assert!(collapsed.contains("Final answer"));
        assert!(!collapsed.contains("Intermediate draft"));
        assert!(collapsed.contains("Thinking · Ctrl+R expand"));
        assert!(collapsed.contains("Findings (2)"));
        assert!(collapsed.contains("Workspace checks (2)"));
        assert!(!collapsed.contains("First finding"));
        assert!(!collapsed.contains("Listing files"));

        ui.show_reasoning = true;
        // Expand Workspace checks group cleanly
        ui.toggle_selected_activity();
        term.draw(|f| renderer::draw(f, &mut ui)).unwrap();
        let expanded = buffer_text(term.backend());
        assert!(expanded.contains("First pass"));
        assert!(expanded.contains("Second pass"));
        assert!(expanded.contains("Listing files — crates/cli"));
    }

    #[tokio::test]
    async fn tui_approval_dialog_async_bridge_honors_decisions() {
        let sess = make_session();
        let mut ui = UiState::new("/ws".into(), &sess, 0);
        let (tx, mut rx) = mpsc::unbounded_channel();
        let handler = TuiApprovalHandler::new(tx);

        let handle = tokio::spawn(async move {
            handler
                .request_approval(&ApprovalRequest {
                    tool_name: "fetch_webpage".into(),
                    args: json!({ "url": "https://example.org" }),
                    sensitive: false,
                    reason: "tool policy ask".into(),
                })
                .await
        });

        let ev = rx.recv().await.unwrap();
        ui.apply_ui_event(ev);
        assert!(matches!(ui.dialog, Some(ActiveDialog::Approval(_))));

        let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
        term.draw(|f| renderer::draw(f, &mut ui)).unwrap();
        assert!(buffer_text(term.backend()).contains("Tool Approval Required"));

        ui.resolve_approval(ApprovalDecision::ApproveForSession);
        assert_eq!(handle.await.unwrap(), ApprovalDecision::ApproveForSession);
        assert!(ui.dialog.is_none());
    }

    #[tokio::test]
    async fn tui_autocomplete_prompt_history_and_session_hydration_work() {
        let dir = tempdir().unwrap();
        let ws = ResearchWorkspace::load(dir.path()).unwrap();
        let store = SqliteStore::open(dir.path().join("state.db")).unwrap();
        let vault = CredentialVault::new(dir.path(), "tester").unwrap();
        let mut reg = ProviderRegistry::load(dir.path()).unwrap();
        reg.add_or_update_provider("openai", ProviderKind::OpenAi, None, None, None, Some("gpt-4o".into()))
            .unwrap();
        let sess = store
            .create_session("Hydration Session", dir.path().to_string_lossy(), Some("openai".into()), Some("gpt-4o".into()))
            .unwrap();
        store
            .append_message(&sess.id, &Message::text(Role::User, "What is Tokio?"))
            .unwrap();
        store
            .append_message(&sess.id, &Message::text(Role::Assistant, "Tokio is an async runtime."))
            .unwrap();
        store
            .add_source(&SourceRecord {
                id: "s1".into(),
                session_id: sess.id.clone(),
                url: "https://tokio.rs".into(),
                title: "Tokio".into(),
                snippet: "Async Rust".into(),
                fetched_at: Utc::now(),
                metadata: json!({}),
            })
            .unwrap();
        store
            .save_plan(
                &sess.id,
                &ResearchPlan {
                    goal: "Inspect Tokio".into(),
                    steps: vec![PlanStep {
                        title: "Fetch homepage".into(),
                        rationale: "Primary source".into(),
                        status: "done".into(),
                    }],
                    created_at: Utc::now(),
                },
            )
            .unwrap();

        let app = AppState {
            workspace: ws.clone(),
            registry: reg,
            vault,
            store,
            gateway: ModelGateway::with_concurrency(RetryPolicy::default(), 2),
            tools: Arc::new(ToolRegistry::with_worker_and_project(
                WorkerConfig::BuiltinHttp,
                &ws.config,
            )),
            mcp: McpManager::new(),
            active_session: sess.clone(),
            active_provider: Some("openai".into()),
            active_model: Some("gpt-4o".into()),
        };

        let mut ui = UiState::new(dir.path().display().to_string(), &sess, 0);
        hydrate_ui_from_session(&mut ui, &app).unwrap();
        assert_eq!(ui.messages.len(), 2);
        assert_eq!(ui.source_count, 1);
        assert!(ui.plan.is_some());

        // Autocomplete & prompt history
        ui.set_editor_text("/mo");
        assert!(ui.autocomplete_items.iter().any(|c| c.name == "/model"));
        assert!(ui.accept_autocomplete());
        assert_eq!(ui.editor_text().trim(), "/model");

        ui.record_prompt_history("First query");
        ui.record_prompt_history("Second query");
        ui.set_editor_text("Draft");
        ui.history_prev();
        assert_eq!(ui.editor_text(), "Second query");
        ui.history_prev();
        assert_eq!(ui.editor_text(), "First query");
        ui.history_next();
        assert_eq!(ui.editor_text(), "Second query");
        ui.history_next();
        assert_eq!(ui.editor_text(), "Draft");

        // Scrollable prompt & zero-Tab mouse/keyboard scrolling work cleanly
        let mut term = Terminal::new(TestBackend::new(110, 32)).unwrap();
        term.draw(|f| renderer::draw(f, &mut ui)).unwrap();
        assert!(buffer_text(term.backend()).contains("Inspect Tokio"));

        // Seed long conversation & activities to verify zero-Tab scroll without touching FocusPane::Input
        for i in 0..30 {
            ui.push_system(format!("Observed line {i}"), false);
        }
        for i in 0..8 {
            ui.apply_ui_event(UiEvent::ToolStarted {
                id: format!("call_{i}"),
                name: "web_search".into(),
                input: json!({ "query": format!("query {i}") }),
            });
        }
        term.draw(|f| renderer::draw(f, &mut ui)).unwrap();
        let before_scroll = ui.conv_scroll;
        assert!(before_scroll > 0);
        let conv_r = ui.regions.conversation;
        let mut app_mut = app;
        handle_mouse_event(
            &mut ui,
            &mut app_mut,
            MouseEvent {
                kind: MouseEventKind::ScrollUp,
                column: conv_r.x + 2,
                row: conv_r.y + 2,
                modifiers: KeyModifiers::NONE,
            },
        )
        .unwrap();
        assert!(ui.conv_scroll < before_scroll);
        assert_eq!(ui.focus, FocusPane::Input);

        // Mouse click on collapsed Web searches group expands it cleanly without Tabbing
        assert!(!ui.regions.activity_rows.is_empty());
        let (row_rect, row_id) = ui.regions.activity_rows[0];
        let grp = crate::ui::app::ActivityGroup::from_sentinel(row_id).unwrap();
        assert!(!ui.is_group_expanded(grp));
        handle_mouse_event(
            &mut ui,
            &mut app_mut,
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: row_rect.x + 1,
                row: row_rect.y,
                modifiers: KeyModifiers::NONE,
            },
        )
        .unwrap();
        assert!(ui.is_group_expanded(grp));
        assert_eq!(ui.focus, FocusPane::Activity);
    }

    #[tokio::test]
    async fn shortcuts_dispatch_palette_models_mode_and_new_session() {
        let dir = tempdir().unwrap();
        let ws = ResearchWorkspace::load(dir.path()).unwrap();
        let store = SqliteStore::open(dir.path().join("state.db")).unwrap();
        let vault = CredentialVault::new(dir.path(), "tester").unwrap();
        let mut reg = ProviderRegistry::load(dir.path()).unwrap();
        reg.add_or_update_provider(
            "openai",
            ProviderKind::OpenAi,
            None,
            None,
            None,
            Some("gpt-4o".into()),
        )
        .unwrap();
        let sess = store
            .create_session(
                "Shortcut Test",
                dir.path().to_string_lossy(),
                Some("openai".into()),
                Some("gpt-4o".into()),
            )
            .unwrap();
        let mut app = AppState {
            workspace: ws.clone(),
            registry: reg,
            vault,
            store,
            gateway: ModelGateway::with_concurrency(RetryPolicy::default(), 2),
            tools: Arc::new(ToolRegistry::with_worker_and_project(
                WorkerConfig::BuiltinHttp,
                &ws.config,
            )),
            mcp: McpManager::new(),
            active_session: sess.clone(),
            active_provider: Some("openai".into()),
            active_model: Some("gpt-4o".into()),
        };
        let mut ui = UiState::new(dir.path().display().to_string(), &sess, 0);
        let (ui_tx, _ui_rx) = mpsc::unbounded_channel();
        let mut cancel = None;

        // BackTab, F6, Alt+T all toggle research mode
        for key in [
            KeyEvent::new(KeyCode::BackTab, KeyModifiers::NONE),
            KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE),
            KeyEvent::new(KeyCode::Char('t'), KeyModifiers::ALT),
        ] {
            let before = ui.research_mode;
            handle_key_event(&mut ui, &mut app, &ui_tx, &mut cancel, key)
                .await
                .unwrap();
            assert_ne!(ui.research_mode, before);
        }

        // Ctrl+P, Alt+P, F3 open and close Command Palette
        for key in [
            KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL),
            KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT),
            KeyEvent::new(KeyCode::F(3), KeyModifiers::NONE),
        ] {
            assert!(ui.dialog.is_none());
            handle_key_event(&mut ui, &mut app, &ui_tx, &mut cancel, key)
                .await
                .unwrap();
            assert!(matches!(ui.dialog, Some(ActiveDialog::CommandPalette { .. })));
            handle_key_event(&mut ui, &mut app, &ui_tx, &mut cancel, key)
                .await
                .unwrap();
            assert!(ui.dialog.is_none());
        }

        // Ctrl+M, Alt+M, F4 open Model Picker
        for key in [
            KeyEvent::new(KeyCode::Char('m'), KeyModifiers::CONTROL),
            KeyEvent::new(KeyCode::Char('m'), KeyModifiers::ALT),
            KeyEvent::new(KeyCode::F(4), KeyModifiers::NONE),
        ] {
            handle_key_event(&mut ui, &mut app, &ui_tx, &mut cancel, key)
                .await
                .unwrap();
            assert!(matches!(ui.dialog, Some(ActiveDialog::ModelPicker { .. })));
            handle_key_event(
                &mut ui,
                &mut app,
                &ui_tx,
                &mut cancel,
                KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
            )
            .await
            .unwrap();
            assert!(ui.dialog.is_none());
        }

        // F7 creates a new session cleanly, and pressing F7 again while already empty
        // does not create a duplicate "New session" tab.
        let first_id = app.active_session.id.clone();
        handle_key_event(
            &mut ui,
            &mut app,
            &ui_tx,
            &mut cancel,
            KeyEvent::new(KeyCode::F(7), KeyModifiers::NONE),
        )
        .await
        .unwrap();
        assert_ne!(app.active_session.id, first_id);
        let second_id = app.active_session.id.clone();
        handle_key_event(
            &mut ui,
            &mut app,
            &ui_tx,
            &mut cancel,
            KeyEvent::new(KeyCode::F(7), KeyModifiers::NONE),
        )
        .await
        .unwrap();
        assert_eq!(app.active_session.id, second_id);
        assert_eq!(
            ui.recent_sessions
                .iter()
                .filter(|t| t.title == "New session")
                .count(),
            1
        );
    }

    #[test]
    fn update_version_comparison_works() {
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.0", "0.2.0"));
        assert!(is_newer_version("0.1.9", "1.0.0"));
        assert!(!is_newer_version("0.1.0", "v0.1.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
        assert!(!is_newer_version("0.1.0", "not-a-version"));
    }
}
