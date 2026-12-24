//! Bounded project context for a room bot turn.
//!
//! A bot answering in a project room needs to know the project, not only the
//! message it was mentioned in. The host assembles the context from the
//! existing project repositories and stores it on the durable turn record;
//! this module owns the shape, the hard character budget and the rendering.
//!
//! [`PROJECT_CONTEXT_CHAR_BUDGET`] is a hard upper bound on the rendered text:
//! every section is clipped to what is left of the budget, and
//! [`RenderedProjectContext::included`] records exactly which sections made it
//! into the prompt, so a log or a test can state what the bot saw.

use serde::{Deserialize, Serialize};

/// Hard upper bound, in characters, of one rendered project context.
pub const PROJECT_CONTEXT_CHAR_BUDGET: usize = 6_000;

/// Maximum crew names carried into one bundle.
pub const MAX_CONTEXT_CREW: usize = 32;
/// Maximum open board task lines carried into one bundle.
pub const MAX_CONTEXT_TASKS: usize = 12;
/// Maximum recent room messages carried into one bundle.
pub const MAX_CONTEXT_MESSAGES: usize = 10;

const MAX_DESCRIPTION_CHARS: usize = 600;
const MAX_INSTRUCTIONS_CHARS: usize = 1_200;
const MAX_CREW_NAME_CHARS: usize = 64;
const MAX_TASK_CHARS: usize = 200;
const MAX_MESSAGE_CHARS: usize = 240;
const TRUNCATION_NOTE: &str = "\n[project context truncated]";

/// The project facts one room bot turn may carry.
///
/// Every field is already a projection: the assembly side reads rows from the
/// existing project, crew, board and room repositories and never stores a
/// second copy of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectContext {
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    /// Project instructions (the constitution's human-readable rules).
    #[serde(default)]
    pub instructions: Option<String>,
    /// Active crew member names.
    #[serde(default)]
    pub crew: Vec<String>,
    /// One line per open board task.
    #[serde(default)]
    pub open_tasks: Vec<String>,
    /// One line per recent room message, oldest first.
    #[serde(default)]
    pub recent_messages: Vec<String>,
}

impl ProjectContext {
    /// A bundle is only rendered for a real project: an empty project id or
    /// name means the room is not project-scoped and no context is invented.
    pub fn is_project_scoped(&self) -> bool {
        !self.project_id.trim().is_empty() && !self.name.trim().is_empty()
    }
}

/// One section of the bundle, in rendering order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContextSection {
    Project,
    Crew,
    Board,
    RecentMessages,
}

impl ContextSection {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Crew => "crew",
            Self::Board => "board",
            Self::RecentMessages => "recent_messages",
        }
    }
}

/// The bounded bundle plus the manifest of what it contains.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedProjectContext {
    pub text: String,
    /// Sections that made it into `text`, in rendering order. A section is
    /// listed when at least part of it fit; `truncated` says whether anything
    /// was dropped.
    pub included: Vec<ContextSection>,
    pub truncated: bool,
}

/// Render one project context within [`PROJECT_CONTEXT_CHAR_BUDGET`].
///
/// Returns `None` when the context is not project-scoped. Sections render in
/// priority order (project, crew, board, recent messages): when the budget
/// runs out the later sections are the ones dropped.
pub fn render_project_context(context: &ProjectContext) -> Option<RenderedProjectContext> {
    if !context.is_project_scoped() {
        return None;
    }
    let candidates = [
        (ContextSection::Project, project_section(context)),
        (ContextSection::Crew, crew_section(&context.crew)),
        (ContextSection::Board, board_section(&context.open_tasks)),
        (
            ContextSection::RecentMessages,
            messages_section(&context.recent_messages),
        ),
    ];
    let mut text = String::new();
    let mut remaining = PROJECT_CONTEXT_CHAR_BUDGET;
    let mut truncated = false;
    let mut included = Vec::new();
    for (section, (block, clipped)) in candidates {
        truncated |= clipped;
        if block.is_empty() {
            continue;
        }
        if remaining == 0 {
            truncated = true;
            continue;
        }
        let count = block.chars().count();
        if count <= remaining {
            text.push_str(&block);
            remaining -= count;
        } else {
            text.extend(block.chars().take(remaining));
            remaining = 0;
            truncated = true;
        }
        included.push(section);
    }
    if truncated && remaining >= TRUNCATION_NOTE.chars().count() {
        text.push_str(TRUNCATION_NOTE);
    }
    Some(RenderedProjectContext {
        text,
        included,
        truncated,
    })
}

/// Clip one value to `max_chars`, reporting whether anything was dropped.
fn clip(value: &str, max_chars: usize) -> (String, bool) {
    let trimmed = value.trim();
    let mut chars = trimmed.chars();
    let clipped: String = chars.by_ref().take(max_chars).collect();
    (clipped, chars.next().is_some())
}

fn project_section(context: &ProjectContext) -> (String, bool) {
    let mut truncated = false;
    let mut lines = vec![format!(
        "Project: {} ({})",
        context.name.trim(),
        context.project_id.trim()
    )];
    if let Some(description) = context
        .description
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let (text, clipped) = clip(description, MAX_DESCRIPTION_CHARS);
        truncated |= clipped;
        lines.push(format!("Description: {text}"));
    }
    if let Some(instructions) = context
        .instructions
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let (text, clipped) = clip(instructions, MAX_INSTRUCTIONS_CHARS);
        truncated |= clipped;
        lines.push(format!("Instructions: {text}"));
    }
    (lines.join("\n") + "\n", truncated)
}

fn crew_section(crew: &[String]) -> (String, bool) {
    let mut truncated = crew.len() > MAX_CONTEXT_CREW;
    let names = crew
        .iter()
        .take(MAX_CONTEXT_CREW)
        .filter_map(|name| {
            let (text, clipped) = clip(name, MAX_CREW_NAME_CHARS);
            truncated |= clipped;
            (!text.is_empty()).then_some(text)
        })
        .collect::<Vec<_>>();
    if names.is_empty() {
        return (String::new(), truncated);
    }
    (
        format!("Crew ({}): {}\n", names.len(), names.join(", ")),
        truncated,
    )
}

fn board_section(tasks: &[String]) -> (String, bool) {
    let mut truncated = tasks.len() > MAX_CONTEXT_TASKS;
    let lines = tasks
        .iter()
        .take(MAX_CONTEXT_TASKS)
        .filter_map(|task| {
            let (text, clipped) = clip(task, MAX_TASK_CHARS);
            truncated |= clipped;
            (!text.is_empty()).then(|| format!("- {text}"))
        })
        .collect::<Vec<_>>();
    if lines.is_empty() {
        return (String::new(), truncated);
    }
    (
        format!(
            "Open board tasks ({}):\n{}\n",
            lines.len(),
            lines.join("\n")
        ),
        truncated,
    )
}

fn messages_section(messages: &[String]) -> (String, bool) {
    let mut truncated = messages.len() > MAX_CONTEXT_MESSAGES;
    let lines = messages
        .iter()
        .take(MAX_CONTEXT_MESSAGES)
        .filter_map(|message| {
            let (text, clipped) = clip(message, MAX_MESSAGE_CHARS);
            truncated |= clipped;
            (!text.is_empty()).then(|| format!("- {text}"))
        })
        .collect::<Vec<_>>();
    if lines.is_empty() {
        return (String::new(), truncated);
    }
    (
        format!(
            "Recent room messages ({}):\n{}\n",
            lines.len(),
            lines.join("\n")
        ),
        truncated,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_context() -> ProjectContext {
        ProjectContext {
            project_id: "prj_1".into(),
            name: "Phoenix".into(),
            description: Some("Local-first agent OS".into()),
            instructions: Some("Keep the build clean".into()),
            crew: vec!["alice".into(), "bob".into()],
            open_tasks: vec!["[ready] Fix login".into(), "[running] Ship it".into()],
            recent_messages: vec!["operator: hello".into(), "alice: on it".into()],
        }
    }

    #[test]
    fn a_context_without_a_project_is_not_rendered() {
        assert_eq!(render_project_context(&ProjectContext::default()), None);
        let half = ProjectContext {
            project_id: "prj_1".into(),
            ..ProjectContext::default()
        };
        assert_eq!(render_project_context(&half), None);
    }

    #[test]
    fn a_full_context_lists_every_included_section() {
        let rendered = render_project_context(&full_context()).expect("project context");
        assert!(!rendered.truncated);
        assert_eq!(
            rendered.included,
            vec![
                ContextSection::Project,
                ContextSection::Crew,
                ContextSection::Board,
                ContextSection::RecentMessages,
            ]
        );
        assert!(rendered.text.contains("Project: Phoenix (prj_1)"));
        assert!(rendered.text.contains("Description: Local-first agent OS"));
        assert!(rendered.text.contains("Instructions: Keep the build clean"));
        assert!(rendered.text.contains("Crew (2): alice, bob"));
        assert!(rendered.text.contains("Open board tasks (2):"));
        assert!(rendered.text.contains("Recent room messages (2):"));
    }

    #[test]
    fn empty_sections_are_omitted() {
        let context = ProjectContext {
            project_id: "prj_1".into(),
            name: "Phoenix".into(),
            ..ProjectContext::default()
        };
        let rendered = render_project_context(&context).expect("project context");
        assert_eq!(rendered.included, vec![ContextSection::Project]);
        assert!(!rendered.text.contains("Crew"));
    }

    #[test]
    fn the_rendered_context_never_exceeds_the_budget() {
        let huge = "x".repeat(50_000);
        let context = ProjectContext {
            project_id: "prj_1".into(),
            name: "Phoenix".into(),
            description: Some(huge.clone()),
            instructions: Some(huge.clone()),
            crew: (0..100).map(|index| format!("crew-{index}")).collect(),
            open_tasks: (0..100)
                .map(|index| format!("task-{index} {huge}"))
                .collect(),
            recent_messages: (0..100)
                .map(|index| format!("bot-{index}: {huge}"))
                .collect(),
        };
        let rendered = render_project_context(&context).expect("project context");
        assert!(
            rendered.text.chars().count() <= PROJECT_CONTEXT_CHAR_BUDGET,
            "the bundle exceeded its documented budget: {}",
            rendered.text.chars().count()
        );
        assert!(rendered.truncated);
        assert!(rendered.included.contains(&ContextSection::Project));
    }

    #[test]
    fn items_beyond_the_section_limits_are_dropped_and_flagged() {
        let context = ProjectContext {
            project_id: "prj_1".into(),
            name: "Phoenix".into(),
            crew: (0..40).map(|index| format!("crew-{index}")).collect(),
            ..ProjectContext::default()
        };
        let rendered = render_project_context(&context).expect("project context");
        assert!(rendered.truncated);
        assert!(rendered.text.contains("crew-31"));
        assert!(
            !rendered.text.contains("crew-32"),
            "the crew limit must drop the 33rd name"
        );
    }

    #[test]
    fn a_single_huge_value_is_clipped_in_place() {
        let context = ProjectContext {
            project_id: "prj_1".into(),
            name: "Phoenix".into(),
            description: Some("d".repeat(MAX_DESCRIPTION_CHARS + 100)),
            ..ProjectContext::default()
        };
        let rendered = render_project_context(&context).expect("project context");
        assert!(rendered.truncated);
        assert!(rendered.text.contains("[project context truncated]"));
    }
}
