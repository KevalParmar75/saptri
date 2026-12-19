use crate::ui::events::UiEvent;
use crate::ui::markdown::wrap_plain;
use crate::ui::theme::{Theme, ThemeKind};
use ratatui::layout::Rect;
use saptri_core::{
    ApiProtocol, FindingRecord, ModelDescriptor, ProviderKind, ResearchPlan, Session,
    SourceRecord, TokenUsage, ToolApprovalPolicy, ToolExecutionRecord,
};
use saptri_runtime::VerificationReport;
use saptri_tools::{ApprovalDecision, ApprovalRequest};
use serde_json::Value;
use tokio::sync::oneshot;
use tui_textarea::TextArea;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusPane {
    Input,
    SessionBar,
    ModelBadge,
    Conversation,
    Activity,
    Plan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResearchMode {
    Research,
    DeepResearch,
}

impl ResearchMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Research => "Research",
            Self::DeepResearch => "Deep Research",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Research => Self::DeepResearch,
            Self::DeepResearch => Self::Research,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SessionTab {
    pub id: String,
    pub title: String,
    pub is_active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentStatus {
    Idle,
    Thinking,
    RunningTools,
    WaitingApproval,
    Cancelled,
    Error,
}

impl AgentStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Thinking => "Thinking",
            Self::RunningTools => "Researching",
            Self::WaitingApproval => "Approval Needed",
            Self::Cancelled => "Cancelled",
            Self::Error => "Error",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityStatus {
    Running,
    Success,
    Partial,
    Empty,
    Error,
    Denied,
}

#[derive(Debug, Clone)]
pub struct ToolActivityItem {
    pub call_id: String,
    pub tool_name: String,
    pub summary: String,
    pub status: ActivityStatus,
    pub expanded: bool,
    pub args: Value,
    pub provider: Option<String>,
    pub duration_ms: Option<u64>,
    pub result_count: Option<usize>,
    pub error_detail: Option<String>,
    pub output_excerpt: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActivityGroup {
    Workspace = 0,
    Search = 1,
    Fetch = 2,
    Sources = 3,
    Findings = 4,
    Plan = 5,
    Other = 6,
}

const GROUP_SENTINEL_BASE: usize = usize::MAX - 16;

impl ActivityGroup {
    pub fn from_tool(tool_name: &str) -> Self {
        match tool_name {
            "list_workspace_files" | "read_workspace_file" | "write_research_note" => Self::Workspace,
            "web_search" => Self::Search,
            "fetch_webpage" => Self::Fetch,
            "record_source" => Self::Sources,
            "record_finding" => Self::Findings,
            "update_plan_step" => Self::Plan,
            _ => Self::Other,
        }
    }

    pub const fn sentinel(self) -> usize {
        GROUP_SENTINEL_BASE + (self as usize)
    }

    pub fn from_sentinel(val: usize) -> Option<Self> {
        if val < GROUP_SENTINEL_BASE {
            return None;
        }
        match val - GROUP_SENTINEL_BASE {
            0 => Some(Self::Workspace),
            1 => Some(Self::Search),
            2 => Some(Self::Fetch),
            3 => Some(Self::Sources),
            4 => Some(Self::Findings),
            5 => Some(Self::Plan),
            6 => Some(Self::Other),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ActivityRow {
    Group {
        group: ActivityGroup,
        indices: Vec<usize>,
        expanded: bool,
    },
    Item {
        idx: usize,
        indented: bool,
    },
}

impl ToolActivityItem {
    pub fn is_finding(&self) -> bool {
        self.tool_name == "record_finding"
    }

    pub fn group(&self) -> ActivityGroup {
        ActivityGroup::from_tool(&self.tool_name)
    }
}

#[derive(Debug, Clone)]
pub enum ChatEntry {
    User {
        text: String,
    },
    Assistant {
        model_label: String,
        reasoning: String,
        text: String,
        streaming: bool,
    },
    System {
        text: String,
        is_error: bool,
    },
}

#[derive(Debug, Clone)]
pub struct SlashCommandSpec {
    pub name: &'static str,
    pub usage: &'static str,
    pub description: &'static str,
}

pub const SLASH_COMMANDS: &[SlashCommandSpec] = &[
    SlashCommandSpec {
        name: "/help",
        usage: "/help",
        description: "Show keyboard shortcuts and command palette",
    },
    SlashCommandSpec {
        name: "/connect",
        usage: "/connect [list|add|test|remove]",
        description: "Configure BYOK model provider credentials",
    },
    SlashCommandSpec {
        name: "/model",
        usage: "/model [provider/model]",
        description: "Select or switch active model/provider mid-session",
    },
    SlashCommandSpec {
        name: "/models",
        usage: "/models [discover|add <id>]",
        description: "List, discover, or add models for active provider",
    },
    SlashCommandSpec {
        name: "/sessions",
        usage: "/sessions",
        description: "Browse and switch persisted research sessions",
    },
    SlashCommandSpec {
        name: "/new",
        usage: "/new",
        description: "Start a fresh research session",
    },
    SlashCommandSpec {
        name: "/resume",
        usage: "/resume <id_prefix>",
        description: "Resume a saved session cleanly",
    },
    SlashCommandSpec {
        name: "/plan",
        usage: "/plan [goal]",
        description: "View active plan or generate a structured research plan",
    },
    SlashCommandSpec {
        name: "/research",
        usage: "/research <topic>",
        description: "Run autonomous multi-step research with plan",
    },
    SlashCommandSpec {
        name: "/sources",
        usage: "/sources",
        description: "View collected sources & verification findings",
    },
    SlashCommandSpec {
        name: "/verify",
        usage: "/verify",
        description: "Audit session findings against saved source citations",
    },
    SlashCommandSpec {
        name: "/export",
        usage: "/export",
        description: "Export full session report and transcript to reports/",
    },
    SlashCommandSpec {
        name: "/report",
        usage: "/report [filename.md]",
        description: "Generate structured executive report in reports/",
    },
    SlashCommandSpec {
        name: "/status",
        usage: "/status",
        description: "Show session telemetry, capabilities, and tool policies",
    },
    SlashCommandSpec {
        name: "/config",
        usage: "/config [init|policy <tool> <allow|ask|deny>]",
        description: "Inspect or update workspace config and tool policies",
    },
    SlashCommandSpec {
        name: "/themes",
        usage: "/themes",
        description: "Switch terminal color theme",
    },
    SlashCommandSpec {
        name: "/clear",
        usage: "/clear",
        description: "Clear visible transcript and activity view",
    },
    SlashCommandSpec {
        name: "/recover",
        usage: "/recover",
        description: "Recover interrupted tool calls in the active session",
    },
    SlashCommandSpec {
        name: "/cancel",
        usage: "/cancel",
        description: "Cancel active execution or mark the session cancelled",
    },
    SlashCommandSpec {
        name: "/mcp",
        usage: "/mcp [list|add|remove|resources|read]",
        description: "Manage MCP servers and inspect resources",
    },
    SlashCommandSpec {
        name: "/quit",
        usage: "/quit",
        description: "Exit Saptri cleanly",
    },
];

pub struct PendingApproval {
    pub request: ApprovalRequest,
    pub reply: oneshot::Sender<ApprovalDecision>,
}

#[derive(Debug, Clone)]
pub enum ConnectStep {
    SelectKind {
        selected: usize,
    },
    ConfigureEndpoint {
        kind: ProviderKind,
        profile_id: String,
        protocol: ApiProtocol,
        base_url: String,
        env_var: String,
        active_field: usize, // 0=profile, 1=protocol, 2=base_url, 3=env_var
    },
    EnterApiKey {
        kind: ProviderKind,
        profile_id: String,
        protocol: ApiProtocol,
        base_url: String,
        env_var: String,
        api_key: String,
    },
    Testing {
        profile_id: String,
    },
    PickDefaultModel {
        profile_id: String,
        models: Vec<ModelDescriptor>,
        selected: usize,
        manual_input: String,
        entering_manual: bool,
    },
}

pub enum ActiveDialog {
    Approval(PendingApproval),
    CommandPalette {
        selected: usize,
    },
    ModelPicker {
        provider_id: String,
        models: Vec<ModelDescriptor>,
        selected: usize,
        discovering: bool,
    },
    SessionPicker {
        sessions: Vec<Session>,
        selected: usize,
    },
    SourcesViewer {
        sources: Vec<SourceRecord>,
        findings: Vec<FindingRecord>,
        verification: Option<VerificationReport>,
        scroll: usize,
    },
    ThemePicker {
        selected: usize,
    },
    ConnectWizard(ConnectStep),
}

#[derive(Debug, Default, Clone)]
pub struct UiRegions {
    pub conversation: Rect,
    pub activity: Rect,
    pub plan: Rect,
    pub input: Rect,
    pub activity_rows: Vec<(Rect, usize)>,
    pub welcome_sessions: Vec<(Rect, Option<String>)>,
    pub welcome_model_badge: Rect,
}

pub struct UiState {
    pub version: &'static str,
    pub theme_kind: ThemeKind,
    pub theme: Theme,
    pub focus: FocusPane,
    pub show_side_panel_override: Option<bool>,
    pub show_reasoning: bool,

    // Active metadata shown in Header, Welcome Screen & Status bar
    pub workspace_display: String,
    pub session_id: String,
    pub session_title: String,
    pub recent_sessions: Vec<SessionTab>,
    pub session_bar_cursor: usize,
    pub research_mode: ResearchMode,
    pub provider_id: Option<String>,
    pub provider_display: Option<String>,
    pub model_id: Option<String>,
    pub model_display: Option<String>,
    pub model_context_label: Option<String>,
    pub reasoning_mode_label: Option<String>,
    pub connection_status: String,
    pub agent_status: AgentStatus,
    pub is_busy: bool,
    pub status_notice: Option<(String, bool)>,

    // Telemetry (only real observed counts/totals)
    pub source_count: usize,
    pub token_usage: TokenUsage,
    pub total_cost_usd: Option<f64>,
    pub has_known_cost: bool,

    // Conversation & scrolling
    pub messages: Vec<ChatEntry>,
    pub conv_scroll: usize,
    pub conv_max_scroll: usize,
    pub auto_scroll: bool,

    // Research Activity & Plan
    pub activities: Vec<ToolActivityItem>,
    pub activity_selected: usize,
    pub expanded_groups: [bool; 7],
    pub activity_scroll: usize,
    pub activity_max_scroll: usize,
    pub activity_auto_scroll: bool,
    pub plan: Option<ResearchPlan>,
    pub plan_scroll: usize,
    pub plan_max_scroll: usize,
    pub regions: UiRegions,

    // Input editor & history & autocomplete
    pub editor: TextArea<'static>,
    pub prompt_history: Vec<String>,
    pub history_cursor: Option<usize>,
    pub draft_before_history: String,
    pub autocomplete_items: Vec<&'static SlashCommandSpec>,
    pub autocomplete_idx: usize,

    // Modals & transient approval queue
    pub dialog: Option<ActiveDialog>,
    pub approval_queue: Vec<PendingApproval>,

    // Animation tick for running indicators
    pub tick_count: u64,
    pub should_quit: bool,

    // Click-and-drag text selection
    pub selection: Option<((u16, u16), (u16, u16))>,
    pub last_screen: Vec<String>,
}

impl UiState {
    pub fn new(workspace_display: String, session: &Session, source_count: usize) -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION"),
            theme_kind: ThemeKind::ResearchDark,
            theme: ThemeKind::ResearchDark.theme(),
            focus: FocusPane::Input,
            show_side_panel_override: None,
            show_reasoning: false,
            workspace_display,
            session_id: session.id.clone(),
            session_title: clean_session_title(&session.title),
            recent_sessions: vec![SessionTab {
                id: session.id.clone(),
                title: clean_session_title(&session.title),
                is_active: true,
            }],
            session_bar_cursor: 0,
            research_mode: ResearchMode::Research,
            provider_id: session.provider_id.clone(),
            provider_display: session.provider_id.clone(),
            model_id: session.model_id.clone(),
            model_display: session.model_id.clone(),
            model_context_label: None,
            reasoning_mode_label: None,
            connection_status: "unconfigured".to_string(),
            agent_status: AgentStatus::Idle,
            is_busy: false,
            status_notice: None,
            source_count,
            token_usage: TokenUsage::default(),
            total_cost_usd: None,
            has_known_cost: false,
            messages: Vec::new(),
            conv_scroll: 0,
            conv_max_scroll: 0,
            auto_scroll: true,
            activities: Vec::new(),
            activity_selected: 0,
            expanded_groups: [false; 7],
            activity_scroll: 0,
            activity_max_scroll: 0,
            activity_auto_scroll: true,
            plan: None,
            plan_scroll: 0,
            plan_max_scroll: 0,
            regions: UiRegions::default(),
            editor: make_editor(ThemeKind::ResearchDark.theme()),
            prompt_history: Vec::new(),
            history_cursor: None,
            draft_before_history: String::new(),
            autocomplete_items: Vec::new(),
            autocomplete_idx: 0,
            dialog: None,
            approval_queue: Vec::new(),
            tick_count: 0,
            should_quit: false,
            selection: None,
            last_screen: Vec::new(),
        }
    }

    pub fn is_welcome_screen(&self) -> bool {
        !self.is_busy
            && self.messages.is_empty()
            && self.activities.is_empty()
            && self.plan.is_none()
    }

    pub fn side_panel_visible(&self) -> bool {
        self.show_side_panel_override
            .unwrap_or_else(|| !self.activities.is_empty() || self.plan.is_some())
    }

    pub fn toggle_side_panel(&mut self) {
        let next = !self.side_panel_visible();
        self.show_side_panel_override = Some(next);
        if !next && matches!(self.focus, FocusPane::Activity | FocusPane::Plan) {
            self.focus = FocusPane::Input;
        }
    }

    pub fn scroll_conversation_delta(&mut self, delta: isize) {
        if delta < 0 {
            self.auto_scroll = false;
            self.conv_scroll = self.conv_scroll.saturating_sub(delta.unsigned_abs());
        } else if delta > 0 {
            self.conv_scroll = (self.conv_scroll + delta as usize).min(self.conv_max_scroll);
            if self.conv_scroll >= self.conv_max_scroll {
                self.auto_scroll = true;
            }
        }
    }

    pub fn scroll_activity_delta(&mut self, delta: isize) {
        if delta < 0 {
            self.activity_auto_scroll = false;
            self.activity_scroll = self.activity_scroll.saturating_sub(delta.unsigned_abs());
        } else if delta > 0 {
            self.activity_scroll =
                (self.activity_scroll + delta as usize).min(self.activity_max_scroll);
            if self.activity_scroll >= self.activity_max_scroll {
                self.activity_auto_scroll = true;
            }
        }
    }

    pub fn select_activity_delta(&mut self, delta: isize) {
        let rows = self.activity_selection_order();
        if rows.is_empty() {
            return;
        }
        let current = rows
            .iter()
            .position(|idx| *idx == self.activity_selected)
            .unwrap_or(rows.len() - 1);
        let next = if delta < 0 {
            current.saturating_sub(delta.unsigned_abs())
        } else {
            (current + delta as usize).min(rows.len() - 1)
        };
        self.activity_selected = rows[next];
        self.activity_auto_scroll = true;
    }

    pub fn is_group_expanded(&self, group: ActivityGroup) -> bool {
        self.expanded_groups[group as usize]
    }

    pub fn activity_rows_grouped(&self) -> Vec<ActivityRow> {
        let mut group_order: Vec<ActivityGroup> = Vec::new();
        let mut grouped: [Vec<usize>; 7] = Default::default();
        for (idx, item) in self.activities.iter().enumerate() {
            let g = item.group();
            let slot = &mut grouped[g as usize];
            if slot.is_empty() {
                group_order.push(g);
            }
            slot.push(idx);
        }

        let mut rows = Vec::new();
        for g in group_order {
            let indices = &grouped[g as usize];
            if g != ActivityGroup::Findings && indices.len() == 1 {
                rows.push(ActivityRow::Item {
                    idx: indices[0],
                    indented: false,
                });
            } else {
                let expanded = self.is_group_expanded(g);
                rows.push(ActivityRow::Group {
                    group: g,
                    indices: indices.clone(),
                    expanded,
                });
                if expanded {
                    for &idx in indices {
                        rows.push(ActivityRow::Item {
                            idx,
                            indented: true,
                        });
                    }
                }
            }
        }
        rows
    }

    pub fn activity_selection_order(&self) -> Vec<usize> {
        self.activity_rows_grouped()
            .into_iter()
            .map(|row| match row {
                ActivityRow::Group { group, .. } => group.sentinel(),
                ActivityRow::Item { idx, .. } => idx,
            })
            .collect()
    }

    pub fn scroll_plan_delta(&mut self, delta: isize) {
        if delta < 0 {
            self.plan_scroll = self.plan_scroll.saturating_sub(delta.unsigned_abs());
        } else if delta > 0 {
            self.plan_scroll = (self.plan_scroll + delta as usize).min(self.plan_max_scroll);
        }
    }

    pub fn set_notice(&mut self, text: impl Into<String>, is_error: bool) {
        self.status_notice = Some((text.into(), is_error));
    }

    pub fn set_theme(&mut self, kind: ThemeKind) {
        self.theme_kind = kind;
        self.theme = kind.theme();
        let lines = self.editor.lines().to_vec();
        let mut next_ed = TextArea::from(lines);
        style_editor(&mut next_ed, self.theme);
        self.editor = next_ed;
    }

    pub fn push_system(&mut self, text: impl Into<String>, is_error: bool) {
        let msg = text.into();
        if let Some(ChatEntry::System { text: last, .. }) = self.messages.last() {
            if last == &msg {
                return;
            }
        }
        self.messages.push(ChatEntry::System {
            text: msg,
            is_error,
        });
        self.auto_scroll = true;
    }

    pub fn clear_view(&mut self) {
        self.messages.clear();
        self.activities.clear();
        self.activity_selected = 0;
        self.expanded_groups = [false; 7];
        self.activity_scroll = 0;
        self.activity_auto_scroll = true;
        self.plan = None;
        self.plan_scroll = 0;
        self.show_side_panel_override = None;
        self.conv_scroll = 0;
        self.focus = FocusPane::Input;
        self.set_notice("Cleared view cleanly (session history stays persisted).", false);
    }

    pub fn editor_text(&self) -> String {
        self.editor.lines().join("\n")
    }

    pub fn clear_editor(&mut self) {
        self.editor = make_editor(self.theme);
        self.history_cursor = None;
        self.draft_before_history.clear();
        self.autocomplete_items.clear();
        self.autocomplete_idx = 0;
    }

    pub fn set_editor_text(&mut self, text: &str) {
        let lines: Vec<String> = text.split('\n').map(String::from).collect();
        let mut ed = TextArea::from(lines);
        style_editor(&mut ed, self.theme);
        ed.move_cursor(tui_textarea::CursorMove::End);
        self.editor = ed;
        self.refresh_autocomplete();
    }

    pub fn refresh_autocomplete(&mut self) {
        let raw = self.editor_text();
        if raw.contains('\n') || raw.contains(' ') || !raw.starts_with('/') {
            self.autocomplete_items.clear();
            self.autocomplete_idx = 0;
            return;
        }
        let needle = raw.to_ascii_lowercase();
        let items: Vec<&'static SlashCommandSpec> = SLASH_COMMANDS
            .iter()
            .filter(|c| c.name.starts_with(&needle))
            .collect();
        self.autocomplete_items = items;
        if self.autocomplete_idx >= self.autocomplete_items.len() {
            self.autocomplete_idx = 0;
        }
    }

    pub fn accept_autocomplete(&mut self) -> bool {
        if let Some(cmd) = self.autocomplete_items.get(self.autocomplete_idx).copied() {
            let suffix = if cmd.usage.contains(' ') { " " } else { "" };
            self.set_editor_text(&format!("{}{suffix}", cmd.name));
            self.autocomplete_items.clear();
            self.autocomplete_idx = 0;
            return true;
        }
        false
    }

    pub fn record_prompt_history(&mut self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.prompt_history.last().map(|s| s.as_str()) != Some(trimmed) {
            self.prompt_history.push(trimmed.to_string());
            if self.prompt_history.len() > 200 {
                self.prompt_history.remove(0);
            }
        }
        self.history_cursor = None;
    }

    pub fn history_prev(&mut self) {
        if self.prompt_history.is_empty() {
            return;
        }
        match self.history_cursor {
            None => {
                self.draft_before_history = self.editor_text();
                let idx = self.prompt_history.len() - 1;
                self.history_cursor = Some(idx);
                let val = self.prompt_history[idx].clone();
                self.set_editor_text(&val);
            }
            Some(0) => {}
            Some(idx) => {
                let next = idx - 1;
                self.history_cursor = Some(next);
                let val = self.prompt_history[next].clone();
                self.set_editor_text(&val);
            }
        }
    }

    pub fn history_next(&mut self) {
        let Some(idx) = self.history_cursor else {
            return;
        };
        if idx + 1 < self.prompt_history.len() {
            let next = idx + 1;
            self.history_cursor = Some(next);
            let val = self.prompt_history[next].clone();
            self.set_editor_text(&val);
        } else {
            self.history_cursor = None;
            let draft = self.draft_before_history.clone();
            self.set_editor_text(&draft);
        }
    }

    pub fn toggle_selected_activity(&mut self) {
        if let Some(group) = ActivityGroup::from_sentinel(self.activity_selected) {
            let slot = &mut self.expanded_groups[group as usize];
            *slot = !*slot;
        } else if let Some(item) = self.activities.get_mut(self.activity_selected) {
            item.expanded = !item.expanded;
        }
    }

    pub fn cycle_focus(&mut self) {
        if self.is_welcome_screen() {
            self.focus = match self.focus {
                FocusPane::Input => FocusPane::SessionBar,
                FocusPane::SessionBar => FocusPane::ModelBadge,
                _ => FocusPane::Input,
            };
        } else {
            let activity_visible = self.side_panel_visible() && self.regions.activity.width > 0;
            let plan_visible = self.regions.plan.width > 0;
            self.focus = match (self.focus, activity_visible, plan_visible) {
                (FocusPane::Input, true, _) => FocusPane::Activity,
                (FocusPane::Activity, _, true) => FocusPane::Plan,
                (FocusPane::Activity, _, false) => FocusPane::Conversation,
                (FocusPane::Plan, _, _) => FocusPane::Conversation,
                (FocusPane::Input, false, _) => FocusPane::Conversation,
                _ => FocusPane::Input,
            };
        }
    }

    pub fn apply_ui_event(&mut self, ev: UiEvent) {
        match ev {
            UiEvent::UserMessage(text) => {
                self.status_notice = None;
                self.messages.push(ChatEntry::User { text });
                self.auto_scroll = true;
            }
            UiEvent::TurnStarted {
                turn,
                provider_id,
                model_id,
            } => {
                let _ = turn;
                self.is_busy = true;
                self.agent_status = AgentStatus::Thinking;
                self.provider_id = Some(provider_id.clone());
                self.model_id = Some(model_id.clone());
                let mut carried_reasoning = String::new();
                if let Some(idx) = self.messages.iter().rposition(|m| {
                    matches!(m, ChatEntry::Assistant { streaming: true, .. })
                }) {
                    if let ChatEntry::Assistant { reasoning, .. } = self.messages.remove(idx) {
                        carried_reasoning = reasoning;
                    }
                }
                self.messages.push(ChatEntry::Assistant {
                    model_label: format!("{provider_id}/{model_id}"),
                    reasoning: carried_reasoning,
                    text: String::new(),
                    streaming: true,
                });
                self.auto_scroll = true;
            }
            UiEvent::AssistantReasoningChunk(chunk) => {
                if let Some(ChatEntry::Assistant { reasoning, .. }) =
                    self.messages.iter_mut().rev().find(|m| {
                        matches!(m, ChatEntry::Assistant { streaming: true, .. })
                    })
                {
                    reasoning.push_str(&chunk);
                }
            }
            UiEvent::AssistantStreamChunk(chunk) => {
                self.agent_status = AgentStatus::Thinking;
                if let Some(ChatEntry::Assistant { text, .. }) =
                    self.messages.iter_mut().rev().find(|m| {
                        matches!(m, ChatEntry::Assistant { streaming: true, .. })
                    })
                {
                    text.push_str(&chunk);
                } else {
                    let label = format!(
                        "{}/{}",
                        self.provider_id.as_deref().unwrap_or("provider"),
                        self.model_id.as_deref().unwrap_or("model")
                    );
                    self.messages.push(ChatEntry::Assistant {
                        model_label: label,
                        reasoning: String::new(),
                        text: chunk,
                        streaming: true,
                    });
                }
            }
            UiEvent::ToolStarted { id, name, input } => {
                self.agent_status = AgentStatus::RunningTools;
                let summary = format_tool_running_summary(&name, &input);
                let group = ActivityGroup::from_tool(&name);
                self.activities.push(ToolActivityItem {
                    call_id: id,
                    tool_name: name,
                    summary,
                    status: ActivityStatus::Running,
                    expanded: false,
                    args: input,
                    provider: None,
                    duration_ms: None,
                    result_count: None,
                    error_detail: None,
                    output_excerpt: String::new(),
                });
                let group_count = self
                    .activities
                    .iter()
                    .filter(|a| a.group() == group)
                    .count();
                self.activity_selected = if (group == ActivityGroup::Findings || group_count >= 2)
                    && !self.is_group_expanded(group)
                {
                    group.sentinel()
                } else {
                    self.activities.len() - 1
                };
            }
            UiEvent::ToolObserved { call_id, record } => {
                if let Some(item) = self
                    .activities
                    .iter_mut()
                    .rev()
                    .find(|a| a.call_id == call_id && a.status == ActivityStatus::Running)
                {
                    let (act_status, summary) = format_tool_finished_summary(&record);
                    item.status = act_status;
                    item.summary = summary;
                    item.args = record.args;
                    item.provider = record.provider_used;
                    item.duration_ms = Some(record.duration_ms);
                    item.result_count = record.result_count;
                    item.error_detail = record.error_detail;
                    item.output_excerpt = clean_excerpt(&record.output, 700);
                }
            }
            UiEvent::ToolCompleted {
                id,
                name,
                is_error,
                preview,
            } => {
                if let Some(item) = self
                    .activities
                    .iter_mut()
                    .rev()
                    .find(|a| a.call_id == id && a.status == ActivityStatus::Running)
                {
                    item.status = if is_error {
                        ActivityStatus::Error
                    } else {
                        ActivityStatus::Success
                    };
                    if item.output_excerpt.is_empty() {
                        item.output_excerpt = preview;
                    }
                    if is_error && !item.summary.contains("failed") {
                        item.summary = format!("{name} failed");
                    }
                }
            }
            UiEvent::ApprovalRequested { request, reply } => {
                self.agent_status = AgentStatus::WaitingApproval;
                let pending = PendingApproval { request, reply };
                if self.dialog.is_none() {
                    self.dialog = Some(ActiveDialog::Approval(pending));
                } else {
                    self.approval_queue.push(pending);
                }
            }
            UiEvent::ResearchPlanUpdated(plan) => {
                self.plan = Some(plan);
            }
            UiEvent::UsageUpdated(rec) => {
                self.token_usage.input_tokens += rec.usage.input_tokens;
                self.token_usage.output_tokens += rec.usage.output_tokens;
                self.token_usage.total_tokens += rec.usage.total_tokens;
                if let Some(c) = rec.estimated_cost_usd {
                    self.has_known_cost = true;
                    *self.total_cost_usd.get_or_insert(0.0) += c;
                }
            }
            UiEvent::SourcesCountUpdated(n) => {
                self.source_count = n;
            }
            UiEvent::StatusNotice(msg) => {
                self.status_notice = Some((msg, false));
            }
            UiEvent::Warning(w) => {
                self.push_system(format!("⚠ {w}"), false);
            }
            UiEvent::ResearchCompleted { turns, final_text } => {
                self.is_busy = false;
                self.agent_status = AgentStatus::Idle;
                let _ = turns;
                if let Some(ChatEntry::Assistant {
                    text, streaming, ..
                }) = self
                    .messages
                    .iter_mut()
                    .rev()
                    .find(|m| matches!(m, ChatEntry::Assistant { streaming: true, .. }))
                {
                    if text.trim().is_empty() && !final_text.is_empty() {
                        *text = final_text;
                    }
                    *streaming = false;
                }
                self.finalize_streaming_bubbles();
                self.auto_scroll = true;
            }
            UiEvent::ResearchFailed(err) => {
                self.is_busy = false;
                self.agent_status = AgentStatus::Error;
                self.finalize_streaming_bubbles();
                self.push_system(format!("Error: {err}"), true);
            }
            UiEvent::ResearchCancelled => {
                self.is_busy = false;
                self.agent_status = AgentStatus::Cancelled;
                self.finalize_streaming_bubbles();
                self.push_system(
                    "Execution cancelled cleanly. Session state persisted; continue anytime.",
                    false,
                );
            }
            UiEvent::ModelsDiscovered {
                provider_id,
                models,
            } => {
                self.is_busy = false;
                self.agent_status = AgentStatus::Idle;
                let count = models.len();
                if let Some(ActiveDialog::ModelPicker {
                    provider_id: ref pid,
                    models: ref mut list,
                    ref mut discovering,
                    ref mut selected,
                }) = self.dialog
                {
                    if pid == &provider_id {
                        *list = models;
                        *discovering = false;
                        *selected = 0;
                    }
                }
                self.push_system(
                    format!("Discovered {count} models for '{provider_id}'."),
                    false,
                );
            }
            UiEvent::ModelsDiscoveryFailed { provider_id, error } => {
                self.is_busy = false;
                self.agent_status = AgentStatus::Idle;
                if let Some(ActiveDialog::ModelPicker {
                    provider_id: ref pid,
                    ref mut discovering,
                    ..
                }) = self.dialog
                {
                    if pid == &provider_id {
                        *discovering = false;
                    }
                }
                self.push_system(format!("Model discovery failed for '{provider_id}': {error}"), true);
            }
            UiEvent::ProviderTested {
                provider_id,
                ok,
                message,
                discovered,
            } => {
                self.is_busy = false;
                self.agent_status = AgentStatus::Idle;
                if ok {
                    self.connection_status = "connected".to_string();
                    self.push_system(format!("Provider '{provider_id}': {message}"), false);
                    if let Some(ActiveDialog::ConnectWizard(ConnectStep::Testing { .. })) =
                        self.dialog
                    {
                        self.dialog = Some(ActiveDialog::ConnectWizard(
                            ConnectStep::PickDefaultModel {
                                profile_id: provider_id,
                                models: discovered,
                                selected: 0,
                                manual_input: String::new(),
                                entering_manual: false,
                            },
                        ));
                    }
                } else {
                    self.connection_status = "auth_error".to_string();
                    self.push_system(
                        format!("Provider '{provider_id}' check failed: {message}"),
                        true,
                    );
                    if let Some(ActiveDialog::ConnectWizard(ConnectStep::Testing { .. })) =
                        self.dialog
                    {
                        self.dialog = Some(ActiveDialog::ConnectWizard(
                            ConnectStep::PickDefaultModel {
                                profile_id: provider_id,
                                models: Vec::new(),
                                selected: 0,
                                manual_input: String::new(),
                                entering_manual: true,
                            },
                        ));
                    }
                }
            }
            UiEvent::PlanGenerated(res) => {
                self.is_busy = false;
                self.agent_status = AgentStatus::Idle;
                match res {
                    Ok(plan) => {
                        self.push_system(
                            format!("Research plan updated ({} steps): {}", plan.steps.len(), plan.goal),
                            false,
                        );
                        self.plan = Some(plan);
                    }
                    Err(e) => {
                        self.push_system(format!("Failed to generate plan: {e}"), true);
                    }
                }
            }
        }
    }

    fn finalize_streaming_bubbles(&mut self) {
        for msg in &mut self.messages {
            if let ChatEntry::Assistant { streaming, .. } = msg {
                *streaming = false;
            }
        }
        self.messages.retain(|msg| {
            !matches!(
                msg,
                ChatEntry::Assistant {
                    text,
                    reasoning,
                    ..
                } if text.trim().is_empty() && reasoning.trim().is_empty()
            )
        });
    }

    pub fn close_dialog(&mut self) {
        self.dialog = None;
        if !self.approval_queue.is_empty() {
            self.dialog = Some(ActiveDialog::Approval(self.approval_queue.remove(0)));
            self.agent_status = AgentStatus::WaitingApproval;
        }
    }

    pub fn resolve_approval(&mut self, decision: ApprovalDecision) {
        if let Some(ActiveDialog::Approval(pending)) = self.dialog.take() {
            let _ = pending.reply.send(decision);
        }
        if !self.approval_queue.is_empty() {
            let next = self.approval_queue.remove(0);
            self.dialog = Some(ActiveDialog::Approval(next));
            self.agent_status = AgentStatus::WaitingApproval;
        } else if self.is_busy {
            self.agent_status = AgentStatus::RunningTools;
        } else {
            self.agent_status = AgentStatus::Idle;
        }
    }
}

fn make_editor(theme: Theme) -> TextArea<'static> {
    let mut ed = TextArea::default();
    style_editor(&mut ed, theme);
    ed
}

fn style_editor(ed: &mut TextArea<'static>, theme: Theme) {
    ed.set_placeholder_text("Ask anything... What would you like to research?");
    ed.set_placeholder_style(ratatui::style::Style::default().fg(theme.text_secondary));
    ed.set_cursor_line_style(ratatui::style::Style::default());
    ed.set_style(ratatui::style::Style::default().fg(theme.text_primary));
}

pub fn clean_session_title(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "New Research Session" {
        "New session".to_string()
    } else {
        truncate_str(trimmed, 34)
    }
}

pub fn format_context_tokens(tokens: u32) -> String {
    if tokens >= 1_000_000 {
        let m = tokens / 1_000_000;
        format!("{m}M")
    } else if tokens >= 1_000 {
        let k = tokens / 1_000;
        format!("{k}K")
    } else {
        tokens.to_string()
    }
}

pub fn format_tool_running_summary(name: &str, input: &Value) -> String {
    match name {
        "web_search" => {
            let q = input.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let short: String = q.chars().take(42).collect();
            if short.is_empty() {
                "Searching the web...".to_string()
            } else {
                format!("Searching web — \"{short}\"")
            }
        }
        "fetch_webpage" => {
            let url = input.get("url").and_then(|v| v.as_str()).unwrap_or("");
            format!("Fetching website — {}", compact_host(url))
        }
        "record_source" => {
            let title = input
                .get("title")
                .or_else(|| input.get("url"))
                .and_then(|v| v.as_str())
                .unwrap_or("source");
            format!("Saving source — {}", truncate_str(title, 36))
        }
        "record_finding" => {
            let claim = input.get("claim").and_then(|v| v.as_str()).unwrap_or("finding");
            format!("Recording finding — {}", truncate_str(claim, 36))
        }
        "update_plan_step" => {
            let step = input.get("step_number").and_then(|v| v.as_u64()).unwrap_or(0);
            format!("Updating plan step #{step}")
        }
        "read_workspace_file" => {
            let path = input.get("path").and_then(|v| v.as_str()).unwrap_or("file");
            format!("Reading workspace file — {path}")
        }
        "write_research_note" => {
            let path = input.get("path").and_then(|v| v.as_str()).unwrap_or("note");
            format!("Writing research note — {path}")
        }
        "list_workspace_files" => {
            let path = input
                .get("path")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(".");
            format!("Listing files — {path}")
        }
        other => format!("Running {other}"),
    }
}

pub fn format_tool_finished_summary(rec: &ToolExecutionRecord) -> (ActivityStatus, String) {
    let status_upper = rec.status.to_ascii_uppercase();
    if status_upper == "USER:DENIED" || status_upper == "POLICY:DENY" || status_upper == "DENIED" {
        return (
            ActivityStatus::Denied,
            format!("Denied — {}", human_tool_name(&rec.tool_name)),
        );
    }
    if status_upper.starts_with("GUARD:") || status_upper.starts_with("BUDGET:") {
        let short_err = rec
            .error_detail
            .as_deref()
            .map(|e| truncate_str(e, 46))
            .unwrap_or_else(|| status_upper.clone());
        return (ActivityStatus::Empty, short_err);
    }
    if status_upper == "ERROR" {
        let detail = match rec.tool_name.as_str() {
            "web_search" => "Search provider unavailable or failed".to_string(),
            "fetch_webpage" => {
                let u = rec.args.get("url").and_then(|v| v.as_str()).unwrap_or("");
                format!("Failed fetching {}", compact_host(u))
            }
            _ => format!("{} failed", human_tool_name(&rec.tool_name)),
        };
        return (ActivityStatus::Error, detail);
    }
    if status_upper == "EMPTY" {
        return (
            ActivityStatus::Empty,
            "Web search returned 0 results".to_string(),
        );
    }

    let is_partial = status_upper == "PARTIAL";
    let act_status = if is_partial {
        ActivityStatus::Partial
    } else {
        ActivityStatus::Success
    };

    let msg = match rec.tool_name.as_str() {
        "web_search" => {
            let n = rec.result_count.unwrap_or(0);
            if is_partial {
                format!("Web search partial — {n} results")
            } else {
                format!("Web search completed — {n} results")
            }
        }
        "fetch_webpage" => {
            let u = rec.args.get("url").and_then(|v| v.as_str()).unwrap_or("");
            if is_partial {
                format!("Extracted partial content — {}", compact_host(u))
            } else {
                format!("Extracted website — {}", compact_host(u))
            }
        }
        "record_source" => "Saved source citation".to_string(),
        "record_finding" => "Recorded evidence-backed finding".to_string(),
        "update_plan_step" => {
            let step = rec.args.get("step_number").and_then(|v| v.as_u64()).unwrap_or(0);
            let st = rec.args.get("status").and_then(|v| v.as_str()).unwrap_or("updated");
            format!("Plan step #{step} -> {st}")
        }
        "read_workspace_file" => {
            let path = rec.args.get("path").and_then(|v| v.as_str()).unwrap_or("file");
            format!("Read {path}")
        }
        "write_research_note" => {
            let path = rec.args.get("path").and_then(|v| v.as_str()).unwrap_or("note");
            format!("Saved {path}")
        }
        "list_workspace_files" => {
            let path = rec
                .args
                .get("path")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(".");
            format!("Listed {path}")
        }
        _ => format!("{} completed", human_tool_name(&rec.tool_name)),
    };
    (act_status, msg)
}

fn human_tool_name(name: &str) -> String {
    name.replace('_', " ")
}

pub(crate) fn compact_host(raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    if let Some(after_scheme) = trimmed.split("://").nth(1) {
        let host = after_scheme
            .split(&['/', '?', '#', ':'][..])
            .next()
            .unwrap_or(trimmed);
        return host.strip_prefix("www.").unwrap_or(host).to_string();
    }
    truncate_str(trimmed, 32)
}

pub fn truncate_str_pub(s: &str, max_chars: usize) -> String {
    truncate_str(s, max_chars)
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let head: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

fn clean_excerpt(raw: &str, max_chars: usize) -> String {
    let cleaned = raw
        .replace("<untrusted_external_source", "")
        .replace("</untrusted_external_source>", "");
    let lines: Vec<String> = cleaned
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .flat_map(|l| wrap_plain(l, 72))
        .collect();
    let joined = lines.join("\n");
    truncate_str(&joined, max_chars)
}

pub fn policy_badge(pol: ToolApprovalPolicy) -> &'static str {
    match pol {
        ToolApprovalPolicy::Allow => "allow",
        ToolApprovalPolicy::Ask => "ask",
        ToolApprovalPolicy::Deny => "deny",
    }
}
