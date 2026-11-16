use super::r#trait::{ToolCapability, ToolHints};

const DESTRUCTIVE_CAPS: [ToolCapability; 3] = [
    ToolCapability::WriteFiles,
    ToolCapability::ExecuteShell,
    ToolCapability::SystemModification,
];

pub(crate) fn is_destructive(capabilities: &[ToolCapability]) -> bool {
    capabilities
        .iter()
        .any(|cap| DESTRUCTIVE_CAPS.contains(cap))
}

#[allow(dead_code)]
pub(crate) fn is_read_only(capabilities: &[ToolCapability]) -> bool {
    !is_destructive(capabilities)
}

pub(crate) fn is_destructive_hints(hints: &ToolHints) -> bool {
    !hints.read_only && hints.destructive
}

#[allow(dead_code)]
pub(crate) fn is_read_only_hints(hints: &ToolHints) -> bool {
    hints.read_only
}
