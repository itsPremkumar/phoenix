const DIVIDER_CHARS: [char; 9] = ['-', '=', '_', '*', '#', '~', '.', '+', '|'];

pub(crate) const MIN_RUN: usize = 64;

pub(crate) fn degenerate_run(window: &str, min_run: usize) -> Option<(char, usize)> {
    let last = window.chars().next_back()?;
    if last.is_whitespace() {
        return None;
    }
    let len = window.chars().rev().take_while(|c| *c == last).count();
    let needed = if DIVIDER_CHARS.contains(&last) {
        min_run * 4
    } else {
        min_run
    };
    (len >= needed).then_some((last, len))
}
