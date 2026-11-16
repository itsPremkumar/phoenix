use std::collections::HashSet;

use crate::tools::web_search::{entry_url, is_entry_start, normalize_url};

pub(crate) const SEARCH_TOOLS: &[&str] =
    &["web_search", "exa_search", "brave_search", "serper_search"];

pub(crate) const MAX_SOURCES: usize = 5;

pub(crate) fn is_search_tool(name: &str) -> bool {
    SEARCH_TOOLS.contains(&name)
}

pub(crate) fn harvest_search_sources(outputs: &[String]) -> Vec<(Option<String>, String)> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<(Option<String>, String)> = Vec::new();
    for output in outputs {
        let mut pending_title: Option<String> = None;
        for line in output.lines() {
            if let Some(url) = entry_url(line) {
                if seen.insert(normalize_url(url)) {
                    out.push((pending_title.take(), url.to_string()));
                }
                pending_title = None;
            } else if is_entry_start(line) {
                pending_title = line
                    .trim_start()
                    .split_once(". ")
                    .map(|(_, title)| title.trim().to_string());
            }
        }
    }
    out
}

pub(crate) fn build_sources_footer(
    sources: &[(Option<String>, String)],
    answer: &str,
) -> Option<String> {
    if answer.contains("**Sources**") {
        return None;
    }
    let mut entries: Vec<String> = Vec::new();
    for (title, url) in sources {
        if answer.contains(url.as_str()) {
            continue;
        }
        match title {
            Some(t) if !t.trim().is_empty() => {
                entries.push(format!("- [{}]({})", t.trim(), url));
            }
            _ => entries.push(format!("- {}", url)),
        }
        if entries.len() >= MAX_SOURCES {
            break;
        }
    }
    if entries.is_empty() {
        return None;
    }
    Some(format!("**Sources**\n{}", entries.join("\n")))
}

pub(crate) fn footer_for(answer: &str, search_outputs: &[String]) -> Option<String> {
    if search_outputs.is_empty() {
        return None;
    }
    build_sources_footer(&harvest_search_sources(search_outputs), answer)
}
