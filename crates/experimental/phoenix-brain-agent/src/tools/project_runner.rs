use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProjectKind {
    Rust,
    Zig,
    Flutter,
    Node,
    Python,
    Go,
}

impl ProjectKind {
    pub(crate) fn test_command(self) -> &'static str {
        match self {
            ProjectKind::Rust => "cargo test",
            ProjectKind::Zig => "zig build test",
            ProjectKind::Flutter => "flutter test",
            ProjectKind::Node => "npm test",
            ProjectKind::Python => "pytest",
            ProjectKind::Go => "go test ./...",
        }
    }

    pub(crate) fn build_command(self) -> &'static str {
        match self {
            ProjectKind::Rust => "cargo clippy --all-features -- -D warnings",
            ProjectKind::Zig => "zig build",
            ProjectKind::Flutter => "flutter analyze",
            ProjectKind::Node => "npm run build",
            ProjectKind::Python => "python -m compileall -q .",
            ProjectKind::Go => "go build ./...",
        }
    }
}

pub(crate) fn detect(working_dir: &Path) -> Option<ProjectKind> {
    working_dir
        .ancestors()
        .take(MAX_ANCESTORS)
        .find_map(detect_exactly_in)
}

const MAX_ANCESTORS: usize = 6;

fn detect_exactly_in(working_dir: &Path) -> Option<ProjectKind> {
    let has = |name: &str| working_dir.join(name).is_file();
    if has("pubspec.yaml") {
        return Some(ProjectKind::Flutter);
    }
    if has("Cargo.toml") {
        return Some(ProjectKind::Rust);
    }
    if has("build.zig") {
        return Some(ProjectKind::Zig);
    }
    if has("go.mod") {
        return Some(ProjectKind::Go);
    }
    if has("pyproject.toml") || has("setup.py") || has("setup.cfg") {
        return Some(ProjectKind::Python);
    }
    if has("package.json") {
        return Some(ProjectKind::Node);
    }
    None
}

pub(crate) fn fallback_commands(working_dir: &Path, task_type: &str) -> Option<Vec<String>> {
    let kind = detect(working_dir)?;
    match task_type.to_lowercase().as_str() {
        "test" => Some(vec![kind.test_command().to_string()]),
        "build" => Some(vec![kind.build_command().to_string()]),
        _ => None,
    }
}
