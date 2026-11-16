use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ArtifactKind {
    Widget {
        title: String,
    },
    Svg {
        title: String,
    },
    Math,
    Table {
        columns: usize,
    },
    ReactComponent {
        name: String,
    },
}

impl ArtifactKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ArtifactKind::Widget { .. } => "widget",
            ArtifactKind::Svg { .. } => "svg",
            ArtifactKind::Math => "math",
            ArtifactKind::Table { .. } => "table",
            ArtifactKind::ReactComponent { .. } => "react_component",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VerificationFailure {
    TooLarge {
        bytes: usize,
        limit: usize,
    },
    Empty,
    Structure {
        reason: String,
    },
    Script {
        reason: String,
    },
    Math {
        reason: String,
    },
    Table {
        reason: String,
    },
    Component {
        reason: String,
    },
    Render {
        detail: String,
    },
}

impl VerificationFailure {
    pub fn as_str(&self) -> &'static str {
        match self {
            VerificationFailure::TooLarge { .. } => "too_large",
            VerificationFailure::Empty => "empty",
            VerificationFailure::Structure { .. } => "structure",
            VerificationFailure::Script { .. } => "script",
            VerificationFailure::Math { .. } => "math",
            VerificationFailure::Table { .. } => "table",
            VerificationFailure::Component { .. } => "component",
            VerificationFailure::Render { .. } => "render",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactLimits {
    pub max_bytes: usize,
    pub max_table_columns: usize,
    pub max_table_rows: usize,
}

impl Default for ArtifactLimits {
    fn default() -> Self {
        Self {
            max_bytes: 256 * 1024,
            max_table_columns: 64,
            max_table_rows: 2_048,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Verification {
    Passed {
        bytes: usize,
        notes: Vec<String>,
    },
    Failed(VerificationFailure),
}

pub fn verify(kind: &ArtifactKind, body: &str, limits: &ArtifactLimits) -> Verification {
    let bytes = body.len();
    if bytes == 0 {
        return Verification::Failed(VerificationFailure::Empty);
    }
    if bytes > limits.max_bytes {
        return Verification::Failed(VerificationFailure::TooLarge {
            bytes,
            limit: limits.max_bytes,
        });
    }
    match kind {
        ArtifactKind::Widget { .. } => verify_widget(body),
        ArtifactKind::Svg { .. } => verify_svg(body),
        ArtifactKind::Math => verify_math(body),
        ArtifactKind::Table { columns } => verify_table(body, *columns, limits),
        ArtifactKind::ReactComponent { name } => verify_component(body, name),
    }
}

pub const ALLOWED_SCRIPT_HOSTS: &[&str] = &["esm.sh", "cdn.jsdelivr.net", "unpkg.com"];

fn verify_widget(body: &str) -> Verification {
    let (open, close) = count_tags(body, "div");
    if open != close {
        return Verification::Failed(VerificationFailure::Structure {
            reason: format!("{open} `<div>` opened and {close} closed"),
        });
    }
    if body.contains("<iframe") || body.contains("javascript:") {
        return Verification::Failed(VerificationFailure::Script {
            reason: "the widget embeds an iframe or a javascript: address".into(),
        });
    }
    for part in body.split("<script") {
        if let Some(src) = {
            let trimmed = part.trim_start();
            if trimmed.starts_with("src=\"") {
                Some(
                    trimmed
                        .trim_start_matches("src=\"")
                        .split('"')
                        .next()
                        .unwrap_or_default()
                        .to_string(),
                )
            } else {
                None
            }
        } {
            let host_allowed = ALLOWED_SCRIPT_HOSTS.iter().any(|host| src.contains(host));
            if !host_allowed {
                return Verification::Failed(VerificationFailure::Script {
                    reason: format!("`{src}` is not on the script allowlist"),
                });
            }
        }
    }
    Verification::Passed {
        bytes: body.len(),
        notes: vec![format!("{} divs balanced", open)],
    }
}

fn verify_svg(body: &str) -> Verification {
    let trimmed = body.trim();
    if trimmed.starts_with("<svg") {
        let close = count_tags(body, "svg");
        if close.0 != close.1 {
            return Verification::Failed(VerificationFailure::Structure {
                reason: format!("{} `<svg>` opened and {} closed", close.0, close.1),
            });
        }
        if body.contains("<script") {
            return Verification::Failed(VerificationFailure::Script {
                reason: "an SVG carries a script".into(),
            });
        }
        Verification::Passed {
            bytes: body.len(),
            notes: vec![],
        }
    } else {
        Verification::Failed(VerificationFailure::Structure {
            reason: "an SVG artifact starts with `<svg`".into(),
        })
    }
}

fn verify_math(body: &str) -> Verification {
    let dollars = body.matches('$').count();
    if body.contains("$$") && dollars % 2 != 0 {
        return Verification::Failed(VerificationFailure::Math {
            reason: "the display delimiters are unbalanced".into(),
        });
    }
    if !body.contains('$') && !body.contains('\\') {
        return Verification::Failed(VerificationFailure::Math {
            reason: "a math artifact carries TeX or `$…$` delimiters".into(),
        });
    }
    Verification::Passed {
        bytes: body.len(),
        notes: vec![format!("{dollars} dollar signs, balanced")],
    }
}

fn verify_table(body: &str, columns: usize, limits: &ArtifactLimits) -> Verification {
    if columns == 0 || columns > limits.max_table_columns {
        return Verification::Failed(VerificationFailure::Table {
            reason: format!(
                "a table carries between 1 and {} columns",
                limits.max_table_columns
            ),
        });
    }
    let rows: Vec<&str> = body
        .lines()
        .filter(|line| line.trim().contains('|') && !line.trim().matches('|').count().eq(&1))
        .collect();
    let rows: Vec<&str> = rows
        .into_iter()
        .filter(|line| {
            !line.trim().chars().all(|character| {
                character == '|' || character == '-' || character == ':' || character == ' '
            })
        })
        .collect();
    if rows.is_empty() {
        return Verification::Failed(VerificationFailure::Table {
            reason: "the table carries no rows".into(),
        });
    }
    if rows.len() > limits.max_table_rows {
        return Verification::Failed(VerificationFailure::TooLarge {
            bytes: rows.len(),
            limit: limits.max_table_rows,
        });
    }
    for row in &rows {
        let cells = row.split('|').count().saturating_sub(2);
        if cells != columns {
            return Verification::Failed(VerificationFailure::Table {
                reason: format!(
                    "a row carries {} cells against the declared {} columns",
                    cells, columns
                ),
            });
        }
    }
    Verification::Passed {
        bytes: body.len(),
        notes: vec![format!("{} rows of {columns} cells", rows.len())],
    }
}

fn verify_component(body: &str, name: &str) -> Verification {
    if name.trim().is_empty() || !name.chars().next().unwrap_or(' ').is_uppercase() {
        return Verification::Failed(VerificationFailure::Component {
            reason: format!("`{name}` is not a React component name: components are capitalized"),
        });
    }
    let declared = body.contains("function ") || body.contains("const ") || body.contains("=> (");
    if !declared {
        return Verification::Failed(VerificationFailure::Component {
            reason: "the component is not a function definition".into(),
        });
    }
    if !body.contains(name) {
        return Verification::Failed(VerificationFailure::Component {
            reason: format!("the source never mentions `{name}`"),
        });
    }
    let braces = body.matches('{').count();
    let close = body.matches('}').count();
    if braces != close {
        return Verification::Failed(VerificationFailure::Component {
            reason: format!("{braces} braces opened and {close} closed"),
        });
    }
    Verification::Passed {
        bytes: body.len(),
        notes: vec![],
    }
}

fn count_tags(body: &str, name: &str) -> (usize, usize) {
    let open = body
        .match_indices(&format!("<{name}"))
        .filter(|(index, _)| {
            let after = body[*index + name.len() + 1..]
                .chars()
                .next()
                .unwrap_or(' ');
            after.is_whitespace() || after == '>' || after == '/'
        })
        .count();
    let close = body.matches(&format!("</{name}>")).count();
    (open, close)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_artifact_is_refused() {
        let kind = ArtifactKind::Widget { title: "w".into() };
        assert_eq!(
            verify(&kind, "", &ArtifactLimits::default()),
            Verification::Failed(VerificationFailure::Empty)
        );
    }

    #[test]
    fn a_too_large_artifact_is_refused_by_size() {
        let kind = ArtifactKind::Widget { title: "w".into() };
        let body = "x".repeat(300 * 1024);
        assert_eq!(
            verify(&kind, &body, &ArtifactLimits::default()),
            Verification::Failed(VerificationFailure::TooLarge {
                bytes: 300 * 1024,
                limit: 256 * 1024
            })
        );
    }

    #[test]
    fn a_balanced_widget_passes_and_an_unclosed_one_does_not() {
        let limits = ArtifactLimits::default();
        let kind = ArtifactKind::Widget {
            title: "count".into(),
        };
        let good = "<div><div>hi</div></div>";
        assert!(matches!(
            verify(&kind, good, &limits),
            Verification::Passed { .. }
        ));
        let bad = "<div><div>hi</div>";
        assert_eq!(
            verify(&kind, bad, &limits),
            Verification::Failed(VerificationFailure::Structure {
                reason: "2 `<div>` opened and 1 closed".into()
            })
        );
    }

    #[test]
    fn the_script_allowlist_gates_the_scripts() {
        let limits = ArtifactLimits::default();
        let kind = ArtifactKind::Widget {
            title: "chart".into(),
        };
        let good = "<div><script src=\"https://cdn.jsdelivr.net/npm/react\"></script></div>";
        assert!(matches!(
            verify(&kind, good, &limits),
            Verification::Passed { .. }
        ));
        let bad = "<div><script src=\"http://evil.example/x.js\"></script></div>";
        assert!(matches!(
            verify(&kind, bad, &limits),
            Verification::Failed(VerificationFailure::Script { .. })
        ));
    }

    #[test]
    fn an_svg_must_be_an_svg() {
        let limits = ArtifactLimits::default();
        let svg = ArtifactKind::Svg {
            title: "diagram".into(),
        };
        let good = "<svg viewBox=\"0 0 2 2\"><circle r=\"1\"/></svg>";
        assert!(matches!(
            verify(&svg, good, &limits),
            Verification::Passed { .. }
        ));
        let not_svg = "<div>x</div>";
        assert!(matches!(
            verify(&svg, not_svg, &limits),
            Verification::Failed(VerificationFailure::Structure { .. })
        ));
    }

    #[test]
    fn math_must_be_delimited() {
        let limits = ArtifactLimits::default();
        let kind = ArtifactKind::Math;
        assert!(matches!(
            verify(&kind, "$E = mc^2$", &limits),
            Verification::Passed { .. }
        ));
        assert!(matches!(
            verify(&kind, "E = mc^2", &limits),
            Verification::Failed(VerificationFailure::Math { .. })
        ));
    }

    #[test]
    fn a_table_agrees_with_its_declared_columns() {
        let limits = ArtifactLimits::default();
        let good = ArtifactKind::Table { columns: 2 };
        let body = "| one | two |\n| --- | --- |\n| a | b |";
        assert!(matches!(
            verify(&good, body, &limits),
            Verification::Passed { .. }
        ));
        let body = "| one | two | three |\n| --- | --- |\n| a | b | c |";
        assert!(matches!(
            verify(&good, body, &limits),
            Verification::Failed(VerificationFailure::Table { .. })
        ));
    }

    #[test]
    fn a_component_is_a_function_of_a_capitalized_name() {
        let limits = ArtifactLimits::default();
        let kind = ArtifactKind::ReactComponent {
            name: "Sparkline".into(),
        };
        let good = "function Sparkline({data}) { return <svg>{data}</svg>; }";
        assert!(matches!(
            verify(&kind, good, &limits),
            Verification::Passed { .. }
        ));
        let bad_name = ArtifactKind::ReactComponent {
            name: "sparkline".into(),
        };
        assert!(matches!(
            verify(&bad_name, good, &limits),
            Verification::Failed(VerificationFailure::Component { .. })
        ));
    }
}
