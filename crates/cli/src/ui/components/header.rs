use crate::ui::app::{truncate_str_pub, UiState};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

pub fn render(frame: &mut Frame, area: Rect, state: &UiState) {
    if area.height == 0 || area.width < 12 {
        return;
    }
    let t = state.theme;
    let model = state
        .model_display
        .as_deref()
        .or(state.model_id.as_deref())
        .unwrap_or("no model");
    let provider = state
        .provider_display
        .as_deref()
        .or(state.provider_id.as_deref())
        .unwrap_or("unconfigured");

    let (conn_label, conn_color) = match state.connection_status.as_str() {
        "connected" | "vault(encrypted)" => ("● connected", t.success),
        "local" => ("● local", t.success),
        s if s.starts_with("env(") => ("● env key", t.success),
        "auth_error" | "missing-key" => ("▲ key required", t.warning),
        _ => ("○ unconfigured", t.text_secondary),
    };

    let sess_budget = if area.width >= 108 { 32 } else { 18 };
    let sess_title = truncate_str_pub(&state.session_title, sess_budget);
    let model_budget = if area.width >= 100 { 28 } else { 18 };
    let model_disp = truncate_str_pub(model, model_budget);
    let panel_hint = if state.side_panel_visible() {
        "F2 hide activity"
    } else {
        "F2 activity"
    };

    let mut spans = vec![
        Span::styled(" ◈ ", Style::default().fg(t.accent).add_modifier(Modifier::BOLD)),
        Span::styled(
            "Saptri",
            Style::default()
                .fg(t.text_primary)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  ·  ", Style::default().fg(t.text_secondary)),
        Span::styled(sess_title, Style::default().fg(t.text_primary)),
    ];

    if area.width >= 68 {
        spans.push(Span::styled("  ·  ", Style::default().fg(t.text_secondary)));
        spans.push(Span::styled(
            state.research_mode.label(),
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(" · ", Style::default().fg(t.text_secondary)));
        spans.push(Span::styled(model_disp, Style::default().fg(t.text_primary)));
        if area.width >= 96 {
            spans.push(Span::styled(
                format!(" ({provider})"),
                Style::default().fg(t.text_secondary),
            ));
        }
    }

    let used: usize = spans
        .iter()
        .map(|s| UnicodeWidthStr::width(s.content.as_ref()))
        .sum();
    let right_full = format!("{conn_label}  ·  {panel_hint} ");
    let right_compact = format!("{conn_label} ");
    let right_min = conn_label.chars().next().map(String::from).unwrap_or_default();
    let right = [right_full.as_str(), right_compact.as_str(), right_min.as_str()]
        .into_iter()
        .find(|right| area.width as usize >= used + UnicodeWidthStr::width(*right) + 1);
    if let Some(right) = right {
        let width = UnicodeWidthStr::width(right);
        spans.push(Span::raw(" ".repeat((area.width as usize).saturating_sub(used + width))));
        spans.push(Span::styled(right, Style::default().fg(conn_color)));
    }

    let para = Paragraph::new(Line::from(spans)).style(Style::default().bg(t.surface).fg(t.text_primary));
    frame.render_widget(para, area);
}
