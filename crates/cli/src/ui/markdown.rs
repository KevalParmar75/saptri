use crate::ui::theme::Theme;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Renders Markdown into wrapped, Unicode-width-accurate styled Ratatui lines.
pub fn render_markdown(markdown: &str, max_width: usize, theme: Theme) -> Vec<Line<'static>> {
    let width = max_width;
    let mut out: Vec<Line<'static>> = Vec::new();
    let lines: Vec<&str> = markdown.lines().collect();
    let mut i = 0usize;
    let mut in_code_block = false;
    let mut code_lang = String::new();

    while i < lines.len() {
        let raw = lines[i];
        let trimmed = raw.trim();

        // Fenced code blocks
        if trimmed.starts_with("```") {
            if !in_code_block {
                in_code_block = true;
                code_lang = trimmed.trim_start_matches('`').trim().to_string();
                let label = if code_lang.is_empty() {
                    "code".to_string()
                } else {
                    code_lang.clone()
                };
                push_wrapped_spans(
                    &[Span::styled(
                        label,
                        Style::default()
                            .fg(theme.text_secondary)
                            .add_modifier(Modifier::ITALIC),
                    )],
                    "  ┌─ ",
                    width,
                    &mut out,
                );
            } else {
                in_code_block = false;
                code_lang.clear();
                out.push(Line::from(Span::styled(
                    truncate_to_width("  └─", width),
                    Style::default().fg(theme.border),
                )));
            }
            i += 1;
            continue;
        }

        if in_code_block {
            let code_style = Style::default().fg(theme.success).bg(theme.surface_alt);
            let prefix = truncate_to_width("  │ ", width);
            let body_w = width.saturating_sub(UnicodeWidthStr::width(prefix.as_str()));
            for chunk in wrap_plain(raw, body_w) {
                out.push(Line::from(vec![
                    Span::styled(prefix.clone(), Style::default().fg(theme.border)),
                    Span::styled(chunk, code_style),
                ]));
            }
            i += 1;
            continue;
        }

        // Blank line
        if trimmed.is_empty() {
            if !out.last().map(|l| l.spans.is_empty()).unwrap_or(true) {
                out.push(Line::from(""));
            }
            i += 1;
            continue;
        }

        // Markdown Table block
        if trimmed.starts_with('|') && trimmed.ends_with('|') {
            let mut table_rows: Vec<&str> = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim();
                if t.starts_with('|') && t.ends_with('|') {
                    table_rows.push(t);
                    i += 1;
                } else {
                    break;
                }
            }
            render_table(&table_rows, width, theme, &mut out);
            continue;
        }

        // Headings
        if let Some(h) = trimmed.strip_prefix("### ") {
            push_wrapped_spans(
                &[Span::styled(
                    h.to_string(),
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                )],
                "  ",
                width,
                &mut out,
            );
            i += 1;
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("## ") {
            push_wrapped_spans(
                &[Span::styled(
                    h.to_string(),
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                )],
                "  ",
                width,
                &mut out,
            );
            i += 1;
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("# ") {
            push_wrapped_spans(
                &[Span::styled(
                    h.to_string(),
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                )],
                "  ",
                width,
                &mut out,
            );
            i += 1;
            continue;
        }

        // Blockquote
        if let Some(quote) = trimmed.strip_prefix("> ") {
            let spans = parse_inline_spans(quote, theme, Style::default().fg(theme.text_secondary).add_modifier(Modifier::ITALIC));
            push_wrapped_spans(&spans, "  │ ", width, &mut out);
            i += 1;
            continue;
        }

        // Unordered list
        if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            let indent = raw.len().saturating_sub(raw.trim_start().len()) / 2;
            let prefix = format!("{}  • ", "  ".repeat(indent.min(3)));
            let spans = parse_inline_spans(item, theme, Style::default().fg(theme.text_primary));
            push_wrapped_spans(&spans, &prefix, width, &mut out);
            i += 1;
            continue;
        }

        // Ordered list (`1. ...`)
        if let Some((num, rest)) = split_ordered_list(trimmed) {
            let prefix = format!("  {num}. ");
            let spans = parse_inline_spans(rest, theme, Style::default().fg(theme.text_primary));
            push_wrapped_spans(&spans, &prefix, width, &mut out);
            i += 1;
            continue;
        }

        // Horizontal rule
        if trimmed == "---" || trimmed == "***" {
            let prefix = truncate_to_width("  ", width);
            let rule_len = width
                .saturating_sub(UnicodeWidthStr::width(prefix.as_str()))
                .min(48);
            out.push(Line::from(Span::styled(
                format!("{prefix}{}", "─".repeat(rule_len)),
                Style::default().fg(theme.border),
            )));
            i += 1;
            continue;
        }

        // Regular paragraph
        let spans = parse_inline_spans(trimmed, theme, Style::default().fg(theme.text_primary));
        push_wrapped_spans(&spans, "  ", width, &mut out);
        i += 1;
    }

    if out.is_empty() && !markdown.is_empty() {
        let prefix = truncate_to_width("  ", width);
        let body_w = width.saturating_sub(UnicodeWidthStr::width(prefix.as_str()));
        for chunk in wrap_plain(markdown, body_w) {
            out.push(Line::from(Span::styled(
                format!("{prefix}{chunk}"),
                Style::default().fg(theme.text_primary),
            )));
        }
    }
    out
}

fn split_ordered_list(line: &str) -> Option<(&str, &str)> {
    let dot = line.find(". ")?;
    if dot == 0 || dot > 3 {
        return None;
    }
    let prefix = &line[..dot];
    if prefix.chars().all(|c| c.is_ascii_digit()) {
        Some((prefix, &line[dot + 2..]))
    } else {
        None
    }
}

fn render_table(rows: &[&str], width: usize, theme: Theme, out: &mut Vec<Line<'static>>) {
    let mut parsed_rows: Vec<Vec<String>> = Vec::new();
    for r in rows {
        let inner = r.trim_matches('|');
        let cells: Vec<String> = inner.split('|').map(|c| c.trim().to_string()).collect();
        let is_sep = cells
            .iter()
            .all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')));
        if !is_sep {
            parsed_rows.push(cells);
        }
    }
    if parsed_rows.is_empty() {
        return;
    }

    let cols = parsed_rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
    let overhead = 4 + cols * 3;

    // There is not enough room for a grid at very narrow widths; keep every cell readable.
    if width < overhead + cols {
        for (r_idx, row) in parsed_rows.iter().enumerate() {
            let style = if r_idx == 0 {
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.text_primary)
            };
            for cell in row {
                for chunk in wrap_plain(cell, width) {
                    out.push(Line::from(Span::styled(chunk, style)));
                }
            }
        }
        return;
    }

    let mut col_widths = vec![1usize; cols];
    for row in &parsed_rows {
        for (c_idx, cell) in row.iter().enumerate() {
            let w = UnicodeWidthStr::width(cell.as_str()).min(28).max(1);
            col_widths[c_idx] = col_widths[c_idx].max(w);
        }
    }

    let avail = width - overhead;
    while col_widths.iter().sum::<usize>() > avail {
        if let Some(w) = col_widths.iter_mut().filter(|w| **w > 1).max() {
            *w -= 1;
        } else {
            break;
        }
    }

    for (r_idx, row) in parsed_rows.iter().enumerate() {
        let wrapped_cells: Vec<Vec<String>> = (0..cols)
            .map(|c_idx| {
                wrap_plain(
                    row.get(c_idx).map(|s| s.as_str()).unwrap_or(""),
                    col_widths[c_idx],
                )
            })
            .collect();
        let row_height = wrapped_cells.iter().map(Vec::len).max().unwrap_or(1);
        let style = if r_idx == 0 {
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.text_primary)
        };

        for line_idx in 0..row_height {
            let mut spans = vec![Span::styled("  │ ", Style::default().fg(theme.border))];
            for (c_idx, cell_lines) in wrapped_cells.iter().enumerate() {
                let text = cell_lines.get(line_idx).map(|s| s.as_str()).unwrap_or("");
                spans.push(Span::styled(fit_cell(text, col_widths[c_idx]), style));
                spans.push(Span::styled(" │ ", Style::default().fg(theme.border)));
            }
            out.push(Line::from(spans));
        }
        if r_idx == 0 && parsed_rows.len() > 1 {
            let sep_len = col_widths.iter().sum::<usize>() + cols * 3;
            out.push(Line::from(Span::styled(
                format!("  {}", "─".repeat(sep_len)),
                Style::default().fg(theme.border),
            )));
        }
    }
}

fn fit_cell(text: &str, target_w: usize) -> String {
    let w = UnicodeWidthStr::width(text);
    format!("{text}{}", " ".repeat(target_w.saturating_sub(w)))
}

/// Parses inline `**bold**`, `*italic*`, `` `code` ``, and `[label](url)` links.
fn parse_inline_spans(text: &str, theme: Theme, base_style: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut buf = String::new();
    let mut i = 0usize;

    let flush = |buf: &mut String, spans: &mut Vec<Span<'static>>| {
        if !buf.is_empty() {
            spans.push(Span::styled(std::mem::take(buf), base_style));
        }
    };

    while i < chars.len() {
        // Inline code: `...`
        if chars[i] == '`' {
            if let Some(end_rel) = chars[i + 1..].iter().position(|&c| c == '`') {
                flush(&mut buf, &mut spans);
                let code: String = chars[i + 1..i + 1 + end_rel].iter().collect();
                spans.push(Span::styled(
                    code,
                    Style::default().fg(theme.success).bg(theme.surface_alt),
                ));
                i += end_rel + 2;
                continue;
            }
        }

        // Bold: **...**
        if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == '*' {
            if let Some(end_rel) = chars[i + 2..]
                .windows(2)
                .position(|w| w[0] == '*' && w[1] == '*')
            {
                flush(&mut buf, &mut spans);
                let inner: String = chars[i + 2..i + 2 + end_rel].iter().collect();
                spans.push(Span::styled(
                    inner,
                    base_style.add_modifier(Modifier::BOLD),
                ));
                i += end_rel + 4;
                continue;
            }
        }

        // Italic: *...*
        if chars[i] == '*' {
            if let Some(end_rel) = chars[i + 1..].iter().position(|&c| c == '*') {
                if end_rel > 0 {
                    flush(&mut buf, &mut spans);
                    let inner: String = chars[i + 1..i + 1 + end_rel].iter().collect();
                    spans.push(Span::styled(
                        inner,
                        base_style.add_modifier(Modifier::ITALIC),
                    ));
                    i += end_rel + 2;
                    continue;
                }
            }
        }

        // Markdown link: [label](url)
        if chars[i] == '[' {
            if let Some(close_bracket) = chars[i + 1..].iter().position(|&c| c == ']') {
                let after_bracket = i + 1 + close_bracket + 1;
                if after_bracket < chars.len() && chars[after_bracket] == '(' {
                    if let Some(close_paren) = chars[after_bracket + 1..].iter().position(|&c| c == ')') {
                        flush(&mut buf, &mut spans);
                        let label: String = chars[i + 1..i + 1 + close_bracket].iter().collect();
                        let url: String = chars[after_bracket + 1..after_bracket + 1 + close_paren]
                            .iter()
                            .collect();
                        spans.push(Span::styled(
                            label,
                            Style::default()
                                .fg(theme.accent)
                                .add_modifier(Modifier::UNDERLINED),
                        ));
                        spans.push(Span::styled(
                            format!(" ({url})"),
                            Style::default().fg(theme.text_secondary),
                        ));
                        i = after_bracket + 1 + close_paren + 1;
                        continue;
                    }
                }
            }
        }

        buf.push(chars[i]);
        i += 1;
    }
    flush(&mut buf, &mut spans);
    spans
}

fn push_wrapped_spans(
    spans: &[Span<'static>],
    prefix: &str,
    max_width: usize,
    out: &mut Vec<Line<'static>>,
) {
    let prefix = truncate_to_width(prefix, max_width);
    let prefix_w = UnicodeWidthStr::width(prefix.as_str());
    let cont_prefix = " ".repeat(prefix_w);
    let body_w = max_width.saturating_sub(prefix_w);
    let start_len = out.len();

    let mut cur_line: Vec<Span<'static>> = vec![Span::raw(prefix)];
    let mut cur_w = 0usize;

    if body_w == 0 {
        out.push(Line::from(cur_line));
        return;
    }

    let flush_line = |cur_line: &mut Vec<Span<'static>>,
                      cur_w: &mut usize,
                      out: &mut Vec<Line<'static>>| {
        out.push(Line::from(std::mem::take(cur_line)));
        cur_line.push(Span::raw(cont_prefix.clone()));
        *cur_w = 0;
    };

    for span in spans {
        let style = span.style;
        for token in split_tokens_preserving_space(&span.content) {
            let tw = UnicodeWidthStr::width(token.as_str());
            if token.trim().is_empty() {
                if cur_w == 0 {
                    continue;
                }
                if cur_w + tw > body_w {
                    flush_line(&mut cur_line, &mut cur_w, out);
                } else {
                    cur_line.push(Span::styled(token, style));
                    cur_w += tw;
                }
                continue;
            }

            if cur_w > 0 && cur_w + tw > body_w {
                flush_line(&mut cur_line, &mut cur_w, out);
            }
            if tw > body_w {
                // Break very long URLs/tokens safely at display-width boundary.
                for part in wrap_plain(&token, body_w) {
                    if cur_w > 0 {
                        flush_line(&mut cur_line, &mut cur_w, out);
                    }
                    cur_w = UnicodeWidthStr::width(part.as_str());
                    cur_line.push(Span::styled(part, style));
                }
                continue;
            }
            cur_line.push(Span::styled(token, style));
            cur_w += tw;
        }
    }

    if cur_w > 0 || out.len() == start_len {
        out.push(Line::from(cur_line));
    }
}

fn split_tokens_preserving_space(s: &str) -> Vec<String> {
    let mut res = Vec::new();
    let mut word = String::new();
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !word.is_empty() {
                res.push(std::mem::take(&mut word));
            }
            res.push(" ".to_string());
        } else {
            word.push(ch);
        }
    }
    if !word.is_empty() {
        res.push(word);
    }
    res
}

pub fn wrap_plain(s: &str, max_width: usize) -> Vec<String> {
    if s.is_empty() || max_width == 0 {
        return vec![String::new()];
    }

    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut cur_w = 0usize;
    for word in s.split_whitespace() {
        let word_w = UnicodeWidthStr::width(word);
        if word_w <= max_width {
            if cur_w > 0 && cur_w + 1 + word_w > max_width {
                lines.push(std::mem::take(&mut cur));
                cur_w = 0;
            }
            if cur_w > 0 {
                cur.push(' ');
                cur_w += 1;
            }
            cur.push_str(word);
            cur_w += word_w;
            continue;
        }

        if cur_w > 0 {
            lines.push(std::mem::take(&mut cur));
            cur_w = 0;
        }
        for ch in word.chars() {
            let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
            if cw > max_width {
                continue;
            }
            if cur_w + cw > max_width && !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
                cur_w = 0;
            }
            cur.push(ch);
            cur_w += cw;
        }
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}

fn truncate_to_width(s: &str, max_width: usize) -> String {
    let mut out = String::new();
    let mut width = 0usize;
    for ch in s.chars() {
        let ch_width = UnicodeWidthChar::width(ch).unwrap_or(0);
        if width + ch_width > max_width {
            break;
        }
        out.push(ch);
        width += ch_width;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_text(line: &Line<'_>) -> String {
        line.spans.iter().map(|span| span.content.as_ref()).collect()
    }

    #[test]
    fn plain_wrap_prefers_words_and_splits_long_tokens() {
        assert_eq!(wrap_plain("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap_plain("abcdefgh", 3), ["abc", "def", "gh"]);
        assert_eq!(wrap_plain("认识世界", 4), ["认识", "世界"]);
        assert_eq!(wrap_plain("abc", 0), [""]);
    }

    #[test]
    fn narrow_markdown_never_exceeds_requested_width() {
        let markdown = "# A heading with several words\n\n\
                        - item with `some_long_inline_code` and more text\n\n\
                        ```rust\nlet a_long_variable_name = 42;\n```\n\n\
                        | Header | Another header |\n| --- | --- |\n\
                        | cell | abcdefghijklmnopqrstuvwxyz |";
        for width in 0..24 {
            for line in render_markdown(markdown, width, Theme::research_dark()) {
                assert!(
                    UnicodeWidthStr::width(line_text(&line).as_str()) <= width,
                    "line {:?} exceeds width {width}",
                    line_text(&line)
                );
            }
        }
    }

    #[test]
    fn table_cells_wrap_instead_of_truncating() {
        let markdown = "| Name | Value |\n| --- | --- |\n| item | abcdefghijklmnopqrstuvwxyz |";
        let lines = render_markdown(markdown, 24, Theme::research_dark());
        let rendered = lines.iter().map(line_text).collect::<Vec<_>>().join("\n");
        assert!(!rendered.contains('…'));
        assert!(rendered.contains("abcdefg"));
        assert!(rendered.contains("uvwxyz"));
        for line in lines {
            assert!(UnicodeWidthStr::width(line_text(&line).as_str()) <= 24);
        }
    }
}
