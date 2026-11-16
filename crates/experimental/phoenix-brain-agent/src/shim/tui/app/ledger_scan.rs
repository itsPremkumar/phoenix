pub struct Ledger<'a> {
    pub is_v2: bool,
    pub body: &'a str,
    pub end: usize,
}

const OPENER: &str = "```ledger";
const V2: &str = "```ledger:v2";
const CLOSER: &str = "```";

pub fn next_ledger(rest: &str) -> Option<Ledger<'_>> {
    let opener_offset = rest.find(OPENER)?;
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

    let after_opener = opener_offset + OPENER.len();
    let line_end = rest[after_opener..]
        .find('\n')
        .map(|n| after_opener + n)
        .unwrap_or(rest.len());
    let opener_line = rest[opener_offset..line_end].trim();
    let is_v2 = opener_line == V2;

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
