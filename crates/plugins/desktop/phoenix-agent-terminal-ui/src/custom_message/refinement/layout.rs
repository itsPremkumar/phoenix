use super::{
    line_diff, pad_with, spacer, str_width, text_rows, truncate_line, wrap_line, wrap_text,
    ColorMode, Detail, DiffOp, Line, RefinementEditRow, RefinementOutcomeRow, Span, Theme, ThemeBg,
    ThemeColor,
};

fn styled_line<'a>(
    parts: impl IntoIterator<Item = (&'a str, Option<ThemeColor>)>,
    theme: &Theme,
) -> Line {
    parts
        .into_iter()
        .map(|(text, color)| match color {
            Some(color) => Span::styled(text, theme.fg_style(color)),
            None => Span::raw(text),
        })
        .collect()
}

enum Output {
    Paint(Vec<Line>),
    Count(usize),
}
impl Output {
    fn blank(&mut self) {
        match self {
            Self::Paint(rows) => rows.push(spacer()),
            Self::Count(count) => *count += 1,
        }
    }
    fn text<'a>(
        &mut self,
        parts: impl IntoIterator<Item = (&'a str, Option<ThemeColor>)>,
        theme: &Theme,
        width: usize,
    ) {
        match self {
            Self::Paint(rows) => {
                let line = styled_line(parts, theme);
                rows.extend(text_rows(&line, width));
            }
            Self::Count(count) => {
                let runs: Vec<_> = parts.into_iter().map(|(text, _)| text).collect();
                if runs.iter().any(|text| !text.trim().is_empty()) {
                    *count += crate::width::wrapped_runs_count(
                        runs.iter().copied(),
                        width.saturating_sub(2).max(1),
                    );
                }
            }
        }
    }

    fn branch_text<'a>(
        &mut self,
        parts: impl IntoIterator<Item = (&'a str, Option<ThemeColor>)>,
        theme: &Theme,
        width: usize,
    ) {
        match self {
            Self::Paint(rows) => {
                let line = styled_line(parts, theme);
                rows.extend(crate::branch::branch_block(&line, theme, width));
            }
            Self::Count(count) => {
                let joined = parts
                    .into_iter()
                    .map(|(text, _)| text)
                    .collect::<Vec<_>>()
                    .join("");
                *count += crate::branch::branch_block_count(&joined, width);
            }
        }
    }

    fn continuation_text<'a>(
        &mut self,
        parts: impl IntoIterator<Item = (&'a str, Option<ThemeColor>)>,
        theme: &Theme,
        width: usize,
    ) {
        let content_width = crate::branch::branch_content_width(width);
        match self {
            Self::Paint(rows) => {
                let line = styled_line(parts, theme);
                let flat: String = line.iter().map(|span| span.content.as_str()).collect();
                if flat.trim().is_empty() {
                    return;
                }
                for source in crate::branch::split_line_on_newlines(&line) {
                    for wrapped in crate::width::wrap_line(&source, content_width) {
                        let mut row: Line =
                            vec![Span::raw(crate::branch::BRANCH_INDENT.to_string())];
                        row.extend(wrapped);
                        rows.push(crate::width::truncate_line(&row, width, ""));
                    }
                }
            }
            Self::Count(count) => {
                let joined = parts
                    .into_iter()
                    .map(|(text, _)| text)
                    .collect::<Vec<_>>()
                    .join("");
                if !joined.trim().is_empty() {
                    *count += crate::width::wrapped_text_count(&joined, content_width);
                }
            }
        }
    }
}

pub(crate) fn render_refinement_outcome(
    row: &RefinementOutcomeRow,
    detail: Detail,
    theme: &Theme,
    width: usize,
) -> Vec<Line> {
    let mut out = Output::Paint(Vec::new());
    traverse(row, detail, theme, width, &mut out);
    match out {
        Output::Paint(rows) => rows,
        Output::Count(_) => unreachable!(),
    }
}

pub(crate) fn count_refinement_outcome(
    row: &RefinementOutcomeRow,
    detail: Detail,
    theme: &Theme,
    width: usize,
) -> usize {
    let mut out = Output::Count(0);
    traverse(row, detail, theme, width, &mut out);
    match out {
        Output::Count(rows) => rows,
        Output::Paint(_) => unreachable!(),
    }
}

fn traverse(
    row: &RefinementOutcomeRow,
    detail: Detail,
    theme: &Theme,
    width: usize,
    out: &mut Output,
) {
    out.blank();
    out.text(
        [(
            format!("\u{25c6} {}", row.header).as_str(),
            Some(ThemeColor::RefinementHeader),
        )],
        theme,
        width,
    );
    let summary = if row.summary.trim().is_empty() {
        "No summary was recorded for this harness change."
    } else {
        row.summary.trim()
    };
    event_summary_rows(
        summary,
        detail.tool_output_expanded(),
        ThemeColor::RefinementSummary,
        theme,
        width,
        out,
    );
    if detail.tool_output_expanded() {
        out.blank();
        out.continuation_text([(row.meta.as_str(), Some(ThemeColor::Dim))], theme, width);
        for edit in &row.edits {
            out.blank();
            edit_section_rows(edit, theme, width, out);
        }
    }
}

fn event_summary_rows(
    summary: &str,
    expanded: bool,
    color: ThemeColor,
    theme: &Theme,
    width: usize,
    out: &mut Output,
) {
    let text = if expanded {
        summary.to_string()
    } else {
        summary.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    if expanded {
        out.branch_text([(text.as_str(), Some(color))], theme, width);
        return;
    }
    let content_width = width.saturating_sub(1).max(1);
    if let Output::Count(count) = out {
        let rows = crate::width::wrapped_text_count(&text, content_width).max(1);
        *count += rows.min(2);
        return;
    }
    if let Output::Paint(output) = out {
        output.extend(collapsed_summary_rows(&text, color, theme, content_width));
    }
}

pub(super) fn collapsed_summary_rows(
    text: &str,
    color: ThemeColor,
    theme: &Theme,
    content_width: usize,
) -> Vec<Line> {
    let style = theme.fg_style(color);
    let mut lines: Vec<Line> = Vec::new();
    for source in text.split('\n') {
        let plain: Line = vec![Span::raw(source.to_string())];
        lines.extend(wrap_line(&plain, content_width));
    }
    if lines.is_empty() {
        lines.push(Vec::new());
    }
    if lines.len() > 2 {
        lines.truncate(2);
        let second = lines.remove(1);
        let mut joined: Line = second;
        joined.push(Span::raw(" \u{2026}"));
        lines.insert(1, truncate_line(&joined, content_width, "\u{2026}"));
    }
    lines
        .into_iter()
        .map(|line| {
            let mut row: Line = Vec::new();
            for (index, span) in line.into_iter().enumerate() {
                let content = if index == 0 {
                    format!(" {}", span.content)
                } else {
                    span.content
                };
                row.push(Span::styled(content, style));
            }
            row
        })
        .collect()
}

fn edit_section_rows(edit: &RefinementEditRow, theme: &Theme, width: usize, out: &mut Output) {
    out.branch_text(
        edit.label
            .iter()
            .map(|part| (part.text.as_str(), part.color)),
        theme,
        width,
    );
    for field in &edit.fields {
        out.continuation_text(
            [(field.label.as_str(), Some(ThemeColor::Muted))],
            theme,
            width,
        );
        match &field.change {
            None => out.continuation_text([(field.value.join("\n").as_str(), None)], theme, width),
            Some((removed, added)) => {
                rich_change_rows(removed, added, theme, width, out);
            }
        }
    }
    if let Some(reason) = &edit.reason {
        out.continuation_text(
            [(
                format!("Reason: {reason}").as_str(),
                Some(ThemeColor::Muted),
            )],
            theme,
            width,
        );
    }
}

pub(super) fn for_each_diff_line(
    removed: &[String],
    added: &[String],
    mut visit: impl FnMut(char, &str, &str),
) {
    let line_num_width = removed.len().max(added.len()).to_string().len();
    let mut old_num = 1usize;
    let mut new_num = 1usize;
    for op in line_diff(removed, added) {
        let (prefix, num, line) = match op {
            DiffOp::Context(line) => {
                let num = old_num;
                old_num += 1;
                new_num += 1;
                (' ', num, line)
            }
            DiffOp::Removed(line) => {
                let num = old_num;
                old_num += 1;
                ('-', num, line)
            }
            DiffOp::Added(line) => {
                let num = new_num;
                new_num += 1;
                ('+', num, line)
            }
        };
        let gutter = format!(" {num:>line_num_width$} {prefix} ");
        let content = line.replace('\t', "   ");
        visit(prefix, &gutter, &content);
    }
}

pub(super) fn paint_diff_line(
    prefix: char,
    gutter: &str,
    content: &str,
    content_width: usize,
    theme: &Theme,
) -> (ThemeBg, Vec<Line>) {
    let (bg, gutter_color, content_color) = match prefix {
        '+' => {
            if theme.mode == ColorMode::TrueColor {
                (
                    ThemeBg::ToolDiffAdded,
                    ThemeColor::ToolDiffAdded,
                    ThemeColor::MdCodeBlock,
                )
            } else {
                (
                    ThemeBg::ToolPanel,
                    ThemeColor::ToolDiffAdded,
                    ThemeColor::ToolDiffAdded,
                )
            }
        }
        '-' => {
            if theme.mode == ColorMode::TrueColor {
                (
                    ThemeBg::ToolDiffRemoved,
                    ThemeColor::ToolDiffRemoved,
                    ThemeColor::MdCodeBlock,
                )
            } else {
                (
                    ThemeBg::ToolPanel,
                    ThemeColor::ToolDiffRemoved,
                    ThemeColor::ToolDiffRemoved,
                )
            }
        }
        _ => (
            ThemeBg::ToolPanel,
            ThemeColor::ToolDiffContext,
            ThemeColor::MdCodeBlock,
        ),
    };
    let gutter_width = str_width(gutter);
    let rows = wrap_text(content, content_width)
        .into_iter()
        .enumerate()
        .map(|(index, wrapped_line)| {
            let mut row: Line = Vec::new();
            if index == 0 {
                row.push(Span::styled(
                    gutter.to_string(),
                    theme.fg_style(gutter_color).patch(theme.bg_style(bg)),
                ));
            } else {
                row.push(Span::styled(" ".repeat(gutter_width), theme.bg_style(bg)));
            }
            for span in wrapped_line {
                row.push(Span::styled(
                    span.content,
                    theme.fg_style(content_color).patch(theme.bg_style(bg)),
                ));
            }
            row
        })
        .collect();
    (bg, rows)
}

fn rich_change_rows(
    removed: &[String],
    added: &[String],
    theme: &Theme,
    width: usize,
    out: &mut Output,
) {
    let block_width = crate::branch::branch_content_width(width);
    for_each_diff_line(removed, added, |prefix, gutter, content| {
        let content_width = block_width.saturating_sub(str_width(gutter)).max(1);
        match out {
            Output::Count(count) => {
                *count += crate::width::wrapped_text_count(content, content_width);
            }
            Output::Paint(rows) => {
                let (bg, painted) = paint_diff_line(prefix, gutter, content, content_width, theme);
                for row in painted {
                    let mut inset = vec![Span::raw(crate::branch::BRANCH_INDENT)];
                    inset.extend(pad_with(row, block_width, theme.bg_style(bg)));
                    rows.push(crate::width::truncate_line(&inset, width, ""));
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn change_rows_render_full_context_diff() {
        let theme = Theme::builtin("phoenix", ColorMode::TrueColor);
        let mut out = Output::Paint(Vec::new());
        rich_change_rows(
            &["alpha".to_string(), "beta".to_string()],
            &["alpha".to_string(), "gamma".to_string()],
            &theme,
            40,
            &mut out,
        );
        let Output::Paint(rows) = out else {
            unreachable!()
        };
        let text: Vec<String> = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|s| s.content.as_str())
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect();
        assert_eq!(
            text,
            vec![
                "     1   alpha".to_string(),
                "     2 - beta".to_string(),
                "     2 + gamma".to_string(),
            ],
            "{text:?}"
        );
        assert_eq!(
            rows[1][1].style,
            theme
                .fg_style(ThemeColor::ToolDiffRemoved)
                .patch(theme.bg_style(ThemeBg::ToolDiffRemoved))
        );
        assert_eq!(
            rows[2][1].style,
            theme
                .fg_style(ThemeColor::ToolDiffAdded)
                .patch(theme.bg_style(ThemeBg::ToolDiffAdded))
        );
    }

    #[test]
    fn change_rows_never_overflow_tiny_viewports() {
        let theme = Theme::builtin("phoenix", ColorMode::TrueColor);
        for width in 0..=8 {
            let mut out = Output::Paint(Vec::new());
            rich_change_rows(
                &["one".to_string()],
                &["two".to_string()],
                &theme,
                width,
                &mut out,
            );
            let Output::Paint(rows) = out else {
                unreachable!()
            };
            for row in &rows {
                let total: usize = row.iter().map(|s| str_width(&s.content)).sum();
                assert!(total <= width, "width {width} painted {total}");
            }
        }
    }
}
