use std::path::{Path, PathBuf};

pub const GUEST_ALLOWED_TOOLS: &[&str] = &[
    "web_search",
    "exa_search",
    "brave_search",
    "read_file",
    "tool_search",
];

pub fn guest_allows(name: &str) -> bool {
    GUEST_ALLOWED_TOOLS.contains(&name)
}

pub fn guest_refusal(name: &str) -> String {
    format!(
        "{name} is not available to a guest turn. This query came from someone who is not the \
         owner of this agent, so the turn is scoped to: {}. Answer from the conversation, from \
         web search, or from a file inside the working directory.",
        GUEST_ALLOWED_TOOLS.join(", ")
    )
}

pub fn path_stays_inside(root: &Path, path: &Path) -> bool {
    let root = canonical_or_normalized(root);
    let target = canonical_or_normalized(path);
    target.starts_with(&root)
}

fn canonical_or_normalized(path: &Path) -> PathBuf {
    if let Ok(real) = path.canonicalize() {
        return real;
    }
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}
