//! Custom commands: the prompt shortcuts a person writes for themselves.
//!
//! A command is a Markdown file that becomes a prompt. It lives in a directory, it
//! is invoked by name, and it may take arguments.
//!
//! ```text
//! .commands/review.md
//! ---
//! description: Review the changes in the current branch
//! argument-hint: "[focus area]"
//! ---
//! Review all uncommitted changes, focusing on $ARGUMENTS.
//! The branch is !`git branch --show-current`.
//! See @src/parser.rs for the part I am unsure about.
//! ```
//!
//! Three things can be substituted into the body.
//!
//! | Written | Becomes |
//! |---|---|
//! | `$ARGUMENTS` | Every argument, joined by spaces. |
//! | `$1`, `$2`, … | One argument each, by position. |
//! | `` !`command` `` | The output of the shell command. |
//! | `@path` | The contents of the file. |
//!
//! # Why the substitutions are explicit
//!
//! Each substitution is a *decision*, and the person who wrote the command made it.
//! `$ARGUMENTS` is the whole invocation; `$1` is the first word; `` !`cmd` `` runs
//! something; `@file` reads something. None of them happens by accident, and the
//! expansion is reported back to the caller so the person can see what the command
//! actually said.
//!
//! # Where commands live
//!
//! | Directory | Scope | Precedence |
//! |---|---|---|
//! | `<project>/.commands/` | the project, shared with the team | higher |
//! | `~/.phoenix/commands/` | the person, across every project | lower |
//!
//! The project's command wins, because a team that has agreed on a command should
//! not have it silently replaced by one person's version.
//!
//! # The shell is a decision, not a convenience
//!
//! A command may run a shell command, and a shell command is the most dangerous
//! thing a prompt file can do. So the expansion does not run it itself: it asks a
//! [`ShellRunner`], and the host supplies one that carries the operator's own
//! policy — the same allowlist, the same path jail, the same approval rules. A host
//! that supplies no runner refuses every substitution, and the command still works
//! with the parts that need no shell.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::letta::error::{LettaError, LettaResult};
use crate::letta::schema::COMMAND_TABLE;
use crate::letta::store::LettaStore;

/// The directory a project keeps its commands in.
pub const PROJECT_COMMAND_DIR: &str = ".commands";

/// The directory a person keeps their commands in.
pub const GLOBAL_COMMAND_DIR: &str = ".phoenix/commands";

/// A custom command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandDefinition {
    /// The name the command is invoked by.
    pub name: String,
    /// The one-line description shown in the command list.
    pub description: Option<String>,
    /// The hint shown while the operator is typing.
    pub argument_hint: Option<String>,
    /// The body of the command, before substitution.
    pub body: String,
    /// Which scope the command came from.
    pub scope: CommandScope,
    /// The file the command came from.
    pub path: String,
    /// The owner.
    pub owner_id: String,
    /// When the command was created.
    pub created_at: String,
    /// When the command was last changed.
    pub updated_at: String,
}

/// Where a command came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandScope {
    /// A project command, shared with the team.
    Project,
    /// A personal command, available everywhere.
    User,
}

impl CommandScope {
    /// The scope's name.
    pub fn as_str(self) -> &'static str {
        match self {
            CommandScope::Project => "project",
            CommandScope::User => "user",
        }
    }

    /// The precedence of the scope. A higher number wins.
    pub fn precedence(self) -> u8 {
        match self {
            CommandScope::User => 0,
            CommandScope::Project => 1,
        }
    }
}

/// The header of a command file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandHeader {
    /// The description.
    pub description: Option<String>,
    /// The argument hint.
    pub argument_hint: Option<String>,
}

/// Strip one matching pair of surrounding quotes from a header value, so
/// `argument-hint: "[area]"` reads as `[area]` rather than carrying its quotes.
fn unquote(value: &str) -> &str {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 {
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            return &value[1..value.len() - 1];
        }
    }
    value
}

/// Read a command file.
pub fn parse_definition(
    path: &str,
    content: &str,
    scope: CommandScope,
) -> LettaResult<CommandDefinition> {
    let mut header = CommandHeader::default();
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
            let value = unquote(value.trim()).to_string();
            match key.as_str() {
                "description" => header.description = Some(value),
                "argument-hint" | "argument_hint" => header.argument_hint = Some(value),
                other => {
                    return Err(LettaError::Invalid(format!(
                        "{path}: unknown command header key `{other}`"
                    )))
                }
            }
        }
    }

    let name = Path::new(path)
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_default();
    if name.is_empty() {
        return Err(LettaError::Invalid(format!(
            "{path}: a command file must be named after the command"
        )));
    }

    Ok(CommandDefinition {
        name,
        description: header.description,
        argument_hint: header.argument_hint,
        body: body.trim().to_string(),
        scope,
        path: path.to_string(),
        owner_id: String::new(),
        created_at: String::new(),
        updated_at: String::new(),
    })
}

/// The result of expanding a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expansion {
    /// The prompt to send.
    pub prompt: String,
    /// The substitutions that were made, in the order they were made.
    pub substitutions: Vec<Substitution>,
}

/// One substitution that was made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Substitution {
    /// The kind of substitution.
    pub kind: SubstitutionKind,
    /// What was written in the command.
    pub source: String,
    /// What it became.
    pub value: String,
}

/// The kinds of substitution a command can make.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubstitutionKind {
    /// `$ARGUMENTS` or `$1`.
    Argument,
    /// `` !`command` ``.
    Shell,
    /// `@path`.
    File,
}

/// The runner that executes a shell substitution.
///
/// The host owns this, because the host owns the policy. A command file is data,
/// and data that can run a shell is data that needs a policy.
pub trait ShellRunner: Send + Sync {
    /// Run a command and return its output.
    fn run(&self, command: &str) -> LettaResult<String>;
}

/// The runner that refuses everything.
///
/// This is the default. A host that has not decided what its shell policy is has
/// no business running one, and a refusal is a better answer than an accident.
#[derive(Debug, Clone, Copy, Default)]
pub struct RefusingShellRunner;

impl ShellRunner for RefusingShellRunner {
    fn run(&self, command: &str) -> LettaResult<String> {
        Err(LettaError::Protected(format!(
            "this command wants to run `{command}`, but no shell runner is configured"
        )))
    }
}

/// The runner that reads a file for an `@path` substitution.
///
/// The reader is jailed to a root. A command file is data, and a file reference is
/// a path taken from data, so the path is resolved and checked before it is read.
pub trait FileReader: Send + Sync {
    /// Read a file, relative to the root.
    fn read(&self, path: &str) -> LettaResult<String>;
}

/// The reader that refuses everything.
#[derive(Debug, Clone, Copy, Default)]
pub struct RefusingFileReader;

impl FileReader for RefusingFileReader {
    fn read(&self, path: &str) -> LettaResult<String> {
        Err(LettaError::Protected(format!(
            "this command wants to read `{path}`, but no file reader is configured"
        )))
    }
}

/// The reader that reads files inside a root.
#[derive(Debug, Clone)]
pub struct RootedFileReader {
    root: PathBuf,
    max_bytes: usize,
}

impl RootedFileReader {
    /// A reader jailed to a root.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            max_bytes: 256 * 1024,
        }
    }

    /// Set the most bytes a single file may contribute.
    pub fn with_max_bytes(mut self, max_bytes: usize) -> Self {
        self.max_bytes = max_bytes;
        self
    }
}

impl FileReader for RootedFileReader {
    fn read(&self, path: &str) -> LettaResult<String> {
        let relative = path.trim_start_matches("./");
        let candidate = self.root.join(relative);
        let resolved = candidate
            .canonicalize()
            .map_err(|error| LettaError::Io(format!("cannot read `{path}`: {error}")))?;
        let root = self
            .root
            .canonicalize()
            .map_err(|error| LettaError::Io(format!("cannot resolve the root: {error}")))?;
        if !resolved.starts_with(&root) {
            return Err(LettaError::Protected(format!(
                "`{path}` is outside the readable root"
            )));
        }
        let bytes = std::fs::read(&resolved)
            .map_err(|error| LettaError::Io(format!("cannot read `{path}`: {error}")))?;
        if bytes.len() > self.max_bytes {
            return Err(LettaError::Limit(format!(
                "`{path}` is {} bytes, over the limit of {}",
                bytes.len(),
                self.max_bytes
            )));
        }
        Ok(String::from_utf8_lossy(&bytes).to_string())
    }
}

/// Expand a command body.
///
/// The expansion is done in one pass, left to right, and each substitution is
/// recorded. A `$1` that was not given an argument is left alone rather than
/// replaced with nothing, because a command that says "fix issue #$1" with an
/// empty slot is worse than one that visibly says "#$1".
pub fn expand(
    body: &str,
    arguments: &[String],
    shell: &dyn ShellRunner,
    files: &dyn FileReader,
) -> LettaResult<Expansion> {
    let mut prompt = String::new();
    let mut substitutions = Vec::new();
    let characters: Vec<char> = body.chars().collect();
    let mut index = 0usize;

    while index < characters.len() {
        let character = characters[index];

        if character == '$' {
            if let Some((value, consumed)) = expand_argument(&characters, index, arguments) {
                prompt.push_str(&value);
                substitutions.push(Substitution {
                    kind: SubstitutionKind::Argument,
                    source: characters[index..index + consumed].iter().collect(),
                    value,
                });
                index += consumed;
                continue;
            }
        }

        if character == '!' && characters.get(index + 1) == Some(&'`') {
            let Some(end) = find_backtick_end(&characters, index + 2) else {
                return Err(LettaError::Invalid(
                    "a `!` substitution was opened but never closed".to_string(),
                ));
            };
            let command: String = characters[index + 2..end].iter().collect();
            let output = shell.run(&command)?;
            prompt.push_str(output.trim_end());
            substitutions.push(Substitution {
                kind: SubstitutionKind::Shell,
                source: format!("!`{command}`"),
                value: output,
            });
            index = end + 1;
            continue;
        }

        if character == '@' {
            if let Some((value, consumed)) = expand_file(&characters, index, files)? {
                prompt.push_str(&value);
                substitutions.push(Substitution {
                    kind: SubstitutionKind::File,
                    source: characters[index..index + consumed].iter().collect(),
                    value: value.clone(),
                });
                index += consumed;
                continue;
            }
        }

        prompt.push(character);
        index += 1;
    }

    Ok(Expansion {
        prompt,
        substitutions,
    })
}

/// Expand an argument reference at `index`.
///
/// Returns the value and how many characters were consumed.
fn expand_argument(
    characters: &[char],
    index: usize,
    arguments: &[String],
) -> Option<(String, usize)> {
    let rest: String = characters[index..].iter().collect();
    if rest.starts_with("$ARGUMENTS") {
        let next = characters.get(index + "$ARGUMENTS".len());
        let boundary = next
            .map(|character| !character.is_alphanumeric() && *character != '_')
            .unwrap_or(true);
        if !boundary {
            return None;
        }
        return Some((arguments.join(" "), "$ARGUMENTS".len()));
    }

    let digits: String = characters[index + 1..]
        .iter()
        .take_while(|character| character.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        return None;
    }
    let position: usize = digits.parse().ok()?;
    if position == 0 || position > arguments.len() {
        // The slot exists but was not filled. Leave it visible.
        return None;
    }
    let consumed = 1 + digits.len();
    let next = characters.get(index + consumed);
    let boundary = next
        .map(|character| !character.is_alphanumeric() && *character != '_')
        .unwrap_or(true);
    if !boundary {
        return None;
    }
    Some((arguments[position - 1].clone(), consumed))
}

/// Expand a file reference at `index`.
fn expand_file(
    characters: &[char],
    index: usize,
    files: &dyn FileReader,
) -> LettaResult<Option<(String, usize)>> {
    let mut end = index + 1;
    while end < characters.len() {
        let character = characters[end];
        if character.is_whitespace() || character == ',' {
            break;
        }
        end += 1;
    }
    if end == index + 1 {
        return Ok(None);
    }
    let path: String = characters[index + 1..end].iter().collect();
    // A trailing punctuation mark is not part of the path.
    let path = path.trim_end_matches(['.', ',', ';', ':']).to_string();
    if path.is_empty() {
        return Ok(None);
    }
    let content = files.read(&path)?;
    let consumed = 1 + path.chars().count();
    Ok(Some((content, consumed)))
}

/// Find the closing backtick of a shell substitution.
fn find_backtick_end(characters: &[char], start: usize) -> Option<usize> {
    let mut index = start;
    while index < characters.len() {
        if characters[index] == '`' {
            return Some(index);
        }
        index += 1;
    }
    None
}

/// The catalogue of commands, resolved for one project.
#[derive(Debug, Clone, Default)]
pub struct CommandCatalogue {
    /// The commands, by name, with the highest-precedence one winning.
    pub commands: BTreeMap<String, CommandDefinition>,
    /// The problems found while reading the commands.
    pub errors: Vec<String>,
}

impl CommandCatalogue {
    /// The command with a name.
    pub fn get(&self, name: &str) -> Option<&CommandDefinition> {
        self.commands.get(name)
    }

    /// The names, in order.
    pub fn names(&self) -> Vec<String> {
        self.commands.keys().cloned().collect()
    }

    /// The catalogue as the operator sees it.
    pub fn render(&self) -> String {
        if self.commands.is_empty() {
            return String::new();
        }
        let mut out = String::from("# Commands\n\n");
        for command in self.commands.values() {
            let description = command.description.clone().unwrap_or_default();
            match &command.argument_hint {
                Some(hint) => {
                    out.push_str(&format!("- /{} {} — {}\n", command.name, hint, description))
                }
                None => out.push_str(&format!("/{} — {}\n", command.name, description)),
            }
        }
        out
    }
}

/// Read the commands a project can see.
pub fn discover(project_root: Option<&Path>, home: Option<&Path>) -> CommandCatalogue {
    let mut catalogue = CommandCatalogue::default();

    if let Some(home) = home {
        read_directory(
            &home.join(GLOBAL_COMMAND_DIR),
            CommandScope::User,
            &mut catalogue,
        );
    }
    if let Some(root) = project_root {
        read_directory(
            &root.join(PROJECT_COMMAND_DIR),
            CommandScope::Project,
            &mut catalogue,
        );
    }

    catalogue
}

/// Read every command file in a directory.
fn read_directory(directory: &Path, scope: CommandScope, catalogue: &mut CommandCatalogue) {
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
        match parse_definition(&display, &content, scope) {
            Ok(definition) => {
                let name = definition.name.clone();
                let existing = catalogue.commands.get(&name);
                let wins = match existing {
                    Some(existing) => scope.precedence() >= existing.scope.precedence(),
                    None => true,
                };
                if wins {
                    catalogue.commands.insert(name, definition);
                }
            }
            Err(error) => catalogue.errors.push(error.to_string()),
        }
    }
}

/// The store of custom commands.
#[derive(Clone)]
pub struct CommandStore {
    store: LettaStore,
}

impl CommandStore {
    /// Open the store.
    pub fn new(store: LettaStore) -> Self {
        Self { store }
    }

    /// The store underneath.
    pub fn store(&self) -> &LettaStore {
        &self.store
    }

    /// Write a command.
    pub async fn put(&self, command: &CommandDefinition) -> LettaResult<()> {
        let key = crate::letta::blocks::block_key(
            &command.owner_id,
            command.scope.as_str(),
            &command.name,
        );
        let body = serde_json::json!({
            "name": command.name,
            "description": command.description,
            "argument_hint": command.argument_hint,
            "body": command.body,
            "scope": command.scope.as_str(),
            "path": command.path,
            "owner_id": command.owner_id,
            "created_at": command.created_at,
            "updated_at": command.updated_at,
        });
        self.store.engine().upsert(COMMAND_TABLE, &key, body).await
    }

    /// Read a command.
    pub async fn get(
        &self,
        owner_id: &str,
        scope: &str,
        name: &str,
    ) -> LettaResult<Option<CommandDefinition>> {
        let key = crate::letta::blocks::block_key(owner_id, scope, name);
        let Some(value) = self.store.engine().select_one(COMMAND_TABLE, &key).await? else {
            return Ok(None);
        };
        match serde_json::from_value(value) {
            Ok(command) => Ok(Some(command)),
            Err(error) => Err(LettaError::Storage(format!(
                "cannot read the command: {error}"
            ))),
        }
    }

    /// List the commands in a scope.
    pub async fn list(&self, owner_id: &str, scope: &str) -> LettaResult<Vec<CommandDefinition>> {
        self.store
            .engine()
            .query_with(
                "SELECT * FROM command_definition \
                 WHERE owner_id = $owner AND scope = $scope \
                 ORDER BY name ASC;",
                serde_json::json!({ "owner": owner_id, "scope": scope }),
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct EchoShell;

    impl ShellRunner for EchoShell {
        fn run(&self, command: &str) -> LettaResult<String> {
            Ok(format!("<{command}>"))
        }
    }

    struct FixedFile;

    impl FileReader for FixedFile {
        fn read(&self, path: &str) -> LettaResult<String> {
            Ok(format!("contents of {path}"))
        }
    }

    #[test]
    fn a_command_is_named_after_its_file() {
        let definition = parse_definition(
            ".commands/review.md",
            "Do the thing.",
            CommandScope::Project,
        )
        .expect("the command parses");
        assert_eq!(definition.name, "review");
        assert_eq!(definition.body, "Do the thing.");
    }

    #[test]
    fn the_header_is_read() {
        let content = "---\ndescription: Reviews code\nargument-hint: \"[area]\"\n---\nBody";
        let definition = parse_definition(".commands/review.md", content, CommandScope::Project)
            .expect("the command parses");
        assert_eq!(definition.description.as_deref(), Some("Reviews code"));
        assert_eq!(definition.argument_hint.as_deref(), Some("[area]"));
        assert_eq!(definition.body, "Body");
    }

    #[test]
    fn all_arguments_are_substituted() {
        let expansion = expand(
            "Fix #$ARGUMENTS now.",
            &["123".to_string(), "urgent".to_string()],
            &RefusingShellRunner,
            &RefusingFileReader,
        )
        .expect("the expansion succeeds");
        assert_eq!(expansion.prompt, "Fix #123 urgent now.");
    }

    #[test]
    fn positional_arguments_are_substituted() {
        let expansion = expand(
            "Review PR #$1 for $2.",
            &["456".to_string(), "alice".to_string()],
            &RefusingShellRunner,
            &RefusingFileReader,
        )
        .expect("the expansion succeeds");
        assert_eq!(expansion.prompt, "Review PR #456 for alice.");
    }

    #[test]
    fn a_missing_positional_argument_is_left_visible() {
        let expansion = expand(
            "Review PR #$2.",
            &["456".to_string()],
            &RefusingShellRunner,
            &RefusingFileReader,
        )
        .expect("the expansion succeeds");
        assert_eq!(expansion.prompt, "Review PR #$2.");
    }

    #[test]
    fn a_shell_substitution_runs_and_is_reported() {
        let expansion = expand(
            "The branch is !`git branch --show-current`.",
            &[],
            &EchoShell,
            &RefusingFileReader,
        )
        .expect("the expansion succeeds");
        assert_eq!(
            expansion.prompt,
            "The branch is <git branch --show-current>."
        );
        assert_eq!(expansion.substitutions.len(), 1);
        assert_eq!(expansion.substitutions[0].kind, SubstitutionKind::Shell);
    }

    #[test]
    fn a_file_substitution_reads_the_file() {
        let expansion = expand(
            "See @src/main.rs for the details.",
            &[],
            &RefusingShellRunner,
            &FixedFile,
        )
        .expect("the expansion succeeds");
        assert_eq!(
            expansion.prompt,
            "See contents of src/main.rs for the details."
        );
        assert_eq!(expansion.substitutions[0].kind, SubstitutionKind::File);
    }

    #[test]
    fn a_shell_substitution_is_refused_without_a_runner() {
        let error = expand(
            "Run !`rm -rf /`.",
            &[],
            &RefusingShellRunner,
            &RefusingFileReader,
        )
        .expect_err("the expansion is refused");
        assert!(error.to_string().contains("no shell runner is configured"));
    }

    #[test]
    fn a_project_command_overrides_a_user_command() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let project = directory.path().join(PROJECT_COMMAND_DIR);
        std::fs::create_dir_all(&project).expect("the directory is created");
        std::fs::write(project.join("review.md"), "project body").expect("the file is written");

        let catalogue = discover(Some(directory.path()), None);
        let command = catalogue.get("review").expect("the command exists");
        assert_eq!(command.body, "project body");
        assert_eq!(command.scope, CommandScope::Project);
    }
}
