use super::*;

pub(crate) fn render_refinement_outcome(
    row: &RefinementOutcomeRow,
    detail: Detail,
    theme: &Theme,
    width: usize,
) -> Vec<Line> {
    let mut out = vec![spacer()];
    let header = text_rows(
        &vec![Span::styled(
            format!("\u{25c6} {}", row.header),
            theme.fg_style(ThemeColor::RefinementHeader),
        )],
        width,
    );
    out.extend(header);
    let summary = if row.summary.trim().is_empty() {
        "No summary was recorded for this harness change."
    } else {
        row.summary.trim()
    };
    out.extend(event_summary_rows(
        summary,
        detail.tool_output_expanded(),
        ThemeColor::RefinementSummary,
        theme,
        width,
    ));
    if detail.tool_output_expanded() {
        out.push(spacer());
        out.extend(continuation_rows_over(
            &vec![Span::styled(
                row.meta.clone(),
                theme.fg_style(ThemeColor::Dim),
            )],
            width,
        ));
        for edit in &row.edits {
            out.push(spacer());
            out.extend(edit_section_rows(edit, theme, width));
        }
    }
    out
}

fn event_summary_rows(
    summary: &str,
    expanded: bool,
    color: ThemeColor,
    theme: &Theme,
    width: usize,
) -> Vec<Line> {
    let text = if expanded {
        summary.to_string()
    } else {
        summary.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    if expanded {
        let rows = branch_rows_over(
            &vec![Span::styled(text, theme.fg_style(color))],
            theme,
            width,
        );
        return rows;
    }
    let content_width = width.saturating_sub(1).max(1);
    super::layout::collapsed_summary_rows(&text, color, theme, content_width)
}

fn branch_rows_over(line: &Line, theme: &Theme, width: usize) -> Vec<Line> {
    crate::branch::branch_block(line, theme, width)
}

fn continuation_rows_over(line: &Line, width: usize) -> Vec<Line> {
    let flat: String = line.iter().map(|span| span.content.as_str()).collect();
    if flat.trim().is_empty() {
        return Vec::new();
    }
    let content_width = crate::branch::branch_content_width(width);
    let mut rows: Vec<Line> = Vec::new();
    for source in crate::branch::split_line_on_newlines(line) {
        for wrapped in wrap_line(&source, content_width) {
            let mut row: Line = vec![Span::raw(crate::branch::BRANCH_INDENT.to_string())];
            row.extend(wrapped);
            rows.push(truncate_line(&row, width, ""));
        }
    }
    rows
}

fn edit_section_rows(edit: &RefinementEditRow, theme: &Theme, width: usize) -> Vec<Line> {
    let mut label: Line = Vec::new();
    for part in &edit.label {
        label.push(label_part(part, theme));
    }
    let mut out = branch_rows_over(&label, theme, width);
    for field in &edit.fields {
        out.extend(continuation_rows_over(
            &vec![Span::styled(
                field.label.clone(),
                theme.fg_style(ThemeColor::Muted),
            )],
            width,
        ));
        match &field.change {
            None => {
                out.extend(continuation_rows_over(
                    &vec![Span::raw(field.value.join("\n"))],
                    width,
                ));
            }
            Some((removed, added)) => {
                for row in rich_change_rows(
                    removed,
                    added,
                    theme,
                    crate::branch::branch_content_width(width),
                ) {
                    let mut inset: Line = vec![Span::raw(crate::branch::BRANCH_INDENT)];
                    inset.extend(row);
                    out.push(crate::width::truncate_line(&inset, width, ""));
                }
            }
        }
    }
    if let Some(reason) = &edit.reason {
        out.extend(continuation_rows_over(
            &vec![Span::styled(
                format!("Reason: {reason}"),
                theme.fg_style(ThemeColor::Muted),
            )],
            width,
        ));
    }
    out
}

fn label_part(part: &LabelPart, theme: &Theme) -> Span {
    match part.color {
        Some(color) => Span::styled(part.text.clone(), theme.fg_style(color)),
        None => Span::raw(part.text.clone()),
    }
}

fn rich_change_rows(
    removed: &[String],
    added: &[String],
    theme: &Theme,
    width: usize,
) -> Vec<Line> {
    let mut rows: Vec<Line> = Vec::new();
    super::layout::for_each_diff_line(removed, added, |prefix, gutter, content| {
        let content_width = width.saturating_sub(str_width(gutter)).max(1);
        let (bg, painted) =
            super::layout::paint_diff_line(prefix, gutter, content, content_width, theme);
        for row in painted {
            rows.push(pad_with(row, width, theme.bg_style(bg)));
        }
    });
    rows
}
