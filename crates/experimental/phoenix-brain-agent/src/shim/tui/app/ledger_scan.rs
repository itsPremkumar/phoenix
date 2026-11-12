//! Scan persisted assistant content for embedded tool ledgers (#2122).
//!
//! The TUI appends a "ledger" block to each assistant message it renders:
//! a fenced block whose opener is ` ```ledger ` (v1 — plain-text lines) or
//! ` ```ledger:v2 ` (v2 — a JSON array of entries, each with `i` for the
//! tool input and `d` for the display description). [`next_ledger`] walks
//! a message's text and hands back the blocks one at a time so callers can
//! audit what tools actually ran, including turns long past.
//!
//! This is a reconstruction of the upstream scanner with the fence
//! convention documented here; the audit consumer only relies on
//! [`Ledger::is_v2`], [`Ledger::body`] and [`Ledger::end`].

/// One ledger block found in message content.
pub struct Ledger<'a> {
    /// `true` for ` ```ledger:v2 ` blocks (JSON entries), `false` for v1.
    pub is_v2: bool,
    /// The text between the fences — the ledger payload.
    pub body: &'a str,
    /// Byte offset just past the closing fence, so a caller can advance
    /// with `rest = &rest[ledger.end..]`.
    pub end: usize,
}

/// The opener prefix shared by both ledger fence forms.
const OPENER: &str = "```ledger";
/// The v2 opener: ` ```ledger:v2 `.
const V2: &str = "```ledger:v2";
/// The closing fence line.
const CLOSER: &str = "```";

/// The first ledger block in `rest`, if any.
pub fn next_ledger(rest: &str) -> Option<Ledger<'_>> {
    let opener_offset = rest.find(OPENER)?;
    // The opener must start a line to be a fence, not an inline mention.
    if opener_offset > 0 {
        let prev = rest[..opener_offset].chars().last()?;
        if prev != '\n' {
            return next_ledger(&rest[opener_offset + OPENER.len()..])
                .map(|later| Ledger {
                    is_v2: later.is_v2,
                    body: later.body,
                    end: later.end + opener_offset + OPENER.len(),
                });
        }
    }

    // The opener line runs to the first newline (or end of text).
    let after_opener = opener_offset + OPENER.len();
    let line_end = rest[after_opener..]
        .find('\n')
        .map(|n| after_opener + n)
        .unwrap_or(rest.len());
    let opener_line = rest[opener_offset..line_end].trim();
    let is_v2 = opener_line == V2;

    // The body runs from the next line to the closing fence line.
    let body_start = if line_end < rest.len() { line_end + 1 } else { rest.len() };
    let remainder = &rest[body_start..];
    let (body, end) = match remainder.find(CLOSER) {
        Some(close) if remainder[close..].starts_with(CLOSER) => {
            let close_abs = body_start + close;
            let after_close = close_abs + CLOSER.len();
            let end = if rest[after_close..].starts_with('\n') {
                after_close + 1
            } else {
                after_close
            };
            (&rest[body_start..close_abs], end)
        }
        // Unterminated block: the body runs to the end of the text.
        _ => (&rest[body_start..], rest.len()),
    };

    Some(Ledger { is_v2, body, end })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_v2_ledger_and_advances() {
        let text = "before\n```ledger:v2\n[{\"i\":\"sleep 30\"}]\n```\nafter";
        let ledger = next_ledger(text).expect("ledger found");
        assert!(ledger.is_v2);
        assert_eq!(ledger.body, "[{\"i\":\"sleep 30\"}]");
        let rest = &text[ledger.end..];
        assert_eq!(rest, "after");
        assert!(next_ledger(rest).is_none());
    }

    #[test]
    fn finds_v1_ledger() {
        let text = "```ledger\nbash: sleep 30\n```";
        let ledger = next_ledger(text).expect("ledger found");
        assert!(!ledger.is_v2);
        assert_eq!(ledger.body, "bash: sleep 30");
    }
}
