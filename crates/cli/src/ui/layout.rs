use ratatui::layout::{Constraint, Direction, Layout, Rect};

#[derive(Debug, Clone, Copy)]
pub struct AppLayout {
    pub header: Rect,
    pub conversation: Rect,
    pub side_panel: Option<Rect>,
    pub activity_area: Rect,
    pub plan_area: Option<Rect>,
    pub input: Rect,
    pub status_bar: Rect,
}

impl AppLayout {
    /// Computes calm, well-proportioned terminal regions for small, medium, and wide terminals.
    pub fn compute(area: Rect, input_lines: usize, has_plan: bool, show_side_panel: bool) -> Self {
        let ed_lines = input_lines.clamp(1, 5) as u16;
        let header_height = u16::from(area.height >= 4);
        let status_height = u16::from(area.height >= 5);
        // Keep a usable conversation row even when a multiline composer grows.
        let reserved = header_height + status_height + 2;
        let desired_input = ed_lines + if area.height >= 18 { 4 } else { 2 };
        let input_height = desired_input
            .min(area.height.saturating_sub(reserved))
            .max(1);

        let vertical = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(header_height),
                Constraint::Min(1),
                Constraint::Length(input_height),
                Constraint::Length(status_height),
            ])
            .split(area);

        let header = vertical[0];
        let body = vertical[1];
        let input = vertical[2];
        let status_bar = vertical[3];

        let compact_mode = area.width < 92;

        if compact_mode {
            if show_side_panel && body.height >= 12 {
                let split = Layout::default()
                    .direction(Direction::Vertical)
                    .constraints([Constraint::Percentage(64), Constraint::Percentage(36)])
                    .split(body);
                let (act, pln) = split_activity_plan(split[1], has_plan);
                Self {
                    header,
                    conversation: split[0],
                    side_panel: Some(split[1]),
                    activity_area: act,
                    plan_area: pln,
                    input,
                    status_bar,
                }
            } else {
                Self {
                    header,
                    conversation: body,
                    side_panel: None,
                    activity_area: Rect::default(),
                    plan_area: None,
                    input,
                    status_bar,
                }
            }
        } else if show_side_panel {
            let main = Rect::new(
                body.x,
                body.y,
                body.width,
                body.height + input.height,
            );
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(64), Constraint::Percentage(36)])
                .split(main);
            let (act, pln) = split_activity_plan(cols[1], has_plan);
            Self {
                header,
                conversation: Rect::new(
                    cols[0].x,
                    cols[0].y,
                    cols[0].width,
                    body.height,
                ),
                side_panel: Some(cols[1]),
                activity_area: act,
                plan_area: pln,
                input: Rect::new(cols[0].x, input.y, cols[0].width, input.height),
                status_bar,
            }
        } else {
            Self {
                header,
                conversation: body,
                side_panel: None,
                activity_area: Rect::default(),
                plan_area: None,
                input,
                status_bar,
            }
        }
    }
}

fn split_activity_plan(area: Rect, has_plan: bool) -> (Rect, Option<Rect>) {
    if has_plan && area.height >= 14 {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .split(area);
        (rows[0], Some(rows[1]))
    } else {
        (area, None)
    }
}

#[cfg(test)]
mod tests {
    use super::AppLayout;
    use ratatui::layout::Rect;

    #[test]
    fn multiline_input_does_not_consume_small_terminal() {
        let area = Rect::new(0, 0, 40, 8);
        let layout = AppLayout::compute(area, 5, false, false);
        assert_eq!(layout.header.height, 1);
        assert_eq!(layout.status_bar.height, 1);
        assert!(layout.conversation.height >= 2);
        assert!(layout.input.height <= 4);
        assert_eq!(layout.status_bar.bottom(), area.bottom());
    }

    #[test]
    fn wide_composer_stays_outside_activity_column() {
        let layout = AppLayout::compute(Rect::new(0, 0, 120, 34), 1, false, true);
        assert!(layout.input.right() <= layout.activity_area.x);
        assert_eq!(layout.input.bottom(), layout.activity_area.bottom());
        assert_eq!(layout.conversation.right(), layout.input.right());
    }

    #[test]
    fn narrow_layout_never_exceeds_terminal() {
        let area = Rect::new(0, 0, 20, 8);
        let layout = AppLayout::compute(area, 3, true, true);
        for rect in [
            layout.header,
            layout.conversation,
            layout.input,
            layout.status_bar,
        ] {
            assert!(rect.right() <= area.right());
            assert!(rect.bottom() <= area.bottom());
        }
        assert!(layout.side_panel.is_none());
    }
}
