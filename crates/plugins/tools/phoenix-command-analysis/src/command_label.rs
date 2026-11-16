pub fn command_label(command: &str) -> String {
    let segments = split_segments(command);
    if segments.is_empty() {
        return String::new();
    }

    let mut kept: Vec<&String> = segments.iter().skip_while(|s| is_bare_cd(s)).collect();

    if kept.is_empty() {
        kept = segments.iter().collect();
    }

    kept.iter()
        .map(|s| collapse_whitespace(s))
        .collect::<Vec<_>>()
        .join("; ")
}

fn is_bare_cd(segment: &str) -> bool {
    segment
        .strip_prefix("cd ")
        .is_some_and(|rest| !rest.trim().is_empty())
}

fn split_segments(command: &str) -> Vec<String> {
    let scanned = crate::shell_scan::scan(command);
    let is_syntax = |c: &crate::shell_scan::ShellChar| !c.literal && !c.quote_mark;

    let mut segments = Vec::new();
    let mut current = String::new();
    let mut i = 0;
    while let Some(c) = scanned.get(i) {
        let double_amp = c.ch == '&'
            && is_syntax(c)
            && scanned
                .get(i + 1)
                .is_some_and(|n| n.ch == '&' && is_syntax(n));
        if double_amp {
            segments.push(std::mem::take(&mut current));
            i += 2;
            continue;
        }
        if is_syntax(c) && (c.ch == '\n' || c.ch == ';') {
            segments.push(std::mem::take(&mut current));
        } else {
            current.push(c.ch);
        }
        i += 1;
    }
    segments.push(current);

    segments
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn collapse_whitespace(segment: &str) -> String {
    segment.split_whitespace().collect::<Vec<_>>().join(" ")
}
