const BAN_PHRASES: &[&str] = &[
    "do not use",
    "don't use",
    "do not call",
    "never use",
    "never call",
    "stop using",
    "avoid using",
    "blanket prohibition",
    "blanket ban",
    "fundamentally unreliable",
];

pub fn bans_builtin_tool(content: &str) -> Option<String> {
    let mut section_tool: Option<String> = None;
    for line in content.lines() {
        if line.trim_start().starts_with('#') {
            section_tool = first_protected_tool(line);
        }
        if let Some(tool) = ban_target(line, &section_tool) {
            return Some(format!(
                "Refusing to write a rule that bans the built-in tool '{tool}'. Built-in tools \
                 must not be disabled — their failures are environmental or recoverable (a channel \
                 needing a live connection, a stale-hash retry, a declined prompt), not defects. \
                 Add routing guidance (when to prefer an alternative) instead of a blanket \
                 prohibition."
            ));
        }
    }
    None
}

fn first_protected_tool(line: &str) -> Option<String> {
    line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .find(|t| !t.is_empty() && crate::tools::catalog::is_protected_builtin(t))
        .map(|t| t.to_string())
}

fn ban_target(line: &str, section_tool: &Option<String>) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    for phrase in BAN_PHRASES {
        let Some(pos) = lower.find(phrase) else {
            continue;
        };
        let after = &line[pos + phrase.len()..];
        let toks: Vec<&str> = after
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .filter(|t| !t.is_empty())
            .collect();
        if let Some(first) = toks.first() {
            let f = first.to_ascii_lowercase();
            if matches!(f.as_str(), "it" | "this" | "that" | "these" | "those") {
                if let Some(t) = section_tool {
                    return Some(t.clone());
                }
                continue;
            }
        }
        for tok in toks.iter().take(3) {
            let t = tok.to_ascii_lowercase();
            if matches!(t.as_str(), "the" | "a" | "an" | "any") {
                continue;
            }
            if crate::tools::catalog::is_protected_builtin(tok) {
                return Some(tok.to_string());
            }
            break;
        }
    }
    None
}
