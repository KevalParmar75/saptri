use crate::ui::app::{ActiveDialog, ConnectStep, UiState, SLASH_COMMANDS};
use crate::ui::markdown::wrap_plain;
use crate::ui::theme::{Theme, ThemeKind};
use saptri_core::ProviderKind;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Clear, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState,
};
use ratatui::Frame;

pub fn render(frame: &mut Frame, area: Rect, state: &mut UiState) {
    let Some(dialog) = state.dialog.as_mut() else {
        return;
    };
    let t = state.theme;

    match dialog {
        ActiveDialog::Approval(pending) => {
            let rect = centered_rect(area, 72, 58);
            frame.render_widget(Clear, rect);
            let block = Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.warning))
                .title(Span::styled(
                    " Tool Approval Required ",
                    Style::default().fg(t.warning).add_modifier(Modifier::BOLD),
                ))
                .style(Style::default().bg(t.surface));
            let inner = block.inner(rect);
            frame.render_widget(block, rect);

            let req = &pending.request;
            let w = inner.width.saturating_sub(2).max(1) as usize;
            let sensitive = if req.sensitive { "  [SENSITIVE]" } else { "" };
            let mut lines = Vec::new();
            for chunk in wrap_plain(&format!(" Tool: {}{sensitive}", req.tool_name), w) {
                lines.push(Line::from(Span::styled(
                    chunk,
                    Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
                )));
            }
            for chunk in wrap_plain(&format!(" Policy: {}", req.reason), w) {
                lines.push(Line::from(Span::styled(
                    chunk,
                    Style::default().fg(t.text_primary),
                )));
            }
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                " Arguments:",
                Style::default().fg(t.text_secondary),
            )));

            if let Some(obj) = req.args.as_object() {
                for (k, v) in obj {
                    let vs = v
                        .as_str()
                        .map(String::from)
                        .unwrap_or_else(|| v.to_string());
                    for chunk in wrap_plain(&format!("{k}: {vs}"), w.saturating_sub(3)) {
                        lines.push(Line::from(Span::styled(
                            format!("   {chunk}"),
                            Style::default().fg(t.text_primary),
                        )));
                    }
                }
            } else {
                for chunk in wrap_plain(&req.args.to_string(), w.saturating_sub(3)) {
                    lines.push(Line::from(Span::styled(
                        format!("   {chunk}"),
                        Style::default().fg(t.text_primary),
                    )));
                }
            }

            // Keep every decision visible even when arguments fill the dialog.
            let choice_h = if req.sensitive { 3 } else { 4 };
            let choice_h = choice_h.min(inner.height);
            let content_rect = Rect::new(inner.x, inner.y, inner.width, inner.height - choice_h);
            let choices_rect = Rect::new(
                inner.x,
                inner.bottom().saturating_sub(choice_h),
                inner.width,
                choice_h,
            );
            frame.render_widget(
                Paragraph::new(lines).style(Style::default().bg(t.surface)),
                content_rect,
            );
            let mut choices = vec![Line::from(""), choice_line("[Y]", "Approve Once", t.success)];
            if !req.sensitive {
                choices.push(choice_line("[A]", "Always This Session", t.accent));
            }
            choices.push(choice_line("[N / Esc]", "Deny", t.error));
            frame.render_widget(
                Paragraph::new(choices).style(Style::default().bg(t.surface)),
                choices_rect,
            );
        }

        ActiveDialog::CommandPalette { selected } => {
            let rect = centered_rect(area, 76, 74);
            frame.render_widget(Clear, rect);
            let block = Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.border_focused))
                .title(Span::styled(
                    " ◈ Command Palette & Shortcuts [↑/↓ · Enter · Esc] ",
                    Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
                ))
                .style(Style::default().bg(t.surface));
            let inner = block.inner(rect);
            frame.render_widget(block, rect);

            let width = inner.width.max(1) as usize;
            let mut lines = Vec::new();
            for chunk in wrap_plain(
                "Shortcuts: Wheel/PgUp·PgDn/Ctrl+↑↓ Scroll · Alt+↑↓ Activity · F2 Panel · F3/Ctrl+P/Alt+P Palette · F4/Ctrl+M/Alt+M Models · F6/Shift+Tab Mode · F7/Ctrl+N New",
                width.saturating_sub(1),
            ) {
                lines.push(Line::from(Span::styled(
                    format!(" {chunk}"),
                    Style::default().fg(t.text_secondary),
                )));
            }
            lines.push(Line::from(""));
            let mut selected_range = (0, 0);
            for (idx, cmd) in SLASH_COMMANDS.iter().enumerate() {
                let is_sel = idx == *selected;
                let start = lines.len();
                let bg = if is_sel { t.surface_alt } else { t.surface };
                let marker = if is_sel { "▸ " } else { "  " };
                for chunk in wrap_plain(&format!("{marker}{}", cmd.usage), width) {
                    lines.push(
                        Line::from(Span::styled(
                            chunk,
                            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
                        ))
                        .style(Style::default().bg(bg)),
                    );
                }
                for chunk in wrap_plain(cmd.description, width.saturating_sub(3)) {
                    lines.push(
                        Line::from(Span::styled(
                            format!("   {chunk}"),
                            Style::default().fg(t.text_primary),
                        ))
                        .style(Style::default().bg(bg)),
                    );
                }
                if is_sel {
                    selected_range = (start, lines.len());
                }
            }
            let scroll = selection_scroll(selected_range, lines.len(), inner.height as usize);
            render_scrolled(frame, inner, &lines, scroll, &t);
        }

        ActiveDialog::ModelPicker {
            provider_id,
            models,
            selected,
            discovering,
        } => {
            let rect = centered_rect(area, 78, 74);
            frame.render_widget(Clear, rect);
            let title = if *discovering {
                format!(" Discovering models for '{provider_id}'... ")
            } else {
                format!(" Models for '{provider_id}' [Enter select · D discover · Esc close] ")
            };
            let block = Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.border_focused))
                .title(Span::styled(
                    title,
                    Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
                ))
                .style(Style::default().bg(t.surface));
            let inner = block.inner(rect);
            frame.render_widget(block, rect);

            let width = inner.width.max(1) as usize;
            let mut lines = Vec::new();
            let mut selected_range = (0, 0);
            if *discovering {
                push_wrapped(&mut lines, " Fetching model list from provider...", width, t.accent, t.surface);
            } else if models.is_empty() {
                push_wrapped(
                    &mut lines,
                    " No cached models. Press [D] to discover models or run `/models add <id>`.",
                    width,
                    t.text_secondary,
                    t.surface,
                );
            } else {
                for (idx, m) in models.iter().enumerate() {
                    let is_sel = idx == *selected;
                    let is_active = state.model_id.as_deref() == Some(&m.id);
                    let start = lines.len();
                    let bg = if is_sel { t.surface_alt } else { t.surface };
                    let c = &m.capabilities;
                    let tags = format!(
                        "[tools:{} stream:{} json:{} vision:{}]",
                        yn(c.tool_calling),
                        yn(c.streaming),
                        yn(c.json_schema),
                        yn(c.vision)
                    );
                    let marker = if is_sel { " ▸ " } else { "   " };
                    let active = if is_active { "★ " } else { "  " };
                    for chunk in wrap_plain(&format!("{marker}{active}{}", m.id), width) {
                        lines.push(
                            Line::from(Span::styled(
                                chunk,
                                Style::default().fg(t.text_primary).add_modifier(if is_sel {
                                    Modifier::BOLD
                                } else {
                                    Modifier::empty()
                                }),
                            ))
                            .style(Style::default().bg(bg)),
                        );
                    }
                    for chunk in wrap_plain(&tags, width.saturating_sub(5)) {
                        lines.push(
                            Line::from(Span::styled(
                                format!("     {chunk}"),
                                Style::default().fg(t.text_secondary),
                            ))
                            .style(Style::default().bg(bg)),
                        );
                    }
                    if is_sel {
                        selected_range = (start, lines.len());
                    }
                }
            }

            let scroll = selection_scroll(selected_range, lines.len(), inner.height as usize);
            render_scrolled(frame, inner, &lines, scroll, &t);
        }

        ActiveDialog::SessionPicker { sessions, selected } => {
            let rect = centered_rect(area, 78, 70);
            frame.render_widget(Clear, rect);
            let block = Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.border_focused))
                .title(Span::styled(
                    " ◈ Research Sessions [Enter resume · Esc close] ",
                    Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
                ))
                .style(Style::default().bg(t.surface));
            let inner = block.inner(rect);
            frame.render_widget(block, rect);

            let width = inner.width.max(1) as usize;
            let mut lines = Vec::new();
            let mut selected_range = (0, 0);
            for (idx, s) in sessions.iter().enumerate() {
                let is_sel = idx == *selected;
                let is_cur = s.id == state.session_id;
                let start = lines.len();
                let bg = if is_sel { t.surface_alt } else { t.surface };
                let title_disp = crate::ui::app::clean_session_title(&s.title);
                let marker = if is_sel { " ▸ " } else { "   " };
                let current = if is_cur { "◈ " } else { "  " };
                for chunk in wrap_plain(&format!("{marker}{current}{title_disp}"), width) {
                    lines.push(
                        Line::from(Span::styled(
                            chunk,
                            Style::default().fg(t.text_primary).add_modifier(if is_cur || is_sel {
                                Modifier::BOLD
                            } else {
                                Modifier::empty()
                            }),
                        ))
                        .style(Style::default().bg(bg)),
                    );
                }
                let details = format!(
                    "{} · {}/{}",
                    s.status.as_str(),
                    s.provider_id.as_deref().unwrap_or("-"),
                    s.model_id.as_deref().unwrap_or("-")
                );
                for chunk in wrap_plain(&details, width.saturating_sub(5)) {
                    lines.push(
                        Line::from(Span::styled(
                            format!("     {chunk}"),
                            Style::default().fg(t.text_secondary),
                        ))
                        .style(Style::default().bg(bg)),
                    );
                }
                if is_sel {
                    selected_range = (start, lines.len());
                }
            }
            if lines.is_empty() {
                push_wrapped(
                    &mut lines,
                    " No persisted sessions yet.",
                    width,
                    t.text_secondary,
                    t.surface,
                );
            }
            let scroll = selection_scroll(selected_range, lines.len(), inner.height as usize);
            render_scrolled(frame, inner, &lines, scroll, &t);
        }

        ActiveDialog::SourcesViewer {
            sources,
            findings,
            verification,
            scroll,
        } => {
            let rect = centered_rect(area, 82, 78);
            frame.render_widget(Clear, rect);
            let block = Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.border_focused))
                .title(Span::styled(
                    " Sources & Verification Audit [↑/↓ scroll · Esc close] ",
                    Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
                ))
                .style(Style::default().bg(t.surface));
            let inner = block.inner(rect);
            frame.render_widget(block, rect);

            let w = inner.width.saturating_sub(3).max(1) as usize;
            let mut lines = Vec::new();
            push_wrapped(
                &mut lines,
                &format!(" Saved Sources ({}):", sources.len()),
                inner.width.max(1) as usize,
                t.accent,
                t.surface,
            );
            for (i, s) in sources.iter().enumerate() {
                for chunk in wrap_plain(&format!("[{}] {} — {}", i + 1, s.title, s.url), w) {
                    lines.push(Line::from(Span::styled(
                        format!("  {chunk}"),
                        Style::default().fg(t.text_primary),
                    )));
                }
            }
            lines.push(Line::from(""));

            if let Some(ref rep) = verification {
                push_wrapped(
                    &mut lines,
                    &format!(
                        " Verification Audit ({}/{} corroborated, {} weak, {} unverified):",
                        rep.corroborated, rep.total_findings, rep.weak_citation, rep.unverified
                    ),
                    inner.width.max(1) as usize,
                    t.success,
                    t.surface,
                );
                for item in &rep.items {
                    let st_col = match item.status.as_str() {
                        "corroborated" => t.success,
                        "weak_citation" => t.warning,
                        _ => t.error,
                    };
                    for chunk in wrap_plain(
                        &format!(
                            "[{} | {} | {}] {}",
                            item.status, item.claim_type, item.confidence, item.claim
                        ),
                        w,
                    ) {
                        lines.push(Line::from(Span::styled(
                            format!("  {chunk}"),
                            Style::default().fg(st_col),
                        )));
                    }
                }
            } else {
                lines.push(Line::from(Span::styled(
                    format!(" Recorded Findings ({}):", findings.len()),
                    Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
                )));
                for f in findings {
                    for chunk in wrap_plain(
                        &format!("[{} | {}] {}", f.claim_type, f.confidence, f.claim),
                        w,
                    ) {
                        lines.push(Line::from(Span::styled(
                            format!("  {chunk}"),
                            Style::default().fg(t.text_primary),
                        )));
                    }
                }
            }

            let max_scroll = lines.len().saturating_sub(inner.height as usize);
            *scroll = (*scroll).min(max_scroll);
            render_scrolled(frame, inner, &lines, *scroll, &t);
        }

        ActiveDialog::ThemePicker { selected } => {
            let rect = centered_rect(area, 52, 42);
            frame.render_widget(Clear, rect);
            let block = Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.border_focused))
                .title(Span::styled(
                    " Select Theme [↑/↓ · Enter · Esc] ",
                    Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
                ))
                .style(Style::default().bg(t.surface));
            let inner = block.inner(rect);
            frame.render_widget(block, rect);

            let mut lines = vec![Line::from("")];
            for (idx, kind) in ThemeKind::all().iter().enumerate() {
                let is_sel = idx == *selected;
                let bg = if is_sel { t.surface_alt } else { t.surface };
                let mark = if *kind == state.theme_kind { "★" } else { " " };
                lines.push(
                    Line::from(vec![
                        Span::styled(
                            if is_sel { "  ▸ " } else { "    " },
                            Style::default().fg(t.accent),
                        ),
                        Span::styled(format!("{mark} "), Style::default().fg(t.success)),
                        Span::styled(kind.name(), Style::default().fg(t.text_primary)),
                    ])
                    .style(Style::default().bg(bg)),
                );
            }
            frame.render_widget(
                Paragraph::new(lines).style(Style::default().bg(t.surface)),
                inner,
            );
        }

        ActiveDialog::ConnectWizard(step) => {
            render_connect_wizard(frame, area, t, step);
        }
    }
}

fn render_connect_wizard(frame: &mut Frame, area: Rect, t: Theme, step: &ConnectStep) {
    let rect = centered_rect(area, 76, 72);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border_focused))
        .title(Span::styled(
            " Connect BYOK Model Provider [Esc cancel] ",
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        ))
        .style(Style::default().bg(t.surface));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let width = inner.width.max(1) as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut selected_range = None;
    match step {
        ConnectStep::SelectKind { selected } => {
            push_wrapped(
                &mut lines,
                " Step 1/4 — Select Provider [↑/↓ · Enter confirm]:",
                width,
                t.text_secondary,
                t.surface,
            );
            lines.push(Line::from(""));
            for (idx, k) in ProviderKind::all().iter().enumerate() {
                let is_sel = idx == *selected;
                let start = lines.len();
                let bg = if is_sel { t.surface_alt } else { t.surface };
                let marker = if is_sel { "  ▸ " } else { "    " };
                for chunk in wrap_plain(&format!("{marker}{}", k.display_name()), width) {
                    lines.push(
                        Line::from(Span::styled(
                            chunk,
                            Style::default().fg(t.text_primary).add_modifier(if is_sel {
                                Modifier::BOLD
                            } else {
                                Modifier::empty()
                            }),
                        ))
                        .style(Style::default().bg(bg)),
                    );
                }
                let details = format!("({})  {}", k.id_str(), k.default_base_url());
                for chunk in wrap_plain(&details, width.saturating_sub(4)) {
                    lines.push(
                        Line::from(Span::styled(
                            format!("    {chunk}"),
                            Style::default().fg(t.text_secondary),
                        ))
                        .style(Style::default().bg(bg)),
                    );
                }
                if is_sel {
                    selected_range = Some((start, lines.len()));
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
            push_wrapped(
                &mut lines,
                &format!(
                    " Step 2/4 — Configure {} [Tab/↑/↓ field · ←/→ protocol · Type · Enter next]:",
                    kind.display_name()
                ),
                width,
                t.text_secondary,
                t.surface,
            );
            lines.push(Line::from(""));
            let fields = [
                ("Profile ID", profile_id.as_str()),
                ("Protocol", protocol.label()),
                ("Base URL", base_url.as_str()),
                ("Env Var", env_var.as_str()),
            ];
            for (idx, (lbl, val)) in fields.iter().enumerate() {
                let active = idx == *active_field;
                let bg = if active { t.surface_alt } else { t.surface };
                let hint = if idx == 1 && active {
                    "  [←/→ cycle]"
                } else {
                    ""
                };
                let marker = if active { "  ▸ " } else { "    " };
                for chunk in wrap_plain(&format!("{marker}{lbl}: {val}{hint}"), width) {
                    lines.push(
                        Line::from(Span::styled(
                            chunk,
                            Style::default().fg(t.text_primary).add_modifier(if active {
                                Modifier::BOLD
                            } else {
                                Modifier::empty()
                            }),
                        ))
                        .style(Style::default().bg(bg)),
                    );
                }
            }
        }
        ConnectStep::EnterApiKey {
            kind,
            profile_id,
            env_var,
            api_key,
            ..
        } => {
            let masked = "*".repeat(api_key.chars().count());
            let prompt = if kind.requires_api_key() {
                " Step 3/4 — Enter API Key (encrypted at rest; paste supported; Enter to test):"
            } else {
                " Step 3/4 — Optional API Key (press Enter to skip for local endpoint):"
            };
            push_wrapped(&mut lines, prompt, width, t.text_secondary, t.surface);
            lines.push(Line::from(""));
            push_wrapped(
                &mut lines,
                &format!("  Profile: {profile_id}  (fallback env: {env_var})"),
                width,
                t.text_secondary,
                t.surface,
            );
            lines.push(Line::from(""));
            let key = if masked.is_empty() {
                "<leave empty to use env var or existing vault entry>"
            } else {
                masked.as_str()
            };
            for chunk in wrap_plain(&format!("  API Key: {key}"), width) {
                lines.push(
                    Line::from(Span::styled(
                        chunk,
                        Style::default().fg(t.text_primary).add_modifier(Modifier::BOLD),
                    ))
                    .style(Style::default().bg(t.surface_alt)),
                );
            }
        }
        ConnectStep::Testing { profile_id } => {
            lines.push(Line::from(""));
            push_wrapped(
                &mut lines,
                &format!("  ◉ Testing credentials and discovering models for '{profile_id}'..."),
                width,
                t.accent,
                t.surface,
            );
        }
        ConnectStep::PickDefaultModel {
            profile_id,
            models,
            selected,
            manual_input,
            entering_manual,
        } => {
            push_wrapped(
                &mut lines,
                &format!(" Step 4/4 — Select Default Model for '{profile_id}' [M toggle manual ID · Enter confirm]:"),
                width,
                t.text_secondary,
                t.surface,
            );
            lines.push(Line::from(""));
            if *entering_manual || models.is_empty() {
                for chunk in wrap_plain(&format!("  Model ID: {manual_input}"), width) {
                    lines.push(
                        Line::from(Span::styled(
                            chunk,
                            Style::default().fg(t.text_primary).add_modifier(Modifier::BOLD),
                        ))
                        .style(Style::default().bg(t.surface_alt)),
                    );
                }
            } else {
                for (idx, m) in models.iter().take(20).enumerate() {
                    let is_sel = idx == *selected;
                    let start = lines.len();
                    let bg = if is_sel { t.surface_alt } else { t.surface };
                    let marker = if is_sel { "  ▸ " } else { "    " };
                    for chunk in wrap_plain(&format!("{marker}{}", m.id), width) {
                        lines.push(
                            Line::from(Span::styled(chunk, Style::default().fg(t.text_primary)))
                                .style(Style::default().bg(bg)),
                        );
                    }
                    if is_sel {
                        selected_range = Some((start, lines.len()));
                    }
                }
            }
        }
    }

    let scroll = selected_range
        .map(|range| selection_scroll(range, lines.len(), inner.height as usize))
        .unwrap_or(0);
    render_scrolled(frame, inner, &lines, scroll, &t);
}

fn choice_line<'a>(key: &'a str, label: &'a str, color: Color) -> Line<'a> {
    Line::from(vec![
        Span::styled(key, Style::default().fg(color).add_modifier(Modifier::BOLD)),
        Span::raw("  "),
        Span::styled(label, Style::default().fg(color)),
    ])
}

// Scroll offset that keeps the selected range inside the viewport, biased toward
// the bottom so newly revealed entries stay visible.
fn selection_scroll(selected: (usize, usize), total: usize, viewport: usize) -> usize {
    let viewport = viewport.max(1);
    let max_scroll = total.saturating_sub(viewport);
    let end = selected.1.saturating_sub(1);
    let mut scroll = end.saturating_sub(viewport.saturating_sub(1));
    scroll = scroll.min(max_scroll);
    scroll
}

fn render_scrolled(frame: &mut Frame, area: Rect, lines: &[Line], scroll: usize, t: &Theme) {
    let viewport = area.height.max(1) as usize;
    let visible: Vec<Line> = lines.iter().skip(scroll).take(viewport).cloned().collect();
    frame.render_widget(
        Paragraph::new(visible).style(Style::default().bg(t.surface)),
        area,
    );
    let max_scroll = lines.len().saturating_sub(viewport);
    if max_scroll > 0 && area.height > 0 {
        let mut sb_state = ScrollbarState::new(max_scroll).position(scroll.min(max_scroll));
        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .style(Style::default().fg(t.border_focused)),
            area,
            &mut sb_state,
        );
    }
}

fn push_wrapped(lines: &mut Vec<Line>, text: &str, width: usize, color: Color, bg: Color) {
    let width = width.max(1);
    for chunk in wrap_plain(text, width) {
        lines.push(
            Line::from(Span::styled(
                chunk,
                Style::default().fg(color).bg(bg),
            )),
        );
    }
}

fn centered_rect(r: Rect, percent_x: u16, percent_y: u16) -> Rect {
    if r.width < 60 || r.height < 20 {
        return r;
    }
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);
    let horiz = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vert[1]);
    horiz[1]
}

fn yn(b: bool) -> &'static str {
    if b { "y" } else { "n" }
}

#[cfg(test)]
mod tests {
    use super::selection_scroll;

    #[test]
    fn selection_stays_visible_after_wrapping() {
        assert_eq!(selection_scroll((0, 2), 20, 6), 0);
        assert_eq!(selection_scroll((10, 13), 20, 6), 7);
        assert_eq!(selection_scroll((18, 20), 20, 6), 14);
        assert_eq!(selection_scroll((0, 0), 0, 0), 0);
    }
}
