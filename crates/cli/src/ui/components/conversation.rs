use crate::ui::app::{
    compact_host, ActivityStatus, AgentStatus, ChatEntry, FocusPane, UiState,
};
use crate::ui::markdown::{render_markdown, wrap_plain};
use crate::ui::theme::Theme;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState};
use ratatui::Frame;

pub fn render(frame: &mut Frame, area: Rect, state: &mut UiState) {
    let t = state.theme;
    frame.render_widget(Paragraph::new("").style(Style::default().bg(t.bg)), area);

    if area.width < 10 || area.height < 2 {
        return;
    }

    // Center conversation smoothly when side panel is hidden on wide displays; gentle side gutter always
    let side_hidden = !state.side_panel_visible();
    let target_w = if side_hidden && area.width > 96 {
        92
    } else {
        area.width.saturating_sub(3).max(8)
    };
    let x_offset = if side_hidden && area.width > target_w + 4 {
        (area.width - target_w) / 2
    } else {
        2
    };

    let inner = Rect::new(
        area.x + x_offset,
        area.y + 1,
        target_w.min(area.width.saturating_sub(x_offset + 1)),
        area.height.saturating_sub(1),
    );
    if inner.width < 8 || inner.height == 0 {
        return;
    }

    let content_width = inner.width.saturating_sub(2) as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();
    let cursor = if (state.tick_count / 3) % 2 == 0 {
        "▌"
    } else {
        " "
    };

    for (idx, entry) in state.messages.iter().enumerate() {
        if idx > 0 {
            lines.push(Line::from(""));
        }
        match entry {
            ChatEntry::User { text } => {
                lines.push(Line::from(vec![
                    Span::styled(
                        "› ",
                        Style::default()
                            .fg(t.accent)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        "You",
                        Style::default()
                            .fg(t.accent)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]));
                for raw_line in text.lines() {
                    for w in wrap_plain(raw_line, content_width.saturating_sub(2)) {
                        lines.push(Line::from(Span::styled(
                            format!("  {w}"),
                            Style::default().fg(t.text_primary),
                        )));
                    }
                }
            }
            ChatEntry::Assistant {
                model_label,
                reasoning,
                text,
                streaming,
            } => {
                if *streaming && text.is_empty() && !state.show_reasoning {
                    let mut spans = node_link_spans(state.tick_count, t);
                    spans.push(Span::raw("  "));
                    spans.push(Span::styled(
                        live_phase_label(state),
                        Style::default()
                            .fg(t.text_primary)
                            .add_modifier(Modifier::ITALIC),
                    ));
                    spans.push(Span::styled(
                        format!("  {model_label}"),
                        Style::default().fg(t.text_secondary),
                    ));
                    if !reasoning.trim().is_empty() {
                        spans.push(Span::styled(
                            "  · Ctrl+R expand",
                            Style::default().fg(t.text_secondary),
                        ));
                    }
                    lines.push(Line::from(spans));
                } else {
                    let mut hdr = vec![
                        Span::styled(
                            "◈ ",
                            Style::default()
                                .fg(t.success)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            "Saptri",
                            Style::default()
                                .fg(t.text_primary)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            format!("  {model_label}"),
                            Style::default().fg(t.text_secondary),
                        ),
                    ];
                    if *streaming {
                        hdr.push(Span::styled("  streaming", Style::default().fg(t.accent)));
                    }
                    lines.push(Line::from(hdr));

                    if !reasoning.trim().is_empty() {
                        let summary = if state.show_reasoning {
                            "  ▾ Thinking · Ctrl+R collapse"
                        } else {
                            "  ▸ Thinking · Ctrl+R expand"
                        };
                        lines.push(Line::from(Span::styled(
                            summary,
                            Style::default()
                                .fg(t.text_secondary)
                                .add_modifier(Modifier::ITALIC),
                        )));
                        if state.show_reasoning {
                            for raw_line in reasoning.lines().take(12) {
                                for w in wrap_plain(raw_line, content_width.saturating_sub(4)) {
                                    lines.push(Line::from(Span::styled(
                                        format!("  │ {w}"),
                                        Style::default()
                                            .fg(t.text_secondary)
                                            .add_modifier(Modifier::ITALIC),
                                    )));
                                }
                            }
                            if reasoning.lines().count() > 12 {
                                lines.push(Line::from(Span::styled(
                                    "  │ … reasoning truncated",
                                    Style::default()
                                        .fg(t.text_secondary)
                                        .add_modifier(Modifier::ITALIC),
                                )));
                            }
                        }
                    }

                    if !text.is_empty() {
                        let display_text = if *streaming {
                            format!("{text}{cursor}")
                        } else {
                            text.clone()
                        };
                        let md_lines = render_markdown(&display_text, content_width, t);
                        lines.extend(md_lines);
                    } else if *streaming && reasoning.is_empty() {
                        lines.push(Line::from(Span::styled(
                            format!("  {cursor}"),
                            Style::default().fg(t.accent),
                        )));
                    }
                }
            }
            ChatEntry::System { text, is_error } => {
                let color = if *is_error {
                    t.error
                } else if text.starts_with('⚠') {
                    t.warning
                } else {
                    t.text_secondary
                };
                for raw_line in text.lines() {
                    for w in wrap_plain(raw_line, content_width.saturating_sub(3)) {
                        lines.push(Line::from(vec![
                            Span::styled("  │ ", Style::default().fg(color)),
                            Span::styled(w, Style::default().fg(color)),
                        ]));
                    }
                }
            }
        }
    }

    let total_lines = lines.len();
    let visible_h = inner.height as usize;
    let max_scroll = total_lines.saturating_sub(visible_h);
    state.conv_max_scroll = max_scroll;
    if state.auto_scroll || state.conv_scroll > max_scroll {
        state.conv_scroll = max_scroll;
    }

    let para = Paragraph::new(lines)
        .scroll((state.conv_scroll as u16, 0))
        .style(Style::default().bg(t.bg).fg(t.text_primary));
    frame.render_widget(para, inner);

    if total_lines > visible_h {
        let mut sb_state = ScrollbarState::new(max_scroll).position(state.conv_scroll);
        let sb_color = if state.focus == FocusPane::Conversation {
            t.accent
        } else {
            t.border
        };
        let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .style(Style::default().fg(sb_color));
        frame.render_stateful_widget(scrollbar, inner, &mut sb_state);
    }
}

/// Option 3 (Constellation / Node Link): a 3-cell connected-node pulse unique to Saptri.
fn node_link_spans(tick_count: u64, t: Theme) -> Vec<Span<'static>> {
    match (tick_count as usize) % 6 {
        0 => vec![
            Span::styled("∘", Style::default().fg(t.text_secondary)),
            Span::styled("─", Style::default().fg(t.border)),
            Span::styled("∘", Style::default().fg(t.text_secondary)),
        ],
        1 => vec![
            Span::styled("•", Style::default().fg(t.text_primary)),
            Span::styled("─", Style::default().fg(t.text_secondary)),
            Span::styled("∘", Style::default().fg(t.text_secondary)),
        ],
        2 => vec![
            Span::styled("◈", Style::default().fg(t.accent).add_modifier(Modifier::BOLD)),
            Span::styled("─", Style::default().fg(t.text_secondary)),
            Span::styled("∘", Style::default().fg(t.text_secondary)),
        ],
        3 => vec![
            Span::styled("•", Style::default().fg(t.text_primary)),
            Span::styled("─", Style::default().fg(t.accent)),
            Span::styled("◈", Style::default().fg(t.accent).add_modifier(Modifier::BOLD)),
        ],
        4 => vec![
            Span::styled("∘", Style::default().fg(t.text_secondary)),
            Span::styled("─", Style::default().fg(t.text_secondary)),
            Span::styled("•", Style::default().fg(t.text_primary)),
        ],
        _ => vec![
            Span::styled("∘", Style::default().fg(t.text_secondary)),
            Span::styled("─", Style::default().fg(t.border)),
            Span::styled("∘", Style::default().fg(t.text_secondary)),
        ],
    }
}

fn live_phase_label(state: &UiState) -> String {
    if state.agent_status == AgentStatus::WaitingApproval {
        return "Waiting for approval…".to_string();
    }
    if let Some(running) = state
        .activities
        .iter()
        .rev()
        .find(|a| a.status == ActivityStatus::Running)
    {
        return match running.tool_name.as_str() {
            "web_search" => "Searching web…".to_string(),
            "fetch_webpage" => {
                let u = running.args.get("url").and_then(|v| v.as_str()).unwrap_or("");
                let host = compact_host(u);
                if host.is_empty() {
                    "Reading page…".to_string()
                } else {
                    format!("Reading {host}…")
                }
            }
            "list_workspace_files" | "read_workspace_file" | "write_research_note" => {
                "Reading workspace…".to_string()
            }
            "record_source" => "Saving source…".to_string(),
            "record_finding" => "Recording finding…".to_string(),
            "update_plan_step" => "Updating plan…".to_string(),
            _ => "Running tool…".to_string(),
        };
    }
    "Thinking…".to_string()
}
