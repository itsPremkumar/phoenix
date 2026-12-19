use minijinja::{Environment, Error as MiniJinjaError};
use serde::Serialize;

use std::collections::HashMap;
use std::sync::OnceLock;

/// Compaction prompt templates, loaded from SurrealDB (`prompt_template`) at
/// startup instead of being embedded as compile-time data.
static TEMPLATES: OnceLock<HashMap<String, String>> = OnceLock::new();

pub const COMPACTION_TEMPLATE: &str = "compaction.md";
pub const COMPACTION_SUMMARY_TEMPLATE: &str = "compaction_summary.md";

/// Install prompt bodies from the database. Called once at startup.
pub fn install_templates(templates: Vec<(String, String)>) {
    let map = templates.into_iter().collect();
    let _ = TEMPLATES.set(map);
}

pub fn builtin_template(name: &str) -> Option<String> {
    TEMPLATES.get()?.get(name).cloned()
}

#[derive(Debug, Clone)]
pub struct Templates {
    pub compaction: String,
    pub summary: String,
}

impl Default for Templates {
    fn default() -> Self {
        Self {
            compaction: builtin_template(COMPACTION_TEMPLATE)
                .unwrap_or_else(|| "Summarize the conversation concisely.".to_string()),
            summary: builtin_template(COMPACTION_SUMMARY_TEMPLATE)
                .unwrap_or_else(|| "Summarize the key points.".to_string()),
        }
    }
}

fn code_fence(code: String) -> String {
    let longest_run = code
        .chars()
        .fold((0usize, 0usize), |(max, run), c| {
            if c == '`' {
                (max.max(run + 1), run + 1)
            } else {
                (max, 0)
            }
        })
        .0;
    let fence = "`".repeat((longest_run + 1).max(3));
    format!("{fence}\n{}\n{fence}", code.trim_end_matches('\n'))
}

pub fn render<T: Serialize>(template: &str, context: &T) -> Result<String, MiniJinjaError> {
    let mut env = Environment::new();
    env.set_syntax(
        minijinja::syntax::SyntaxConfig::builder()
            .trim_blocks(true)
            .lstrip_blocks(true)
            .build()?,
    );
    env.add_filter("code_fence", code_fence);
    env.add_template("template", template)?;
    let rendered = env
        .get_template("template")?
        .render(minijinja::value::Serde(context))?;
    Ok(rendered.trim().to_string())
}
