//! Shared rendering helpers for the terminal-ui panels (the former
//! per-panel copies were identical).

pub(crate) fn action_row(
    theme: &Theme,
    width: usize,
    label: &str,
    description: &str,
    selected: bool,
) -> Line {
    let mut row = vec![Span::raw(if selected { "\u{203a}" } else { " " })];
    row.push(Span::raw(" "));
    if selected {
        row.push(theme.bold(Span::raw(label.to_string())));
    } else {
        row.push(theme.fg_span(ThemeColor::Text, label.to_string()));
    }
    row.push(theme.fg_span(ThemeColor::Dim, format!("  {description}")));
    hug_row(
        &row,
        str_width(label) + 2 + 2 + str_width(description),
        selected,
        width,
        theme.selection_row_style(),
    )
}
