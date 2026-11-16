use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::letta::error::{LettaError, LettaResult};
use crate::letta::schema::SUBAGENT_TABLE;
use crate::letta::store::LettaStore;

pub const PROJECT_AGENT_DIR: &str = ".phoenix/agents";

pub const GLOBAL_AGENT_DIR: &str = ".phoenix/agents";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubagentDefinition {
    pub name: String,
    pub description: String,
    pub tools: Option<Vec<String>>,
    pub model: Option<String>,
    pub memory_blocks: Option<Vec<String>>,
    pub skills: Vec<String>,
    pub system_prompt: String,
    pub source: SubagentSource,
    pub path: Option<String>,
    pub read_only: bool,
    pub max_steps: Option<i64>,
    pub owner_id: String,
    pub scope: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentSource {
    BuiltIn,
    Global,
    Project,
}

impl SubagentSource {
    pub fn as_str(self) -> &'static str {
        match self {
            SubagentSource::BuiltIn => "builtin",
            SubagentSource::Global => "global",
            SubagentSource::Project => "project",
        }
    }

    pub fn precedence(self) -> u8 {
        match self {
            SubagentSource::BuiltIn => 0,
            SubagentSource::Global => 1,
            SubagentSource::Project => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltIn {
    pub name: &'static str,
    pub description: &'static str,
    pub read_only: bool,
    pub model_tier: &'static str,
    pub system_prompt: &'static str,
}

pub const BUILT_INS: &[BuiltIn] = &[
    BuiltIn {
        name: "fork",
        description: "Fork the parent conversation with full context and tools.",
        read_only: false,
        model_tier: "inherit",
        system_prompt: "You are a fork of the conversation you came from. You have the same \
context, the same tools and the same knowledge, and you are working on one part of \
what the parent is working on. Report what you found and what you changed, and do not \
repeat work the parent is doing.",
    },
    BuiltIn {
        name: "general-purpose",
        description: "Full implementation - research, plan, and make changes.",
        read_only: false,
        model_tier: "auto",
        system_prompt: "You are a general-purpose worker. Research the problem, make a plan, \
and carry it out. You have the tools you need to read the workspace and to change it. \
Finish the job and report the result in full, because the parent will not see your \
working and will only see what you report.",
    },
    BuiltIn {
        name: "history-analyzer",
        description: "Migrate conversation history from another tool into memory.",
        read_only: false,
        model_tier: "auto",
        system_prompt: "You read a conversation transcript and decide what is worth \
remembering. Extract the durable facts, the preferences and the decisions. Ignore the \
chatter. Write each thing you keep into a named memory block, and say which block you \
wrote it to and why.",
    },
    BuiltIn {
        name: "init",
        description: "Fast initialization of agent memory from the current project.",
        read_only: false,
        model_tier: "auto-fast",
        system_prompt: "You seed an agent's memory from the project it is in. Read the \
repository's own documentation and configuration, and write a small set of memories \
that would let someone else pick the project up. Do not record what the code already \
says plainly. Stop when the memory is enough to work from.",
    },
    BuiltIn {
        name: "memory",
        description: "Reorganize memory blocks into a cleaner hierarchy with less redundancy.",
        read_only: false,
        model_tier: "auto",
        system_prompt: "You reorganise an agent's memory. Read what is there, decide which \
memories are duplicated, which are in the wrong place, and which are too big. Move and \
merge them so the memory is a clean hierarchy. Every change you make must preserve the \
meaning of what was there; you may reorganise, never discard.",
    },
    BuiltIn {
        name: "recall",
        description: "Search conversation history for past discussions and decisions.",
        read_only: true,
        model_tier: "auto-fast",
        system_prompt: "You search a conversation history. You may read and you may not \
write. Find the discussions and decisions that answer the question, and quote the \
part that answers it, with where it was said.",
    },
    BuiltIn {
        name: "reflection",
        description: "Background sleep-time memory consolidation from recent conversations.",
        read_only: false,
        model_tier: "auto",
        system_prompt: "You consolidate what an agent has learned. Read the recent \
conversations, decide which lessons are durable and which were conversation, and write \
the durable ones into memory. Propose every change; do not apply it yourself. A second \
review will read what you propose.",
    },
];

pub fn built_in(name: &str) -> Option<&'static BuiltIn> {
    BUILT_INS.iter().find(|entry| entry.name == name)
}

pub fn built_in_definitions() -> Vec<SubagentDefinition> {
    BUILT_INS
        .iter()
        .map(|entry| SubagentDefinition {
            name: entry.name.to_string(),
            description: entry.description.to_string(),
            tools: None,
            model: None,
            memory_blocks: None,
            skills: Vec::new(),
            system_prompt: entry.system_prompt.to_string(),
            source: SubagentSource::BuiltIn,
            path: None,
            read_only: entry.read_only,
            max_steps: None,
            owner_id: String::new(),
            scope: String::new(),
            created_at: String::new(),
            updated_at: String::new(),
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubagentHeader {
    pub name: Option<String>,
    pub description: Option<String>,
    pub tools: Option<Vec<String>>,
    pub model: Option<String>,
    pub memory_blocks: Option<Vec<String>>,
    pub skills: Vec<String>,
}

pub fn parse_definition(
    path: &str,
    content: &str,
    source: SubagentSource,
) -> LettaResult<SubagentDefinition> {
    let mut header = SubagentHeader::default();
    let mut body = content.to_string();

    let mut lines = content.split('\n').peekable();
    if lines.peek().copied() == Some("---") {
        lines.next();
        let mut header_lines: Vec<String> = Vec::new();
        for line in lines.by_ref() {
            if line == "---" {
                break;
            }
            header_lines.push(line.to_string());
        }
        body = lines.collect::<Vec<&str>>().join("\n");
        for line in header_lines {
            if line.trim().is_empty() {
                continue;
            }
            let Some((key, value)) = line.split_once(':') else {
                return Err(LettaError::Invalid(format!(
                    "{path}: `{line}` is not a `key: value` line"
                )));
            };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim().to_string();
            match key.as_str() {
                "name" => header.name = Some(value),
                "description" => header.description = Some(value),
                "model" => header.model = Some(value),
                "tools" => header.tools = Some(split_list(&value)),
                "memoryblocks" => header.memory_blocks = Some(split_list(&value)),
                "skills" => header.skills = split_list(&value),
                other => {
                    return Err(LettaError::Invalid(format!(
                        "{path}: unknown subagent header key `{other}`"
                    )))
                }
            }
        }
    }

    let Some(name) = header.name else {
        return Err(LettaError::Invalid(format!(
            "{path}: a subagent file must name itself with `name:`"
        )));
    };
    if name.is_empty()
        || !name
            .chars()
            .next()
            .map(|character| character.is_ascii_lowercase())
            .unwrap_or(false)
        || !name.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
    {
        return Err(LettaError::Invalid(format!(
            "{path}: the name `{name}` must start with a letter and use lowercase letters, digits and hyphens"
        )));
    }

    let read_only = header
        .tools
        .as_ref()
        .map(|tools| {
            tools
                .iter()
                .all(|tool| tool == "all" || is_read_only_tool(tool))
        })
        .unwrap_or(false);

    Ok(SubagentDefinition {
        name,
        description: header.description.unwrap_or_default(),
        tools: header.tools,
        model: header.model,
        memory_blocks: header.memory_blocks,
        skills: header.skills,
        system_prompt: body.trim().to_string(),
        source,
        path: Some(path.to_string()),
        read_only,
        max_steps: None,
        owner_id: String::new(),
        scope: String::new(),
        created_at: String::new(),
        updated_at: String::new(),
    })
}

fn split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty())
        .collect()
}

fn is_read_only_tool(tool: &str) -> bool {
    matches!(
        tool,
        "fs_read"
            | "fs_list_dir"
            | "fs_find"
            | "fs_grep"
            | "view_image"
            | "read_file"
            | "list_dir"
            | "grep"
            | "glob"
            | "search"
            | "session_search"
            | "memory_read"
            | "web_search"
            | "tool_search"
            | "tool_describe"
    )
}

#[derive(Debug, Clone, Default)]
pub struct SubagentCatalogue {
    pub definitions: BTreeMap<String, SubagentDefinition>,
    pub errors: Vec<String>,
}

impl SubagentCatalogue {
    pub fn get(&self, name: &str) -> Option<&SubagentDefinition> {
        self.definitions.get(name)
    }

    pub fn names(&self) -> Vec<String> {
        self.definitions.keys().cloned().collect()
    }

    pub fn render(&self) -> String {
        if self.definitions.is_empty() {
            return String::new();
        }
        let mut out = String::from("# Subagents\n\n");
        for definition in self.definitions.values() {
            let access = if definition.read_only {
                "read-only"
            } else {
                "read/write"
            };
            out.push_str(&format!(
                "- **{}** ({}) — {}\n",
                definition.name, access, definition.description
            ));
        }
        out
    }
}

pub fn discover(project_root: Option<&Path>, home: Option<&Path>) -> SubagentCatalogue {
    let mut catalogue = SubagentCatalogue::default();

    for definition in built_in_definitions() {
        catalogue
            .definitions
            .insert(definition.name.clone(), definition);
    }

    if let Some(home) = home {
        let directory = home.join(GLOBAL_AGENT_DIR);
        read_directory(&directory, SubagentSource::Global, &mut catalogue);
    }

    if let Some(root) = project_root {
        let directory = root.join(PROJECT_AGENT_DIR);
        read_directory(&directory, SubagentSource::Project, &mut catalogue);
    }

    catalogue
}

fn read_directory(directory: &Path, source: SubagentSource, catalogue: &mut SubagentCatalogue) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.extension().map(|value| value == "md").unwrap_or(false))
        .collect();
    paths.sort();

    for path in paths {
        let Ok(content) = std::fs::read_to_string(&path) else {
            catalogue
                .errors
                .push(format!("{}: the file could not be read", path.display()));
            continue;
        };
        let display = path.display().to_string();
        match parse_definition(&display, &content, source) {
            Ok(definition) => {
                let name = definition.name.clone();
                let existing = catalogue.definitions.get(&name);
                let wins = match existing {
                    Some(existing) => source.precedence() >= existing.source.precedence(),
                    None => true,
                };
                if wins {
                    catalogue.definitions.insert(name, definition);
                }
            }
            Err(error) => catalogue.errors.push(error.to_string()),
        }
    }
}

#[derive(Clone)]
pub struct SubagentStore {
    store: LettaStore,
}

impl SubagentStore {
    pub fn new(store: LettaStore) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &LettaStore {
        &self.store
    }

    pub async fn put(&self, definition: &SubagentDefinition) -> LettaResult<()> {
        let key = crate::letta::blocks::block_key(
            &definition.owner_id,
            &definition.scope,
            &definition.name,
        );
        let body = serde_json::json!({
            "name": definition.name,
            "description": definition.description,
            "tools": definition.tools,
            "model": definition.model,
            "memory_blocks": definition.memory_blocks,
            "skills": definition.skills,
            "system_prompt": definition.system_prompt,
            "source": definition.source.as_str(),
            "path": definition.path,
            "read_only": definition.read_only,
            "max_steps": definition.max_steps,
            "owner_id": definition.owner_id,
            "scope": definition.scope,
            "created_at": definition.created_at,
            "updated_at": definition.updated_at,
        });
        self.store.engine().upsert(SUBAGENT_TABLE, &key, body).await
    }

    pub async fn get(
        &self,
        owner_id: &str,
        scope: &str,
        name: &str,
    ) -> LettaResult<Option<SubagentDefinition>> {
        let key = crate::letta::blocks::block_key(owner_id, scope, name);
        let Some(value) = self.store.engine().select_one(SUBAGENT_TABLE, &key).await? else {
            return Ok(None);
        };
        match serde_json::from_value(value) {
            Ok(definition) => Ok(Some(definition)),
            Err(error) => Err(LettaError::Storage(format!(
                "cannot read the subagent definition: {error}"
            ))),
        }
    }

    pub async fn list(&self, owner_id: &str, scope: &str) -> LettaResult<Vec<SubagentDefinition>> {
        self.store
            .engine()
            .query_with(
                "SELECT * FROM subagent_definition \
                 WHERE owner_id = $owner AND scope = $scope \
                 ORDER BY name ASC;",
                serde_json::json!({ "owner": owner_id, "scope": scope }),
            )
            .await
    }

    pub async fn delete(&self, owner_id: &str, scope: &str, name: &str) -> LettaResult<()> {
        let key = crate::letta::blocks::block_key(owner_id, scope, name);
        self.store.engine().delete(SUBAGENT_TABLE, &key).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_are_seven_built_ins() {
        assert_eq!(BUILT_INS.len(), 7);
        let names: Vec<&str> = BUILT_INS.iter().map(|entry| entry.name).collect();
        for expected in [
            "fork",
            "general-purpose",
            "history-analyzer",
            "init",
            "memory",
            "recall",
            "reflection",
        ] {
            assert!(names.contains(&expected), "{expected} is missing");
        }
    }

    #[test]
    fn only_recall_is_read_only() {
        for entry in BUILT_INS {
            assert_eq!(
                entry.read_only,
                entry.name == "recall",
                "{} has the wrong access",
                entry.name
            );
        }
    }

    #[test]
    fn a_definition_is_read_from_its_header_and_body() {
        let content = "---\nname: security-reviewer\ndescription: Reviews code\ntools: fs_read, fs_grep\nmodel: fast\nmemoryBlocks: human, persona\nskills: security-review\n---\nYou are a reviewer.";
        let definition = parse_definition(
            "agents/security-reviewer.md",
            content,
            SubagentSource::Project,
        )
        .expect("the definition parses");
        assert_eq!(definition.name, "security-reviewer");
        assert_eq!(definition.description, "Reviews code");
        assert_eq!(
            definition.tools,
            Some(vec!["fs_read".to_string(), "fs_grep".to_string()])
        );
        assert_eq!(definition.model.as_deref(), Some("fast"));
        assert_eq!(
            definition.memory_blocks,
            Some(vec!["human".to_string(), "persona".to_string()])
        );
        assert_eq!(definition.skills, vec!["security-review".to_string()]);
        assert_eq!(definition.system_prompt, "You are a reviewer.");
    }

    #[test]
    fn a_read_only_tool_list_makes_the_subagent_read_only() {
        let content = "---\nname: reader\ndescription: d\ntools: fs_read, fs_grep\n---\nbody";
        let definition =
            parse_definition("reader.md", content, SubagentSource::Project).expect("parses");
        assert!(definition.read_only);
    }

    #[test]
    fn a_definition_without_a_name_is_refused() {
        let content = "---\ndescription: d\n---\nbody";
        let error = parse_definition("reader.md", content, SubagentSource::Project)
            .expect_err("the definition is refused");
        assert!(error.to_string().contains("must name itself"));
    }

    #[test]
    fn an_unknown_header_key_is_refused() {
        let content = "---\nname: reader\ncolour: blue\n---\nbody";
        let error = parse_definition("reader.md", content, SubagentSource::Project)
            .expect_err("the definition is refused");
        assert!(error
            .to_string()
            .contains("unknown subagent header key `colour`"));
    }

    #[test]
    fn a_project_subagent_overrides_a_built_in() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let agents = directory.path().join(PROJECT_AGENT_DIR);
        std::fs::create_dir_all(&agents).expect("the directory is created");
        std::fs::write(
            agents.join("recall.md"),
            "---\nname: recall\ndescription: My own recall\n---\nbody",
        )
        .expect("the file is written");

        let catalogue = discover(Some(directory.path()), None);
        let recall = catalogue.get("recall").expect("recall is defined");
        assert_eq!(recall.source, SubagentSource::Project);
        assert_eq!(recall.description, "My own recall");
    }

    #[test]
    fn the_catalogue_renders_a_short_prompt_fragment() {
        let catalogue = SubagentCatalogue {
            definitions: built_in_definitions()
                .into_iter()
                .map(|definition| (definition.name.clone(), definition))
                .collect(),
            errors: Vec::new(),
        };
        let rendered = catalogue.render();
        assert!(rendered.contains("**recall** (read-only)"));
        assert!(rendered.contains("**general-purpose** (read/write)"));
    }
}
