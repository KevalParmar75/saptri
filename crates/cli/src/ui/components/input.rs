use crate::ui::app::{truncate_str_pub, FocusPane, UiState};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

pub fn render_input(frame: &mut Frame, area: Rect, state: &mut UiState) -> Rect {
    if area.width < 8 || area.height < 2 {
        return area;
    }
    let t = state.theme;
    frame.render_widget(Paragraph::new("").style(Style::default().bg(t.bg)), area);

    // Center & inset the composer card symmetrically with breathing space
    let side_hidden = !state.side_panel_visible();
    let max_card_w = if side_hidden && area.width > 96 {
        92
    } else {
        area.width.saturating_sub(4).max(16)
    }
    .min(area.width);
    let card_x = if side_hidden && area.width > max_card_w + 4 {
        area.x + (area.width - max_card_w) / 2
    } else {
        area.x + 2.min(area.width.saturating_sub(max_card_w))
    };

    let has_outer_gaps = area.height >= 5;
    let card_y = if has_outer_gaps { area.y + 1 } else { area.y };
    let card_h = if has_outer_gaps {
        area.height.saturating_sub(2)
    } else {
        area.height
    };
    let card_rect = Rect::new(card_x, card_y, max_card_w, card_h);

    let is_focused = state.focus == FocusPane::Input && state.dialog.is_none();
    let accent_color = if is_focused { t.accent } else { t.border };

    // Elevated surface background so the active composer stands out unmistakably
    frame.render_widget(
        Paragraph::new("").style(Style::default().bg(t.surface_alt)),
        card_rect,
    );

    let stripe_rect = Rect::new(card_rect.x, card_rect.y, 1, card_rect.height);
    let stripe_lines: Vec<Line<'static>> = (0..card_rect.height)
        .map(|_| {
            Line::from(Span::styled(
                "┃",
                Style::default().fg(accent_color).bg(t.surface_alt),
            ))
        })
        .collect();
    frame.render_widget(Paragraph::new(stripe_lines), stripe_rect);

    let inner_x = card_rect.x + 2;
    let inner_w = card_rect.width.saturating_sub(3);
    if inner_w < 4 {
        return card_rect;
    }

    let pad_top: u16 = if card_rect.height >= 3 { 1 } else { 0 };
    let ed_y = card_rect.y + pad_top;
    let ed_h = card_rect.height.saturating_sub(pad_top + 1).max(1);
    let ed_rect = Rect::new(inner_x, ed_y, inner_w, ed_h);

    if is_focused {
        state
            .editor
            .set_cursor_style(Style::default().bg(t.accent).fg(t.bg));
    } else {
        state.editor.set_cursor_style(Style::default());
    }
    state
        .editor
        .set_style(Style::default().bg(t.surface_alt).fg(t.text_primary));
    frame.render_widget(&state.editor, ed_rect);

    let meta_y = card_rect.bottom().saturating_sub(1);
    if meta_y > ed_y || card_rect.height == 2 {
        let meta_rect = Rect::new(inner_x, meta_y, inner_w, 1);
        let hints: &[&str] = if state.is_busy {
            &["research running · Ctrl+C cancel", "Ctrl+C cancel"]
        } else if is_focused {
            &[
                "Enter send · Shift+Enter newline · / commands",
                "Enter send · / commands",
                "Enter send",
            ]
        } else {
            &["Click or Tab to focus prompt", "Tab to focus"]
        };
        let mode = state.research_mode.label();
        let model = state
            .model_display
            .as_deref()
            .or(state.model_id.as_deref())
            .unwrap_or("unconfigured");
        let width = inner_w as usize;
        let model_short = truncate_str_pub(
            model,
            width
                .saturating_sub(UnicodeWidthStr::width(mode) + 12)
                .min(28),
        );
        let left = format!("{mode} · {model_short}");
        let left = if UnicodeWidthStr::width(left.as_str()) <= width {
            left
        } else {
            truncate_str_pub(mode, width)
        };
        let left_width = UnicodeWidthStr::width(left.as_str());
        let hint = hints.iter().find(|hint| {
            UnicodeWidthStr::width(**hint) + left_width + 2 <= width
        });

        let mut spans = vec![Span::styled(
            left,
            Style::default()
                .fg(t.accent)
                .bg(t.surface_alt)
                .add_modifier(Modifier::BOLD),
        )];
        if let Some(hint) = hint {
            let pad = width.saturating_sub(left_width + UnicodeWidthStr::width(*hint));
            spans.push(Span::raw(" ".repeat(pad)));
            spans.push(Span::styled(
                *hint,
                Style::default().fg(t.text_secondary).bg(t.surface_alt),
            ));
        }
        let line = Line::from(spans);
        frame.render_widget(
            Paragraph::new(line).style(Style::default().bg(t.surface_alt)),
            meta_rect,
        );
    }

    card_rect
}

pub fn render_autocomplete(
    frame: &mut Frame,
    frame_area: Rect,
    input_area: Rect,
    state: &UiState,
) {
    if state.focus != FocusPane::Input
        || state.dialog.is_some()
        || state.autocomplete_items.is_empty()
    {
        return;
    }

    let t = state.theme;
    let (start, count) = autocomplete_window(state.autocomplete_items.len(), state.autocomplete_idx);
    let selected = state.autocomplete_idx.min(state.autocomplete_items.len() - 1);
    let popup_h = (count as u16) + 2;
    let popup_w = input_area.width.min(72).min(frame_area.width);
    let below_space = frame_area.bottom().saturating_sub(input_area.bottom());
    let y = if state.is_welcome_screen() && below_space >= popup_h {
        input_area.bottom()
    } else {
        input_area.y.saturating_sub(popup_h)
    };
    let rect = Rect::new(
        input_area.x,
        y,
        popup_w,
        popup_h.min(frame_area.bottom().saturating_sub(y)),
    );
    if rect.height < 3 {
        return;
    }

    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border_focused))
        .title(Span::styled(
            " ◈ Commands [Tab/Enter] ",
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        ))
        .style(Style::default().bg(t.surface_alt));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let mut lines: Vec<Line<'static>> = Vec::with_capacity(count);
    for (idx, cmd) in state
        .autocomplete_items
        .iter()
        .enumerate()
        .skip(start)
        .take(count)
    {
        let sel = idx == selected;
        let bg = if sel { t.accent } else { t.surface_alt };
        let fg_cmd = if sel { t.bg } else { t.accent };
        let fg_desc = if sel { t.bg } else { t.text_secondary };
        lines.push(
            Line::from(vec![
                Span::styled(
                    format!(" {:<11}", cmd.name),
                    Style::default().fg(fg_cmd).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!(" {}", cmd.description),
                    Style::default().fg(fg_desc),
                ),
            ])
            .style(Style::default().bg(bg)),
        );
    }

    let para = Paragraph::new(lines).style(Style::default().bg(t.surface_alt));
    frame.render_widget(para, inner);
}

fn autocomplete_window(len: usize, selected: usize) -> (usize, usize) {
    let count = len.min(8);
    if count == 0 {
        return (0, 0);
    }
    let selected = selected.min(len - 1);
    let start = selected
        .saturating_add(1)
        .saturating_sub(count)
        .min(len - count);
    (start, count)
}

#[cfg(test)]
mod tests {
    use super::autocomplete_window;

    #[test]
    fn autocomplete_window_keeps_later_selection_visible() {
        assert_eq!(autocomplete_window(12, 0), (0, 8));
        assert_eq!(autocomplete_window(12, 8), (1, 8));
        assert_eq!(autocomplete_window(12, 11), (4, 8));
        assert_eq!(autocomplete_window(4, 3), (0, 4));
    }
}
