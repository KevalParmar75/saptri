use crate::ui::app::{
    truncate_str_pub, ActivityGroup, ActivityRow, ActivityStatus, FocusPane, ToolActivityItem,
    UiState,
};
use crate::ui::markdown::wrap_plain;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState};
use ratatui::Frame;

const SPINNER: &[&str] = &["◈", "◆", "◇", "◆"];

pub fn render_activity(frame: &mut Frame, area: Rect, state: &mut UiState) {
    let t = state.theme;
    state.regions.activity_rows.clear();
    frame.render_widget(Paragraph::new("").style(Style::default().bg(t.surface)), area);

    if area.width < 12 || area.height < 2 {
        return;
    }

    let is_focused = state.focus == FocusPane::Activity;

    // Quiet 1-row sidebar title (no wireframe boxes)
    let hdr_rect = Rect::new(area.x, area.y, area.width, 1);
    let title_fg = if is_focused { t.accent } else { t.text_primary };
    let hint = if area.width >= 36 {
        "Click / Ctrl+E expand"
    } else {
        "Ctrl+E"
    };
    let hdr_line = Line::from(vec![
        Span::styled(
            " ◈ Activity",
            Style::default()
                .fg(title_fg)
                .bg(t.surface_alt)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  {hint}"),
            Style::default().fg(t.text_secondary).bg(t.surface_alt),
        ),
    ]);
    frame.render_widget(
        Paragraph::new(hdr_line).style(Style::default().bg(t.surface_alt)),
        hdr_rect,
    );

    let inner = Rect::new(
        area.x + 1,
        area.y + 1,
        area.width.saturating_sub(2),
        area.height.saturating_sub(1),
    );
    if inner.width < 8 || inner.height == 0 {
        return;
    }

    if state.activities.is_empty() {
        let empty = Paragraph::new(vec![
            Line::from(""),
            Line::from(Span::styled(
                " No tool calls yet in this session.",
                Style::default().fg(t.text_secondary),
            )),
            Line::from(Span::styled(
                " Web searches, page extracts, and",
                Style::default().fg(t.text_secondary),
            )),
            Line::from(Span::styled(
                " source checks appear live here.",
                Style::default().fg(t.text_secondary),
            )),
        ])
        .style(Style::default().bg(t.surface));
        frame.render_widget(empty, inner);
        state.activity_max_scroll = 0;
        state.activity_scroll = 0;
        return;
    }

    let spin_glyph = SPINNER[(state.tick_count as usize) % SPINNER.len()];
    let w = inner.width.saturating_sub(2) as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut item_line_ranges: Vec<(usize, usize, usize)> = Vec::new();
    let mut selected_line_range = (0usize, 0usize);
    let mut selected_expanded = false;

    for row in state.activity_rows_grouped() {
        let start_line = lines.len();
        match row {
            ActivityRow::Group {
                group,
                indices,
                expanded,
            } => {
                let sentinel = group.sentinel();
                let is_sel = sentinel == state.activity_selected;
                let items: Vec<&ToolActivityItem> =
                    indices.iter().filter_map(|&i| state.activities.get(i)).collect();
                let (status, label) = format_group_summary(group, &items);
                let (icon, icon_color) = status_icon(status, spin_glyph, t);
                let expand_glyph = if expanded { "▾" } else { "▸" };
                let row_bg = if is_sel && (is_focused || expanded) {
                    t.surface_alt
                } else {
                    t.surface
                };
                lines.push(
                    Line::from(vec![
                        Span::styled(
                            format!(" {expand_glyph} "),
                            Style::default().fg(if is_sel { t.accent } else { t.text_secondary }),
                        ),
                        Span::styled(format!("{icon} "), Style::default().fg(icon_color)),
                        Span::styled(
                            truncate_str_pub(&label, w.saturating_sub(6).max(8)),
                            Style::default()
                                .fg(t.text_primary)
                                .add_modifier(Modifier::BOLD),
                        ),
                    ])
                    .style(Style::default().bg(row_bg)),
                );
                item_line_ranges.push((start_line, lines.len(), sentinel));
                if is_sel {
                    selected_line_range = (start_line, lines.len());
                }
                continue;
            }
            ActivityRow::Item { idx, indented } => {
        let is_sel = idx == state.activity_selected;
        let item = &state.activities[idx];
        if is_sel {
            selected_expanded = item.expanded;
        }
        let (icon, icon_color) = status_icon(item.status, spin_glyph, t);
        let expand_glyph = if item.expanded { "▾" } else { "▸" };
        let row_bg = if is_sel && (is_focused || item.expanded) {
            t.surface_alt
        } else {
            t.surface
        };
        let indent_prefix = if indented { "   " } else { " " };

        let mut summary = if item.is_finding() {
            item.args
                .get("claim")
                .and_then(|claim| claim.as_str())
                .unwrap_or(&item.summary)
                .to_string()
        } else {
            item.summary.clone()
        };
        if let Some(ms) = item.duration_ms {
            if ms >= 100 && !item.expanded {
                summary.push_str(&format!(" ({ms}ms)"));
            }
        }
        let avail = w.saturating_sub(6 + if indented { 2 } else { 0 }).max(1);
        let wrapped = if item.expanded {
            wrap_plain(&summary, avail)
        } else {
            vec![truncate_str_pub(&summary, avail)]
        };
        for (wi, chunk) in wrapped.into_iter().enumerate() {
            if wi == 0 {
                lines.push(
                    Line::from(vec![
                        Span::styled(
                            format!("{indent_prefix}{expand_glyph} "),
                            Style::default().fg(if is_sel { t.accent } else { t.text_secondary }),
                        ),
                        Span::styled(format!("{icon} "), Style::default().fg(icon_color)),
                        Span::styled(chunk, Style::default().fg(t.text_primary)),
                    ])
                    .style(Style::default().bg(row_bg)),
                );
            } else {
                lines.push(
                    Line::from(Span::styled(
                        format!("{indent_prefix}    {chunk}"),
                        Style::default().fg(t.text_primary),
                    ))
                    .style(Style::default().bg(row_bg)),
                );
            }
        }

        if item.expanded {
            let detail_style = Style::default().fg(t.text_secondary).bg(row_bg);
            for chunk in wrap_plain(&item.tool_name, w.saturating_sub(11)) {
                lines.push(
                    Line::from(vec![
                        Span::styled("     tool: ", detail_style),
                        Span::styled(chunk, Style::default().fg(t.text_primary).bg(row_bg)),
                    ])
                    .style(Style::default().bg(row_bg)),
                );
            }
            if let Some(ref prov) = item.provider {
                for chunk in wrap_plain(prov, w.saturating_sub(15)) {
                    lines.push(
                        Line::from(vec![
                            Span::styled("     provider: ", detail_style),
                            Span::styled(chunk, Style::default().fg(t.accent).bg(row_bg)),
                        ])
                        .style(Style::default().bg(row_bg)),
                    );
                }
            }
            if let Some(ms) = item.duration_ms {
                let res_txt = item
                    .result_count
                    .map(|c| format!(" · results: {c}"))
                    .unwrap_or_default();
                for chunk in wrap_plain(&format!("duration: {ms}ms{res_txt}"), w.saturating_sub(5)) {
                    lines.push(Line::from(Span::styled(format!("     {chunk}"), detail_style)));
                }
            }
            if let Some(obj) = item.args.as_object() {
                for (k, v) in obj {
                    let val_s = v
                        .as_str()
                        .map(String::from)
                        .unwrap_or_else(|| v.to_string());
                    for chunk in wrap_plain(&format!("{k}: {val_s}"), w.saturating_sub(9)) {
                        lines.push(Line::from(Span::styled(
                            format!("     arg {chunk}"),
                            detail_style,
                        )));
                    }
                }
            }
            if let Some(ref err) = item.error_detail {
                for chunk in wrap_plain(err, w.saturating_sub(15)) {
                    lines.push(Line::from(Span::styled(
                        format!("     error: {chunk}"),
                        Style::default().fg(t.error).bg(row_bg),
                    )));
                }
            }
            if !item.output_excerpt.is_empty() {
                lines.push(Line::from(Span::styled("     output:", detail_style)));
                let output_lines: Vec<&str> = item.output_excerpt.lines().collect();
                for line in output_lines.iter().take(6) {
                    for chunk in wrap_plain(line, w.saturating_sub(7)) {
                        lines.push(Line::from(Span::styled(
                            format!("       {chunk}"),
                            Style::default().fg(t.text_primary).bg(row_bg),
                        )));
                    }
                }
                if output_lines.len() > 6 {
                    lines.push(Line::from(Span::styled(
                        "       … output truncated",
                        detail_style,
                    )));
                }
            }
        }
        item_line_ranges.push((start_line, lines.len(), idx));
        if is_sel {
            selected_line_range = (start_line, lines.len());
        }
            }
        }
    }

    let total_lines = lines.len();
    let visible_h = inner.height as usize;
    let max_scroll = total_lines.saturating_sub(visible_h);
    state.activity_max_scroll = max_scroll;
    if state.activity_auto_scroll {
        let (selected_start, selected_end) = selected_line_range;
        state.activity_scroll = if total_lines <= visible_h {
            0
        } else if selected_expanded && selected_end - selected_start <= visible_h {
            selected_end.saturating_sub(visible_h).min(max_scroll)
        } else if selected_end > visible_h {
            selected_start
                .saturating_add(1)
                .saturating_sub(visible_h)
                .min(max_scroll)
        } else {
            0
        };
    } else if state.activity_scroll > max_scroll {
        state.activity_scroll = max_scroll;
    }

    // Record visible row rects so mouse clicks expand/collapse directly without Tabbing
    let scroll = state.activity_scroll;
    for (start, end, idx) in item_line_ranges {
        let vis_start = start.max(scroll);
        let vis_end = end.min(scroll + visible_h);
        if vis_start < vis_end {
            let rel_y = (vis_start - scroll) as u16;
            let row_h = (vis_end - vis_start) as u16;
            state.regions.activity_rows.push((
                Rect::new(inner.x, inner.y + rel_y, inner.width, row_h),
                idx,
            ));
        }
    }

    let para = Paragraph::new(lines)
        .scroll((scroll as u16, 0))
        .style(Style::default().bg(t.surface));
    frame.render_widget(para, inner);

    if total_lines > visible_h {
        let mut sb_state = ScrollbarState::new(max_scroll).position(scroll);
        let scrollbar =
            Scrollbar::new(ScrollbarOrientation::VerticalRight).style(Style::default().fg(t.border));
        frame.render_stateful_widget(scrollbar, inner, &mut sb_state);
    }
}

pub fn render_plan(frame: &mut Frame, area: Rect, state: &mut UiState) {
    let Some(ref plan) = state.plan else {
        return;
    };
    let t = state.theme;
    frame.render_widget(Paragraph::new("").style(Style::default().bg(t.surface)), area);

    if area.width < 12 || area.height < 2 {
        return;
    }

    let hdr_rect = Rect::new(area.x, area.y, area.width, 1);
    let plan_focused = state.focus == FocusPane::Plan;
    let plan_color = if plan_focused { t.accent } else { t.text_primary };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            " ◈ Research Plan",
            Style::default()
                .fg(plan_color)
                .bg(t.surface_alt)
                .add_modifier(Modifier::BOLD),
        )))
        .style(Style::default().bg(t.surface_alt)),
        hdr_rect,
    );

    let inner = Rect::new(
        area.x + 1,
        area.y + 1,
        area.width.saturating_sub(2),
        area.height.saturating_sub(1),
    );
    if inner.width < 8 || inner.height == 0 {
        return;
    }

    let w = inner.width.saturating_sub(2) as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();
    for chunk in wrap_plain(&plan.goal, w.saturating_sub(2)) {
        lines.push(Line::from(Span::styled(
            format!(" {chunk}"),
            Style::default()
                .fg(t.text_primary)
                .add_modifier(Modifier::BOLD),
        )));
    }
    for (idx, step) in plan.steps.iter().enumerate() {
        let (glyph, color) = match step.status.as_str() {
            "done" => ("✓", t.success),
            "in_progress" => ("◉", t.accent),
            "failed" => ("✗", t.error),
            "skipped" => ("–", t.text_secondary),
            _ => ("○", t.text_secondary),
        };
        let label = format!("{}. {}", idx + 1, step.title);
        for (wi, chunk) in wrap_plain(&label, w.saturating_sub(5)).into_iter().enumerate() {
            if wi == 0 {
                lines.push(Line::from(vec![
                    Span::styled(format!(" {glyph} "), Style::default().fg(color)),
                    Span::styled(chunk, Style::default().fg(t.text_primary)),
                ]));
            } else {
                lines.push(Line::from(Span::styled(
                    format!("   {chunk}"),
                    Style::default().fg(t.text_primary),
                )));
            }
        }
    }

    let visible_h = inner.height as usize;
    let max_scroll = lines.len().saturating_sub(visible_h);
    state.plan_max_scroll = max_scroll;
    if state.plan_scroll > max_scroll {
        state.plan_scroll = max_scroll;
    }
    let para = Paragraph::new(lines)
        .scroll((state.plan_scroll as u16, 0))
        .style(Style::default().bg(t.surface));
    frame.render_widget(para, inner);

    if max_scroll > 0 {
        let mut sb_state = ScrollbarState::new(max_scroll).position(state.plan_scroll);
        let color = if plan_focused { t.accent } else { t.border };
        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalRight).style(Style::default().fg(color)),
            inner,
            &mut sb_state,
        );
    }
}

fn status_icon(
    status: ActivityStatus,
    spin_glyph: &'static str,
    t: crate::ui::theme::Theme,
) -> (&'static str, ratatui::style::Color) {
    match status {
        ActivityStatus::Running => (spin_glyph, t.accent),
        ActivityStatus::Success => ("✓", t.success),
        ActivityStatus::Partial | ActivityStatus::Empty => ("⚠", t.warning),
        ActivityStatus::Error | ActivityStatus::Denied => ("✗", t.error),
    }
}

fn format_group_summary(
    group: ActivityGroup,
    items: &[&ToolActivityItem],
) -> (ActivityStatus, String) {
    let n = items.len();
    let any_running = items.iter().any(|i| i.status == ActivityStatus::Running);
    let err_cnt = items
        .iter()
        .filter(|i| matches!(i.status, ActivityStatus::Error | ActivityStatus::Denied))
        .count();
    let warn_cnt = items
        .iter()
        .filter(|i| matches!(i.status, ActivityStatus::Partial | ActivityStatus::Empty))
        .count();

    let status = if any_running {
        ActivityStatus::Running
    } else if err_cnt == n {
        ActivityStatus::Error
    } else if err_cnt > 0 || warn_cnt > 0 {
        ActivityStatus::Partial
    } else {
        ActivityStatus::Success
    };

    let mut label = match group {
        ActivityGroup::Workspace => {
            if items.iter().all(|i| i.tool_name == "read_workspace_file") {
                format!("Files read ({n})")
            } else {
                format!("Workspace checks ({n})")
            }
        }
        ActivityGroup::Search => {
            let total_hits: usize = items.iter().filter_map(|i| i.result_count).sum();
            if total_hits > 0 {
                format!("Web searches ({n} · {total_hits} results)")
            } else {
                format!("Web searches ({n})")
            }
        }
        ActivityGroup::Fetch => format!("Pages fetched ({n})"),
        ActivityGroup::Sources => format!("Sources saved ({n})"),
        ActivityGroup::Findings => format!("Findings ({n})"),
        ActivityGroup::Plan => format!("Plan steps ({n})"),
        ActivityGroup::Other => format!("Tool calls ({n})"),
    };
    if !any_running && err_cnt > 0 && err_cnt < n {
        label.push_str(&format!(" · {err_cnt} failed"));
    }
    (status, label)
}
