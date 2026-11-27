use std::path::Path;

use serde::{Deserialize, Serialize};

pub const MAX_COMMAND_FILE_BYTES: usize = 256 * 1024;

pub const MAX_COMMAND_PROMPT_CHARS: usize = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CommandAction {
    Prompt,
    System,
}

impl CommandAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            CommandAction::Prompt => "prompt",
            CommandAction::System => "system",
        }
    }
}

impl Default for CommandAction {
    fn default() -> Self {
        CommandAction::Prompt
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Command {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_action")]
    pub action: CommandAction,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub review_gate: bool,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub built_in: bool,
}

fn default_action() -> CommandAction {
    CommandAction::Prompt
}

impl Command {
    pub fn builtin(name: &str, description: &str, prompt: &str) -> Self {
        Self {
            name: name.to_string(),
            description: description.to_string(),
            action: CommandAction::Prompt,
            prompt: prompt.to_string(),
            review_gate: false,
            aliases: Vec::new(),
            built_in: true,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    #[error("the command file is larger than the 262144-byte limit")]
    TooLarge,
    #[error("the command file is not valid TOML: {0}")]
    Parse(String),
    #[error("the command name {0:?} is not allowed")]
    InvalidName(String),
    #[error("the command {0:?} has a prompt longer than 16384 characters")]
    PromptTooLong(String),
    #[error("the command {0:?} has no prompt")]
    MissingPrompt(String),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CommandCatalog {
    pub commands: Vec<Command>,
}

impl CommandCatalog {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn builtin() -> Self {
        let commands = vec![
            Command::builtin(
                "help",
                "List the available commands and what they do.",
                "List the available slash commands with a one-line description of each.",
            ),
            Command::builtin(
                "clear",
                "Start a fresh conversation, keeping the workspace and its memories.",
                "Forget the current conversation history and start again. Keep the workspace, \
                 its memories and its skills.",
            ),
            Command::builtin(
                "model",
                "Show the configured models and the one this session is using.",
                "List the configured models with their provider and context window, and say \
                 which one this session is using.",
            ),
            Command::builtin(
                "approvals",
                "List the tool calls waiting for an approval decision.",
                "List the tool calls that are waiting for an approval decision, with the tool, \
                 the arguments and the reason approval was requested.",
            ),
            Command::builtin(
                "diff",
                "Show what changed in the working tree during this turn.",
                "Show the diff of the changes made during this turn, file by file.",
            ),
            Command::builtin(
                "compact",
                "Summarise the conversation so far and continue with less context.",
                "Summarise the conversation so far into a compact continuation note, then \
                 continue from that summary.",
            ),
            Command::builtin(
                "context",
                "Report how much of the model's context window is in use.",
                "Report how many tokens the current conversation occupies, how large the \
                 model's context window is, and what the remaining budget is.",
            ),
            Command::builtin(
                "usage",
                "Report the token and cost usage of this workspace.",
                "Report the token usage and the estimated cost of this session and of the \
                 workspace, broken down by model.",
            ),
            Command::builtin(
                "memory",
                "List the durable memories that apply to this workspace.",
                "List the durable memories that apply to this workspace, with their scope and \
                 confidence. Do not include memories that were not retrieved.",
            ),
            Command::builtin(
                "skills",
                "List the available skills and what each one is for.",
                "List the available skills with a one-line description of each.",
            ),
            Command::builtin(
                "tools",
                "List the tools available in this session.",
                "List the tools available in this session with a one-line description of each.",
            ),
            Command::builtin(
                "mcp",
                "List the MCP servers this session can reach and their tools.",
                "List the MCP servers configured in this session and the tools each one \
                 exposes, with a one-line description per tool. If no MCP servers are \
                 connected, say so plainly.",
            ),
            Command::builtin(
                "plan",
                "Publish or update the plan for the current task.",
                "Publish the plan for the current task as a list of steps with their status, \
                 and explain what changed since the last plan.",
            ),
            Command::builtin(
                "checkpoint",
                "Take a git shadow checkpoint of the working tree.",
                "Take a git shadow checkpoint of the current working tree so the change can be \
                 reverted, and report the checkpoint id.",
            ),
            Command::builtin(
                "artifacts",
                "Show the write history of a file this agent produced.",
                "Show the lineage of the file: every write, its digest and the tool that made \
                 it.",
            ),
            Command::builtin(
                "effects",
                "List the side effects that have not been accounted for.",
                "List the side effects this session started that have not been accounted for, \
                 and say which ones are still unknown.",
            ),
            Command::builtin(
                "cron",
                "List the scheduled jobs and when each one next runs.",
                "List the scheduled jobs: the schedule, the next run times, the last result, \
                 and the last error if there was one.",
            ),
            Command::builtin(
                "goal",
                "Show the current goal and the state of its tasks.",
                "Show the current goal, the plan that decomposed it, and the state of every \
                 task under it.",
            ),
            Command::builtin(
                "doctor",
                "Check the configuration, the database and the workspace roots.",
                "Check the configuration, the database and the workspace roots, and report \
                 anything that is wrong.",
            ),
            Command::builtin(
                "review",
                "Review the pending changes in this repository.",
                "Review the pending changes in this repository for correctness, security and \
                 missing tests, and report the findings by severity.",
            ),
            Command::builtin(
                "cost",
                "Estimate what the current session has cost.",
                "Estimate what the current session has cost, with the token counts and the \
                 price per model.",
            ),
            Command::builtin(
                "swarm",
                "Plan a multi-agent swarm for the requested objective.",
                "The operator wants a multi-agent swarm. Break the requested objective into \
                 specialized roles, propose the swarm roster with each agent's role and its \
                 assigned subtasks, the coordination order between them, and how their \
                 results merge. Do not claim any agent was spawned: present the plan and ask \
                 for confirmation before dispatching. The operator's request follows.",
            ),
            Command::builtin(
                "research",
                "Run a structured multi-stage research pass.",
                "Research the operator's topic in stages: first state what is being asked and \
                 the search strategy, then gather sources with the available search and read \
                 tools, then synthesize findings with citations, and end with what remains \
                 unverified. Prefer primary sources and say when evidence conflicts. The \
                 operator's request follows.",
            ),
            Command::builtin(
                "code",
                "Make a focused code change and report its verification.",
                "Make the requested code change. Follow the repository's own conventions, \
                 keep the change minimal, and finish by stating exactly which checks you ran \
                 (build, tests, lint) with their results. Never report a check you did not \
                 run. The operator's request follows.",
            ),
            Command::builtin(
                "verify",
                "Verify the current work by running real checks.",
                "Verify the current work by running the project's own declared checks (test \
                 scripts, typecheck, lint) rather than reading code. Report each command you \
                 ran with its real exit status and output summary, and separate what passed \
                 from what was not covered. Do not weaken a failing test to make it pass; \
                 report the failure instead. The operator's request follows.",
            ),
            Command::builtin(
                "browser",
                "Drive the browser against a target and report what was observed.",
                "Use the browser tools to open the target the operator names, exercise it, \
                 and report what was actually observed — URLs, visible content, errors — \
                 separating observation from inference. If no browser tool is available, say \
                 so instead of simulating results. The operator's request follows.",
            ),
        ];
        Self { commands }
    }

    pub fn load(path: &Path) -> Result<Self, CommandError> {
        let metadata = match std::fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::empty())
            }
            Err(error) => {
                return Err(CommandError::Parse(format!(
                    "the command file could not be inspected: {error}"
                )))
            }
        };
        if metadata.len() as usize > MAX_COMMAND_FILE_BYTES {
            return Err(CommandError::TooLarge);
        }
        let text = std::fs::read_to_string(path).map_err(|e| CommandError::Parse(e.to_string()))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, CommandError> {
        #[derive(Debug, Deserialize)]
        struct RawCommand {
            name: String,
            #[serde(default)]
            description: String,
            #[serde(default)]
            action: Option<CommandAction>,
            #[serde(default)]
            prompt: String,
            #[serde(default)]
            review_gate: bool,
            #[serde(default)]
            aliases: Vec<String>,
        }

        #[derive(Debug, Deserialize)]
        struct RawFile {
            #[serde(default, rename = "commands")]
            commands: Vec<RawCommand>,
        }

        let raw: RawFile =
            toml::from_str(text).map_err(|error| CommandError::Parse(error.to_string()))?;
        let mut commands = Vec::with_capacity(raw.commands.len());
        for entry in raw.commands {
            let name = entry.name.trim().to_string();
            if name.is_empty()
                || name.contains('/')
                || name.contains('\\')
                || name.contains("..")
                || name.starts_with('.')
            {
                return Err(CommandError::InvalidName(entry.name));
            }
            if entry.action.unwrap_or_default() == CommandAction::Prompt
                && entry.prompt.trim().is_empty()
            {
                return Err(CommandError::MissingPrompt(name));
            }
            if entry.prompt.chars().count() > MAX_COMMAND_PROMPT_CHARS {
                return Err(CommandError::PromptTooLong(name));
            }
            commands.push(Command {
                name,
                description: entry.description,
                action: entry.action.unwrap_or_default(),
                prompt: entry.prompt,
                review_gate: entry.review_gate,
                aliases: entry.aliases,
                built_in: false,
            });
        }
        Ok(Self { commands })
    }

    pub fn merge(mut self, other: CommandCatalog) -> Self {
        for incoming in other.commands {
            self.commands
                .retain(|existing| !existing.name.eq_ignore_ascii_case(&incoming.name));
            self.commands.push(incoming);
        }
        self
    }

    pub fn find(&self, name: &str) -> Option<&Command> {
        let needle = name.trim().trim_start_matches('/');
        self.commands.iter().find(|command| {
            command.name.eq_ignore_ascii_case(needle)
                || command
                    .aliases
                    .iter()
                    .any(|alias| alias.eq_ignore_ascii_case(needle))
        })
    }

    pub fn len(&self) -> usize {
        self.commands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    pub fn render_index(&self, max_bytes: usize) -> String {
        if self.commands.is_empty() {
            return String::new();
        }
        let mut out = String::from(
            "--- Available commands ---\nType `/<name>` to run one. Each command is expanded \
             into a prompt when you run it.\n",
        );
        let mut used = out.len();
        for command in &self.commands {
            let line = if command.description.is_empty() {
                format!("- /{}\n", command.name)
            } else {
                format!("- /{} — {}\n", command.name, command.description)
            };
            if used + line.len() > max_bytes {
                break;
            }
            used += line.len();
            out.push_str(&line);
        }
        out.trim_end().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_builtin_catalog_has_unique_names() {
        let catalog = CommandCatalog::builtin();
        let mut names: Vec<String> = catalog
            .commands
            .iter()
            .map(|command| command.name.to_ascii_lowercase())
            .collect();
        names.sort();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count, "built-in command names must be unique");
    }

    #[test]
    fn a_user_command_replaces_a_builtin_of_the_same_name() {
        let merged = CommandCatalog::builtin().merge(
            CommandCatalog::parse(
                "[[commands]]\nname = \"help\"\ndescription = \"my help\"\nprompt = \"do the thing\"\n",
            )
            .unwrap(),
        );
        let help = merged.find("help").expect("help");
        assert_eq!(help.description, "my help");
        assert!(!help.built_in);
    }

    #[test]
    fn a_command_is_found_by_alias() {
        let catalog = CommandCatalog::parse(
            "[[commands]]\nname = \"audit\"\ndescription = \"d\"\nprompt = \"p\"\naliases = [\"sec\"]\n",
        )
        .unwrap();
        assert!(catalog.find("sec").is_some());
        assert!(catalog.find("/audit").is_some());
        assert!(catalog.find("missing").is_none());
    }

    #[test]
    fn a_command_without_a_prompt_is_rejected() {
        let error = CommandCatalog::parse("[[commands]]\nname = \"x\"\n").unwrap_err();
        assert!(matches!(error, CommandError::MissingPrompt(_)));
    }

    #[test]
    fn a_command_with_a_path_in_its_name_is_rejected() {
        let error = CommandCatalog::parse("[[commands]]\nname = \"../evil\"\nprompt = \"p\"\n")
            .unwrap_err();
        assert!(matches!(error, CommandError::InvalidName(_)));
    }

    #[test]
    fn an_uninspectable_command_file_is_an_error_not_an_empty_catalog() {
        let error = CommandCatalog::load(Path::new("invalid\0commands.toml"))
            .expect_err("a failed metadata probe is not evidence of an empty catalog");
        assert!(matches!(error, CommandError::Parse(_)));
        assert!(CommandCatalog::load(Path::new("definitely-missing-commands.toml"))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn the_index_lists_names_and_descriptions_only() {
        let catalog = CommandCatalog::builtin();
        let index = catalog.render_index(8192);
        assert!(index.contains("/help"));
        assert!(index.contains("List the available commands"));
        assert!(!index.contains("Forget the current conversation history"));
    }

    #[test]
    fn the_index_respects_its_byte_budget() {
        let catalog = CommandCatalog::builtin();
        let index = catalog.render_index(200);
        assert!(index.len() <= 400, "the index must stay near its budget");
    }
}
