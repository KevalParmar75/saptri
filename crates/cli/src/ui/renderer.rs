use crate::ui::app::{UiRegions, UiState};
use crate::ui::components;
use crate::ui::layout::AppLayout;
use ratatui::layout::Alignment;
use ratatui::style::Style;
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;

pub fn draw(frame: &mut Frame, state: &mut UiState) {
    let area = frame.area();
    frame.render_widget(
        Paragraph::new("").style(Style::default().bg(state.theme.bg)),
        area,
    );
    if area.width < 20 || area.height < 8 {
        frame.render_widget(
            Paragraph::new("Terminal too small\nResize to at least 20 × 8")
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true })
                .style(Style::default().fg(state.theme.text_secondary).bg(state.theme.bg)),
            area,
        );
        return;
    }

    let input_rect = if state.is_welcome_screen() {
        state.regions.conversation = Default::default();
        state.regions.activity = Default::default();
        state.regions.plan = Default::default();
        state.regions.activity_rows.clear();
        let rect = components::welcome::render(frame, area, state);
        state.regions.input = rect;
        rect
    } else {
        state.regions.welcome_sessions.clear();
        state.regions.welcome_model_badge = Default::default();
        let input_lines = state.editor.lines().len();
        let has_plan = state.plan.is_some();
        let show_side = state.side_panel_visible();
        let layout = AppLayout::compute(area, input_lines, has_plan, show_side);

        state.regions.conversation = layout.conversation;
        state.regions.activity = if layout.side_panel.is_some() {
            layout.activity_area
        } else {
            Default::default()
        };
        state.regions.plan = layout.plan_area.unwrap_or_default();

        components::header::render(frame, layout.header, state);
        components::conversation::render(frame, layout.conversation, state);

        if layout.side_panel.is_some() {
            components::activity::render_activity(frame, layout.activity_area, state);
            if let Some(plan_rect) = layout.plan_area {
                components::activity::render_plan(frame, plan_rect, state);
            }
        } else {
            state.regions.activity_rows.clear();
        }

        let card_rect = components::input::render_input(frame, layout.input, state);
        state.regions.input = card_rect;
        components::status_bar::render(frame, layout.status_bar, state);
        let _ = UiRegions::default();
        card_rect
    };

    components::input::render_autocomplete(frame, area, input_rect, state);
    components::dialogs::render(frame, area, state);
}
