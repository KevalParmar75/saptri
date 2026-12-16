use crate::ui::app::{AgentStatus, UiState};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

pub fn render(frame: &mut Frame, area: Rect, state: &UiState) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let t = state.theme;
    let short_sid: String = state.session_id.chars().take(8).collect();

    let (st_icon, st_color) = match state.agent_status {
        AgentStatus::Idle => ("○", t.success),
        AgentStatus::Thinking | AgentStatus::RunningTools => ("◉", t.accent),
        AgentStatus::WaitingApproval => ("!", t.warning),
        AgentStatus::Cancelled => ("■", t.warning),
        AgentStatus::Error => ("✗", t.error),
    };

    let mut spans = vec![
        Span::styled(format!(" {st_icon} "), Style::default().fg(st_color)),
        Span::styled(
            state.agent_status.label(),
            Style::default().fg(st_color).add_modifier(Modifier::BOLD),
        ),
    ];
    let width = area.width as usize;
    let used = |spans: &[Span]| -> usize {
        spans
            .iter()
            .map(|s| UnicodeWidthStr::width(s.content.as_ref()))
            .sum()
    };
    if width >= 52 {
        spans.push(Span::styled("  │  ", Style::default().fg(t.border)));
        spans.push(Span::styled(
            format!("ses:{short_sid}"),
            Style::default().fg(t.text_secondary),
        ));
    }
    if width >= 30 {
        spans.push(Span::styled("  │  ", Style::default().fg(t.border)));
        spans.push(Span::styled(
            format!("sources: {}", state.source_count),
            Style::default().fg(t.text_primary),
        ));
    }

    if state.token_usage.total_tokens > 0 && width >= 44 {
        let tokens = if width >= 92 {
            format!(
                "tokens: {} ({} in/{} out)",
                state.token_usage.total_tokens,
                state.token_usage.input_tokens,
                state.token_usage.output_tokens
            )
        } else {
            format!("tokens: {}", state.token_usage.total_tokens)
        };
        spans.push(Span::styled("  │  ", Style::default().fg(t.border)));
        spans.push(Span::styled(tokens, Style::default().fg(t.text_secondary)));
        if state.has_known_cost {
            if let Some(cost) = state.total_cost_usd {
                spans.push(Span::styled(
                    format!(" ${cost:.4}"),
                    Style::default().fg(t.success),
                ));
            }
        }
    }

    let rem = width.saturating_sub(used(&spans));
    let hint_candidates = [
        "Wheel / PgUp·PgDn Scroll · F3/Ctrl+P Palette · F4 Models · F6/Shift+Tab Mode · F7/Ctrl+N New · Ctrl+C Cancel",
        "Wheel / PgUp·PgDn Scroll · F3/Ctrl+P Palette · F6/Shift+Tab Mode · Ctrl+C Cancel",
        "PgUp·PgDn Scroll · F3/Ctrl+P Palette · Ctrl+C Cancel",
        "F3/Ctrl+P Menu",
    ];
    if let Some(chosen) = hint_candidates
        .iter()
        .find(|h| rem >= UnicodeWidthStr::width(**h) + 6)
    {
        spans.push(Span::styled("  │  ", Style::default().fg(t.border)));
        spans.push(Span::styled(*chosen, Style::default().fg(t.text_secondary)));
    }

    let para = Paragraph::new(Line::from(spans))
        .style(Style::default().bg(t.surface_alt).fg(t.text_primary));
    frame.render_widget(para, area);
}
