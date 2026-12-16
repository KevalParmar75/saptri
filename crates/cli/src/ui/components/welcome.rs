use crate::ui::app::{truncate_str_pub, FocusPane, UiState};
use crate::ui::markdown::wrap_plain;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const LOGO_SAP: [&str; 3] = [
    "  ▄▀▀▀▀ ▄▄▄  ▄▄▄ ",
    "   ▀▀▀▄  ▄▄█ █  █",
    "  ▄▄▄▄▀ ▀▄▄█ █▀▀ ",
];

const LOGO_TRI: [&str; 3] = [
    "  █   ▄▄▄ ▀",
    " ▀█▀▀ █▀  █",
    "  ▀▄▄ █   █",
];

pub fn render(frame: &mut Frame, area: Rect, state: &mut UiState) -> Rect {
    let t = state.theme;
    frame.render_widget(Paragraph::new("").style(Style::default().bg(t.bg)), area);

    let top_h = 1;
    let footer_h = 1;
    let body_avail = area.height.saturating_sub(top_h + footer_h);

    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(top_h),
            Constraint::Min(body_avail.max(4)),
            Constraint::Length(footer_h),
        ])
        .split(area);

    render_top_nav(frame, outer[0], state);
    let composer_rect = render_center_hero(frame, outer[1], state);
    render_footer(frame, outer[2], state);
    composer_rect
}

fn render_top_nav(frame: &mut Frame, area: Rect, state: &mut UiState) {
    state.regions.welcome_sessions.clear();
    if area.width < 12 || area.height == 0 {
        return;
    }
    let t = state.theme;
    let bar_focused = state.focus == FocusPane::SessionBar && state.dialog.is_none();
    let session_count = state.recent_sessions.len();
    let new_cursor = bar_focused && state.session_bar_cursor >= session_count;
    let max_tabs: usize = if area.width >= 100 {
        4
    } else if area.width >= 70 {
        2
    } else {
        1
    };
    let tab_count = max_tabs.saturating_sub(usize::from(new_cursor)).max(if new_cursor { 0 } else { 1 });
    let start = if new_cursor {
        session_count.saturating_sub(tab_count)
    } else if bar_focused {
        state
            .session_bar_cursor
            .saturating_sub(tab_count.saturating_sub(1))
            .min(session_count.saturating_sub(1))
    } else {
        0
    };

    let new_label = if area.width >= 40 { " + New session " } else { " + New " };
    let new_w = UnicodeWidthStr::width(new_label) as u16;
    let tab_budget = (area.width.saturating_sub(new_w + 2) as usize)
        .checked_div(tab_count.max(1))
        .unwrap_or(1)
        .min(30);
    let mut spans = vec![Span::styled(" ", Style::default().bg(t.bg))];
    let mut x_cursor = area.x + 1;

    for (idx, tab) in state
        .recent_sessions
        .iter()
        .enumerate()
        .skip(start)
        .take(tab_count)
    {
        if x_cursor >= area.right().saturating_sub(1) {
            break;
        }
        let is_cursor = bar_focused && state.session_bar_cursor == idx;
        let bg = if is_cursor {
            t.accent
        } else if tab.is_active {
            t.surface_alt
        } else {
            t.bg
        };
        let fg = if is_cursor {
            t.bg
        } else if tab.is_active {
            t.text_primary
        } else {
            t.text_secondary
        };
        let glyph = if tab.is_active { "◈ " } else { "" };
        let title_budget = tab_budget.saturating_sub(UnicodeWidthStr::width(glyph) + 2);
        let label = format!(" {glyph}{} ", truncate_str_pub(&tab.title, title_budget));
        let remaining = area.right() - x_cursor;
        let label = truncate_display(&label, remaining.saturating_sub(1) as usize);
        let label_w = UnicodeWidthStr::width(label.as_str()) as u16;
        if label_w == 0 {
            break;
        }
        state.regions.welcome_sessions.push((
            Rect::new(x_cursor, area.y, label_w, 1),
            Some(tab.id.clone()),
        ));
        x_cursor = x_cursor.saturating_add(label_w + 1);
        let mut style = Style::default().fg(fg).bg(bg);
        if tab.is_active || is_cursor {
            style = style.add_modifier(Modifier::BOLD);
        }
        spans.push(Span::styled(label, style));
        spans.push(Span::styled(" ", Style::default().bg(t.bg)));
    }

    let new_bg = if new_cursor { t.accent } else { t.surface };
    let new_fg = if new_cursor { t.bg } else { t.text_primary };
    if x_cursor < area.right() {
        let label = truncate_display(new_label, (area.right() - x_cursor) as usize);
        let width = UnicodeWidthStr::width(label.as_str()) as u16;
        state
            .regions
            .welcome_sessions
            .push((Rect::new(x_cursor, area.y, width, 1), None));
        spans.push(Span::styled(
            label,
            Style::default()
                .fg(new_fg)
                .bg(new_bg)
                .add_modifier(Modifier::BOLD),
        ));
        x_cursor = x_cursor.saturating_add(width);
    }

    let hint = "  ←/→ select · Enter open · Esc editor";
    if bar_focused && area.right().saturating_sub(x_cursor) > UnicodeWidthStr::width(hint) as u16 {
        spans.push(Span::styled(
            hint,
            Style::default().fg(t.text_secondary).bg(t.bg),
        ));
    }

    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(t.bg)),
        area,
    );
}

fn render_center_hero(frame: &mut Frame, area: Rect, state: &mut UiState) -> Rect {
    let t = state.theme;
    let max_card_w = if area.width >= 96 {
        82
    } else {
        area.width.saturating_sub(4).max(20)
    }
    .min(area.width);
    let card_x = area.x + area.width.saturating_sub(max_card_w) / 2;
    let notice_lines = state.status_notice.as_ref().map(|(msg, is_err)| {
        (
            wrap_plain(msg, max_card_w as usize),
            *is_err,
        )
    });
    let notice_h = notice_lines
        .as_ref()
        .map(|(lines, _)| lines.len().min(4) as u16)
        .unwrap_or(0);

    let use_block_wordmark = area.width >= 66 && area.height >= 17;
    let use_compact_wordmark = !use_block_wordmark && area.width >= 38;
    let wordmark_h: u16 = if use_block_wordmark { 3 } else { 1 };
    let show_tagline = area.height >= 14;
    let tagline_h: u16 = if show_tagline { 1 } else { 0 };
    let gap_after_logo: u16 = if area.height >= 18 { 2 } else { 1 };

    let editor_lines = (state.editor.lines().len().clamp(1, 5)) as u16;
    let pad_top: u16 = if area.height >= 20 { 1 } else { 0 };
    let pad_mid: u16 = if area.height >= 22 { 1 } else { 0 };
    let composer_h: u16 = pad_top + editor_lines + pad_mid + 1;
    let ws_row_h: u16 = 1;

    let total_block_h =
        wordmark_h + tagline_h + gap_after_logo + composer_h + 1 + ws_row_h + notice_h;
    let top_pad = area.height.saturating_sub(total_block_h) / 2;

    let mut y = area.y + top_pad;

    // 1. Wordmark
    let wm_rect = Rect::new(area.x, y, area.width, wordmark_h.min(area.bottom().saturating_sub(y)));
    if use_block_wordmark {
        let mut wm_lines = Vec::with_capacity(3);
        for row in 0..3 {
            let mark = if row == 1 { "◈" } else { " " };
            wm_lines.push(Line::from(vec![
                Span::styled(mark, Style::default().fg(t.accent).add_modifier(Modifier::BOLD)),
                Span::styled(
                    LOGO_SAP[row],
                    Style::default()
                        .fg(if row == 2 { t.text_secondary } else { t.text_primary })
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    LOGO_TRI[row],
                    Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
                ),
            ]));
        }
        frame.render_widget(
            Paragraph::new(wm_lines)
                .alignment(Alignment::Center)
                .style(Style::default().bg(t.bg)),
            wm_rect,
        );
    } else if use_compact_wordmark {
        let line = Line::from(vec![
            Span::styled("◈  ", Style::default().fg(t.accent).add_modifier(Modifier::BOLD)),
            Span::styled(
                "S A P ",
                Style::default()
                    .fg(t.text_primary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "T R I",
                Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
            ),
        ]);
        frame.render_widget(
            Paragraph::new(line)
                .alignment(Alignment::Center)
                .style(Style::default().bg(t.bg)),
            wm_rect,
        );
    } else {
        let line = Line::from(vec![
            Span::styled("◈ ", Style::default().fg(t.accent).add_modifier(Modifier::BOLD)),
            Span::styled(
                "Saptri",
                Style::default()
                    .fg(t.text_primary)
                    .add_modifier(Modifier::BOLD),
            ),
        ]);
        frame.render_widget(
            Paragraph::new(line)
                .alignment(Alignment::Center)
                .style(Style::default().bg(t.bg)),
            wm_rect,
        );
    }
    y += wordmark_h;

    // 2. Tagline
    if show_tagline && y < area.bottom() {
        let tag_rect = Rect::new(area.x, y, area.width, 1);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "Intelligence through evidence.",
                Style::default().fg(t.text_secondary),
            )))
            .alignment(Alignment::Center)
            .style(Style::default().bg(t.bg)),
            tag_rect,
        );
        y += 1;
    }

    y = y.saturating_add(gap_after_logo).min(area.bottom());

    // 3. Elevated Composer Card (left accent bar + surface bg + mode/model row)
    let actual_composer_h = composer_h.min(area.bottom().saturating_sub(y));
    let composer_rect = Rect::new(card_x, y, max_card_w, actual_composer_h);
    render_composer_card(frame, composer_rect, state, pad_top, editor_lines);
    y += actual_composer_h;

    // 4. Workspace & Keyboard Hints Row cleanly below composer
    if y + 1 < area.bottom() {
        y += 1;
        let ws_rect = Rect::new(card_x, y, max_card_w, 1);
        render_workspace_hints(frame, ws_rect, state);
        y += 1;
    } else if y < area.bottom() {
        let ws_rect = Rect::new(card_x, y, max_card_w, 1);
        render_workspace_hints(frame, ws_rect, state);
        y += 1;
    }

    // 5. Optional subtle feedback notice (model switched, error, clear view)
    if let Some((messages, is_err)) = notice_lines {
        let notice_y = y.saturating_add(1).min(area.bottom());
        let height = (messages.len() as u16).min(area.bottom().saturating_sub(notice_y));
        if height > 0 {
            let color = if is_err { t.error } else { t.text_secondary };
            let lines = messages
                .into_iter()
                .take(height as usize)
                .map(|msg| Line::from(Span::styled(msg, Style::default().fg(color))));
            frame.render_widget(
                Paragraph::new(lines.collect::<Vec<_>>()).style(Style::default().bg(t.bg)),
                Rect::new(card_x, notice_y, max_card_w, height),
            );
        }
    }

    composer_rect
}

fn render_composer_card(
    frame: &mut Frame,
    area: Rect,
    state: &mut UiState,
    pad_top: u16,
    editor_lines: u16,
) {
    if area.width < 8 || area.height < 2 {
        return;
    }
    let t = state.theme;
    let input_focused = state.focus == FocusPane::Input && state.dialog.is_none();
    let badge_focused = state.focus == FocusPane::ModelBadge && state.dialog.is_none();
    let accent_color = if input_focused || badge_focused {
        t.accent
    } else {
        t.border
    };

    // Fill surface background across entire card
    frame.render_widget(
        Paragraph::new("").style(Style::default().bg(t.surface)),
        area,
    );

    // Draw sleek 1-cell left accent bar across full card height
    let stripe_rect = Rect::new(area.x, area.y, 1, area.height);
    let stripe_lines: Vec<Line<'static>> = (0..area.height)
        .map(|_| Line::from(Span::styled("┃", Style::default().fg(accent_color).bg(t.surface))))
        .collect();
    frame.render_widget(Paragraph::new(stripe_lines), stripe_rect);

    let inner_x = area.x + 2;
    let inner_w = area.width.saturating_sub(3);
    if inner_w < 4 {
        return;
    }

    // Render TextArea inside card
    let ed_y = area.y + pad_top.min(area.height.saturating_sub(2));
    let avail_ed_h = area
        .height
        .saturating_sub((ed_y - area.y) + 1)
        .min(editor_lines)
        .max(1);
    let ed_rect = Rect::new(inner_x, ed_y, inner_w, avail_ed_h);

    if input_focused {
        state
            .editor
            .set_cursor_style(Style::default().bg(t.accent).fg(t.bg));
    } else {
        state.editor.set_cursor_style(Style::default());
    }
    state
        .editor
        .set_style(Style::default().bg(t.surface).fg(t.text_primary));
    frame.render_widget(&state.editor, ed_rect);

    // Bottom info row inside composer: Mode · Model (Context) · Provider · Reasoning
    let info_y = area.bottom().saturating_sub(1);
    state.regions.welcome_model_badge = Rect::default();
    if info_y > ed_y {
        let info_rect = Rect::new(inner_x, info_y, inner_w, 1);
        state.regions.welcome_model_badge = info_rect;
        let mut spans = vec![
            Span::styled(
                state.research_mode.label(),
                Style::default()
                    .fg(t.accent)
                    .bg(t.surface)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ·  ", Style::default().fg(t.text_secondary).bg(t.surface)),
        ];

        let model_bg = if badge_focused { t.accent } else { t.surface };
        let model_fg = if badge_focused { t.bg } else { t.text_primary };
        let prov_fg = if badge_focused { t.bg } else { t.text_secondary };

        if let (Some(ref pid), Some(ref mid)) = (&state.provider_id, &state.model_id) {
            let m_name = state.model_display.as_deref().unwrap_or(mid);
            let p_name = state.provider_display.as_deref().unwrap_or(pid);
            let ctx_suffix = state
                .model_context_label
                .as_ref()
                .map(|c| format!(" ({c})"))
                .unwrap_or_default();
            let model_budget = (inner_w as usize)
                .saturating_sub(UnicodeWidthStr::width(state.research_mode.label()) + 5)
                .min(36);
            let model_text = truncate_display(&format!("{m_name}{ctx_suffix}"), model_budget);
            spans.push(Span::styled(
                model_text,
                Style::default()
                    .fg(model_fg)
                    .bg(model_bg)
                    .add_modifier(Modifier::BOLD),
            ));
            if inner_w >= 52 {
                spans.push(Span::styled(
                    format!("  {}", truncate_display(p_name, 20)),
                    Style::default().fg(prov_fg).bg(model_bg),
                ));
            }
            if inner_w >= 72 {
                if let Some(ref reason) = state.reasoning_mode_label {
                    spans.push(Span::styled(
                        "  ·  ",
                        Style::default().fg(t.text_secondary).bg(t.surface),
                    ));
                    spans.push(Span::styled(
                        reason.clone(),
                        Style::default()
                            .fg(t.warning)
                            .bg(t.surface)
                            .add_modifier(Modifier::BOLD),
                    ));
                }
            }
        } else {
            let message = if inner_w >= 48 {
                "No model configured — run /connect"
            } else {
                "No model · /connect"
            };
            spans.push(Span::styled(
                message,
                Style::default().fg(t.warning).bg(model_bg),
            ));
        }

        if badge_focused && inner_w >= 60 {
            spans.push(Span::styled(
                "  [Enter change model]",
                Style::default().fg(t.accent).bg(t.surface),
            ));
        }

        frame.render_widget(
            Paragraph::new(Line::from(spans)).style(Style::default().bg(t.surface)),
            info_rect,
        );
    }
}

fn render_workspace_hints(frame: &mut Frame, area: Rect, state: &UiState) {
    if area.height == 0 || area.width < 12 {
        return;
    }
    let t = state.theme;
    let hints = if area.width >= 82 {
        "F6/Shift+Tab mode   F4/Ctrl+M models   F3/Ctrl+P commands"
    } else if area.width >= 58 {
        "F6/Shift+Tab mode   F4 models   F3 commands"
    } else {
        "F3/Ctrl+P menu"
    };

    let hint_len = UnicodeWidthStr::width(hints);
    let max_ws = (area.width as usize).saturating_sub(hint_len + 2);
    let ws = truncate_display(&state.workspace_display, max_ws);
    let pad = (area.width as usize).saturating_sub(UnicodeWidthStr::width(ws.as_str()) + hint_len);

    let line = Line::from(vec![
        Span::styled(ws, Style::default().fg(t.text_secondary)),
        Span::raw(" ".repeat(pad)),
        Span::styled(hints, Style::default().fg(t.text_secondary)),
    ]);

    frame.render_widget(Paragraph::new(line).style(Style::default().bg(t.bg)), area);
}

fn render_footer(frame: &mut Frame, area: Rect, state: &UiState) {
    if area.height == 0 || area.width < 16 {
        return;
    }
    let t = state.theme;
    let (conn_label, conn_color) = match state.connection_status.as_str() {
        "connected" | "vault(encrypted)" => ("● connected", t.success),
        s if s.starts_with("env(") => ("● env key", t.success),
        "local" => ("● local", t.success),
        "auth_error" | "missing-key" => ("▲ key required", t.warning),
        _ => ("○ unconfigured", t.text_secondary),
    };

    let left = format!(" ◈ Saptri  {conn_label}");
    let right = format!("F7/Ctrl+N new   v{} ", state.version);
    let pad = (area.width as usize)
        .saturating_sub(UnicodeWidthStr::width(left.as_str()) + UnicodeWidthStr::width(right.as_str()));

    let line = Line::from(vec![
        Span::styled(" ◈ Saptri  ", Style::default().fg(t.text_secondary)),
        Span::styled(conn_label, Style::default().fg(conn_color)),
        Span::raw(" ".repeat(pad)),
        Span::styled("F7/Ctrl+N", Style::default().fg(t.text_primary)),
        Span::styled(" new   ", Style::default().fg(t.text_secondary)),
        Span::styled(format!("v{} ", state.version), Style::default().fg(t.text_secondary)),
    ]);

    frame.render_widget(Paragraph::new(line).style(Style::default().bg(t.bg)), area);
}

fn truncate_display(value: &str, max_width: usize) -> String {
    let value = value.trim();
    if UnicodeWidthStr::width(value) <= max_width {
        return value.to_string();
    }
    if max_width == 0 {
        return String::new();
    }
    let mut result = String::new();
    let mut width = 0;
    for ch in value.chars() {
        let ch_width = UnicodeWidthChar::width(ch).unwrap_or(0);
        if width + ch_width > max_width.saturating_sub(1) {
            break;
        }
        result.push(ch);
        width += ch_width;
    }
    result.push('…');
    result
}
