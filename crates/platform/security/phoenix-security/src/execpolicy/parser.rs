//! Parser for the execpolicy `.rules` language.
//!
//! Codex evaluates `.rules` files as Starlark with three policy builtins. Phoenix deliberately
//! avoids a Starlark dependency: this module accepts the documented call subset — `prefix_rule`,
//! `network_rule` and `host_executable` calls with string and list arguments, comments and `;`
//! separators — and rejects everything else with a located error. The divergences (no
//! assignments, no expressions, no f-strings) are recorded in `docs/CODEX_PARITY_PROGRAM.md`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::execpolicy::decision::Decision;
use crate::execpolicy::error::{Error, ErrorLocation, Result, TextPosition};
use crate::execpolicy::policy::{MatchOptions, Policy};
use crate::execpolicy::reasons::render_command;
use crate::execpolicy::rule::{
    executable_lookup_key, executable_path_lookup_key, normalize_network_rule_host, NetworkRule,
    NetworkRuleProtocol, PatternToken, PrefixPattern, PrefixRule, RuleRef,
};

/// Builds one [`Policy`] from one or more parsed `.rules` files.
pub struct PolicyParser {
    builder: PolicyBuilder,
}

impl Default for PolicyParser {
    fn default() -> Self {
        Self::new()
    }
}

impl PolicyParser {
    pub fn new() -> Self {
        Self {
            builder: PolicyBuilder::default(),
        }
    }

    /// Parse one policy file. Parser errors are tagged with `policy_identifier` and the line and
    /// column they were found at.
    pub fn parse(&mut self, policy_identifier: &str, policy_file_contents: &str) -> Result<()> {
        let tokens = Lexer::new(policy_identifier, policy_file_contents).tokenize()?;
        Parser {
            path: policy_identifier,
            tokens,
            pos: 0,
        }
        .parse_file(&mut self.builder)?;
        self.builder.validate_pending()
    }

    pub fn build(self) -> Policy {
        self.builder.build()
    }
}

/// Read and parse the given policy files into one merged policy.
pub fn load_policy_files(policy_paths: &[PathBuf]) -> Result<Policy> {
    let mut parser = PolicyParser::new();
    for path in policy_paths {
        let contents = std::fs::read_to_string(path).map_err(|error| {
            Error::new(format!(
                "failed to read policy at {}: {error}",
                path.display()
            ))
        })?;
        let identifier = path.to_string_lossy().to_string();
        parser.parse(&identifier, &contents).map_err(|error| {
            if error.location().is_some() {
                error
            } else {
                Error::new(format!(
                    "failed to parse policy at {}: {error}",
                    path.display()
                ))
            }
        })?;
    }
    Ok(parser.build())
}

#[derive(Default)]
struct PolicyBuilder {
    rules_by_program: HashMap<String, Vec<RuleRef>>,
    network_rules: Vec<NetworkRule>,
    host_executables_by_name: HashMap<String, Arc<[PathBuf]>>,
    pending: Vec<PendingValidation>,
    validated_until: usize,
}

impl PolicyBuilder {
    fn apply_call(&mut self, name: &str, args: Vec<Arg>, location: ErrorLocation) -> Result<()> {
        let result = (|| {
            let mut args = CallArgs::new(args)?;
            match name {
                "prefix_rule" => self.prefix_rule(&mut args, &location),
                "network_rule" => self.network_rule(&mut args),
                "host_executable" => self.host_executable(&mut args),
                other => Err(Error::new(format!("unknown policy function `{other}`"))),
            }
        })();
        result.map_err(|error| error.or_location(location))
    }

    fn prefix_rule(&mut self, args: &mut CallArgs, location: &ErrorLocation) -> Result<()> {
        let pattern = expect_list(args.require("pattern", 0)?, "pattern")?;
        let decision_value = args.optional("decision", 1)?;
        let match_value = args.optional("match", 2)?;
        let not_match_value = args.optional("not_match", 3)?;
        let justification_value = args.optional("justification", 4)?;
        args.ensure_exhausted(&["pattern", "decision", "match", "not_match", "justification"])?;

        let decision = match decision_value {
            Some(value) => Decision::parse(&expect_string(value, "decision")?)?,
            None => Decision::Allow,
        };
        let justification = match justification_value {
            Some(value) => {
                let raw = expect_string(value, "justification")?;
                if raw.trim().is_empty() {
                    return Err(Error::invalid_rule("justification cannot be empty"));
                }
                Some(raw)
            }
            None => None,
        };
        let pattern_tokens = parse_pattern(pattern)?;
        let matches = match match_value {
            Some(value) => parse_examples(expect_list(value, "match")?)?,
            None => Vec::new(),
        };
        let not_matches = match not_match_value {
            Some(value) => parse_examples(expect_list(value, "not_match")?)?,
            None => Vec::new(),
        };

        let (first_token, remaining_tokens) = pattern_tokens
            .split_first()
            .ok_or_else(|| Error::invalid_pattern("pattern cannot be empty"))?;
        let rest: Arc<[PatternToken]> = remaining_tokens.to_vec().into();
        let rules: Vec<RuleRef> = first_token
            .alternatives()
            .iter()
            .map(|head| {
                Arc::new(PrefixRule {
                    pattern: PrefixPattern {
                        first: Arc::from(head.as_str()),
                        rest: rest.clone(),
                    },
                    decision,
                    justification: justification.clone(),
                }) as RuleRef
            })
            .collect();

        self.pending.push(PendingValidation {
            rules: rules.clone(),
            matches,
            not_matches,
            location: location.clone(),
        });
        for rule in rules {
            self.rules_by_program
                .entry(rule.program().to_string())
                .or_default()
                .push(rule);
        }
        Ok(())
    }

    fn network_rule(&mut self, args: &mut CallArgs) -> Result<()> {
        let host = expect_string(args.require("host", 0)?, "host")?;
        let protocol = expect_string(args.require("protocol", 1)?, "protocol")?;
        let decision = expect_string(args.require("decision", 2)?, "decision")?;
        let justification_value = args.optional("justification", 3)?;
        args.ensure_exhausted(&["host", "protocol", "decision", "justification"])?;

        let justification = match justification_value {
            Some(value) => {
                let raw = expect_string(value, "justification")?;
                if raw.trim().is_empty() {
                    return Err(Error::invalid_rule("justification cannot be empty"));
                }
                Some(raw)
            }
            None => None,
        };
        let protocol = NetworkRuleProtocol::parse(&protocol)?;
        let decision = match decision.as_str() {
            "deny" => Decision::Forbidden,
            other => Decision::parse(other)?,
        };
        self.network_rules.push(NetworkRule {
            host: normalize_network_rule_host(&host)?,
            protocol,
            decision,
            justification,
        });
        Ok(())
    }

    fn host_executable(&mut self, args: &mut CallArgs) -> Result<()> {
        let name = expect_string(args.require("name", 0)?, "name")?;
        let paths = expect_list(args.require("paths", 1)?, "paths")?;
        args.ensure_exhausted(&["name", "paths"])?;
        validate_host_executable_name(&name)?;

        let mut parsed_paths: Vec<PathBuf> = Vec::new();
        for value in paths {
            let raw = match value {
                Value::Str(raw) => raw,
                other => {
                    return Err(Error::invalid_rule(format!(
                        "host_executable paths must be strings (got {})",
                        other.type_name()
                    )))
                }
            };
            let path = PathBuf::from(&raw);
            if !path.is_absolute() {
                return Err(Error::invalid_rule(format!(
                    "host_executable paths must be absolute (got {raw})"
                )));
            }
            let basename_matches = executable_path_lookup_key(&path)
                .map(|path_name| path_name == executable_lookup_key(&name))
                .unwrap_or(false);
            if !basename_matches {
                return Err(Error::invalid_rule(format!(
                    "host_executable path `{raw}` must have basename `{name}`"
                )));
            }
            if !parsed_paths.iter().any(|existing| existing == &path) {
                parsed_paths.push(path);
            }
        }
        self.host_executables_by_name
            .insert(executable_lookup_key(&name), parsed_paths.into());
        Ok(())
    }

    fn validate_pending(&mut self) -> Result<()> {
        while self.validated_until < self.pending.len() {
            let index = self.validated_until;
            let (rules, matches, not_matches, location) = {
                let pending = &self.pending[index];
                (
                    pending.rules.clone(),
                    pending.matches.clone(),
                    pending.not_matches.clone(),
                    pending.location.clone(),
                )
            };
            // Like Codex, examples are validated against the rules declared by their own call
            // (plus the whole file's `host_executable` declarations for basename resolution).
            let mut rules_by_program: HashMap<String, Vec<RuleRef>> = HashMap::new();
            for rule in &rules {
                rules_by_program
                    .entry(rule.program().to_string())
                    .or_default()
                    .push(rule.clone());
            }
            let policy = Policy::from_parts(
                rules_by_program,
                Vec::new(),
                self.host_executables_by_name.clone(),
            );
            validate_not_match_examples(&policy, &not_matches)
                .map_err(|error| error.or_location(location.clone()))?;
            validate_match_examples(&policy, &rules, &matches)
                .map_err(|error| error.or_location(location.clone()))?;
            self.validated_until = index + 1;
        }
        Ok(())
    }

    fn build(self) -> Policy {
        Policy::from_parts(
            self.rules_by_program,
            self.network_rules,
            self.host_executables_by_name,
        )
    }
}

struct PendingValidation {
    rules: Vec<RuleRef>,
    matches: Vec<Vec<String>>,
    not_matches: Vec<Vec<String>>,
    location: ErrorLocation,
}

fn parse_pattern(values: Vec<Value>) -> Result<Vec<PatternToken>> {
    if values.is_empty() {
        return Err(Error::invalid_pattern("pattern cannot be empty"));
    }
    values.into_iter().map(parse_pattern_token).collect()
}

fn parse_pattern_token(value: Value) -> Result<PatternToken> {
    match value {
        Value::Str(raw) => Ok(PatternToken::Single(raw)),
        Value::List(items) => {
            let tokens: Vec<String> = items
                .into_iter()
                .map(|item| match item {
                    Value::Str(raw) => Ok(raw),
                    other => Err(Error::invalid_pattern(format!(
                        "pattern alternative must be a string (got {})",
                        other.type_name()
                    ))),
                })
                .collect::<Result<_>>()?;
            match tokens.as_slice() {
                [] => Err(Error::invalid_pattern(
                    "pattern alternatives cannot be empty",
                )),
                [single] => Ok(PatternToken::Single(single.clone())),
                _ => Ok(PatternToken::Alts(tokens)),
            }
        }
    }
}

fn parse_examples(values: Vec<Value>) -> Result<Vec<Vec<String>>> {
    values.into_iter().map(parse_example).collect()
}

fn parse_example(value: Value) -> Result<Vec<String>> {
    match value {
        Value::Str(raw) => {
            let tokens = shell_split(&raw)
                .ok_or_else(|| Error::invalid_example("example string has invalid shell syntax"))?;
            if tokens.is_empty() {
                Err(Error::invalid_example("example cannot be an empty string"))
            } else {
                Ok(tokens)
            }
        }
        Value::List(items) => {
            let tokens: Vec<String> = items
                .into_iter()
                .map(|item| match item {
                    Value::Str(raw) => Ok(raw),
                    other => Err(Error::invalid_example(format!(
                        "example tokens must be strings (got {})",
                        other.type_name()
                    ))),
                })
                .collect::<Result<_>>()?;
            if tokens.is_empty() {
                Err(Error::invalid_example("example cannot be an empty list"))
            } else {
                Ok(tokens)
            }
        }
    }
}

fn validate_match_examples(
    policy: &Policy,
    rules: &[RuleRef],
    matches: &[Vec<String>],
) -> Result<()> {
    let options = MatchOptions {
        resolve_host_executables: true,
    };
    let mut unmatched_examples = Vec::new();
    for example in matches {
        if !policy
            .matches_for_command_with_options(example, None, &options)
            .is_empty()
        {
            continue;
        }
        unmatched_examples.push(render_command(example));
    }
    if unmatched_examples.is_empty() {
        Ok(())
    } else {
        Err(Error::new(format!(
            "expected every example to match at least one rule. rules: {:?}; unmatched examples: {:?}",
            rules.iter().map(|rule| format!("{rule:?}")).collect::<Vec<_>>(),
            unmatched_examples,
        )))
    }
}

fn validate_not_match_examples(policy: &Policy, not_matches: &[Vec<String>]) -> Result<()> {
    let options = MatchOptions {
        resolve_host_executables: true,
    };
    for example in not_matches {
        if let Some(rule) = policy
            .matches_for_command_with_options(example, None, &options)
            .first()
        {
            return Err(Error::new(format!(
                "expected example to not match rule `{rule:?}`: {}",
                render_command(example)
            )));
        }
    }
    Ok(())
}

fn validate_host_executable_name(name: &str) -> Result<()> {
    if name.is_empty() {
        return Err(Error::invalid_rule("host_executable name cannot be empty"));
    }
    let path = Path::new(name);
    if path.components().count() != 1
        || path.file_name().and_then(|value| value.to_str()) != Some(name)
    {
        return Err(Error::invalid_rule(format!(
            "host_executable name must be a bare executable name (got {name})"
        )));
    }
    Ok(())
}

/// Split an example string into tokens the way a POSIX shell would, honoring single quotes,
/// double quotes and backslash escapes. Returns `None` for unterminated quotes or a trailing
/// backslash.
fn shell_split(raw: &str) -> Option<Vec<String>> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut has_current = false;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                has_current = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => current.push(c),
                        None => return None,
                    }
                }
            }
            '"' => {
                has_current = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => {
                            let escaped = chars.next()?;
                            match escaped {
                                '"' | '\\' | '$' | '`' => current.push(escaped),
                                '\n' => {}
                                other => {
                                    current.push('\\');
                                    current.push(other);
                                }
                            }
                        }
                        Some(c) => current.push(c),
                        None => return None,
                    }
                }
            }
            '\\' => {
                has_current = true;
                current.push(chars.next()?);
            }
            c if c.is_whitespace() => {
                if has_current {
                    tokens.push(std::mem::take(&mut current));
                    has_current = false;
                }
            }
            c => {
                has_current = true;
                current.push(c);
            }
        }
    }
    if has_current {
        tokens.push(current);
    }
    Some(tokens)
}

/// A parsed argument value; the language has strings and lists of values.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Str(String),
    List(Vec<Value>),
}

impl Value {
    fn type_name(&self) -> &'static str {
        match self {
            Self::Str(_) => "string",
            Self::List(_) => "list",
        }
    }
}

fn expect_string(value: Value, name: &str) -> Result<String> {
    match value {
        Value::Str(raw) => Ok(raw),
        other => Err(Error::new(format!(
            "expected a string for `{name}` (got {})",
            other.type_name()
        ))),
    }
}

fn expect_list(value: Value, name: &str) -> Result<Vec<Value>> {
    match value {
        Value::List(items) => Ok(items),
        other => Err(Error::new(format!(
            "expected a list for `{name}` (got {})",
            other.type_name()
        ))),
    }
}

enum Arg {
    Positional(Value),
    Keyword(String, Value),
}

struct CallArgs {
    positional: Vec<Value>,
    keyword: Vec<(String, Value)>,
}

impl CallArgs {
    fn new(args: Vec<Arg>) -> Result<Self> {
        let mut positional = Vec::new();
        let mut keyword: Vec<(String, Value)> = Vec::new();
        for arg in args {
            match arg {
                Arg::Positional(value) => {
                    if !keyword.is_empty() {
                        return Err(Error::new("positional argument after keyword argument"));
                    }
                    positional.push(value);
                }
                Arg::Keyword(name, value) => {
                    if keyword.iter().any(|(existing, _)| existing == &name) {
                        return Err(Error::new(format!("duplicate argument `{name}`")));
                    }
                    keyword.push((name, value));
                }
            }
        }
        Ok(Self {
            positional,
            keyword,
        })
    }

    fn take(&mut self, name: &str, index: usize) -> Result<Option<Value>> {
        let keyword_index = self
            .keyword
            .iter()
            .position(|(existing, _)| existing == name);
        let has_positional = self.positional.len() > index;
        if keyword_index.is_some() && has_positional {
            return Err(Error::new(format!("argument `{name}` was provided twice")));
        }
        if let Some(keyword_index) = keyword_index {
            return Ok(Some(self.keyword.remove(keyword_index).1));
        }
        if has_positional {
            return Ok(Some(self.positional[index].clone()));
        }
        Ok(None)
    }

    fn require(&mut self, name: &str, index: usize) -> Result<Value> {
        self.take(name, index)?
            .ok_or_else(|| Error::new(format!("missing required argument `{name}`")))
    }

    fn optional(&mut self, name: &str, index: usize) -> Result<Option<Value>> {
        self.take(name, index)
    }

    fn ensure_exhausted(&self, allowed: &[&str]) -> Result<()> {
        for (name, _) in &self.keyword {
            if !allowed.contains(&name.as_str()) {
                return Err(Error::new(format!("unknown argument `{name}`")));
            }
        }
        if self.positional.len() > allowed.len() {
            return Err(Error::new(format!(
                "too many positional arguments (expected at most {})",
                allowed.len()
            )));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
enum TokenKind {
    Ident(String),
    Str(String),
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Eq,
    Newline,
    Semi,
    Eof,
}

impl TokenKind {
    fn describe(&self) -> String {
        match self {
            Self::Ident(name) => format!("`{name}`"),
            Self::Str(_) => "a string".into(),
            Self::LParen => "`(`".into(),
            Self::RParen => "`)`".into(),
            Self::LBracket => "`[`".into(),
            Self::RBracket => "`]`".into(),
            Self::Comma => "`,`".into(),
            Self::Eq => "`=`".into(),
            Self::Newline => "end of line".into(),
            Self::Semi => "`;`".into(),
            Self::Eof => "end of file".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Token {
    kind: TokenKind,
    line: usize,
    column: usize,
}

struct Lexer<'a> {
    path: &'a str,
    chars: Vec<char>,
    pos: usize,
    line: usize,
    column: usize,
}

impl<'a> Lexer<'a> {
    fn new(path: &'a str, input: &str) -> Self {
        Self {
            path,
            chars: input.chars().collect(),
            pos: 0,
            line: 1,
            column: 1,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.chars.get(self.pos).copied()?;
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        Some(c)
    }

    fn located(&self, message: impl Into<String>) -> Error {
        Error::new(message).or_location(ErrorLocation {
            path: self.path.to_string(),
            position: TextPosition {
                line: self.line,
                column: self.column,
            },
        })
    }

    fn tokenize(mut self) -> Result<Vec<Token>> {
        let mut tokens = Vec::new();
        loop {
            // Whitespace and `#` comments never produce tokens.
            while let Some(c) = self.peek() {
                if c == ' ' || c == '\t' || c == '\r' {
                    self.bump();
                } else if c == '#' {
                    while let Some(c) = self.peek() {
                        if c == '\n' {
                            break;
                        }
                        self.bump();
                    }
                } else {
                    break;
                }
            }

            let (line, column) = (self.line, self.column);
            let Some(c) = self.peek() else {
                tokens.push(Token {
                    kind: TokenKind::Eof,
                    line,
                    column,
                });
                break;
            };
            let kind = match c {
                '\n' => {
                    self.bump();
                    TokenKind::Newline
                }
                '(' => {
                    self.bump();
                    TokenKind::LParen
                }
                ')' => {
                    self.bump();
                    TokenKind::RParen
                }
                '[' => {
                    self.bump();
                    TokenKind::LBracket
                }
                ']' => {
                    self.bump();
                    TokenKind::RBracket
                }
                ',' => {
                    self.bump();
                    TokenKind::Comma
                }
                '=' => {
                    self.bump();
                    TokenKind::Eq
                }
                ';' => {
                    self.bump();
                    TokenKind::Semi
                }
                '"' | '\'' => TokenKind::Str(self.lex_string(c)?),
                c if c.is_ascii_alphabetic() || c == '_' => {
                    let mut ident = String::new();
                    while let Some(c) = self.peek() {
                        if c.is_ascii_alphanumeric() || c == '_' {
                            ident.push(c);
                            self.bump();
                        } else {
                            break;
                        }
                    }
                    TokenKind::Ident(ident)
                }
                other => return Err(self.located(format!("unexpected character `{other}`"))),
            };
            tokens.push(Token { kind, line, column });
        }
        Ok(tokens)
    }

    fn lex_string(&mut self, quote: char) -> Result<String> {
        self.bump();
        let mut out = String::new();
        loop {
            match self.bump() {
                None => return Err(self.located("unterminated string literal")),
                Some(c) if c == quote => return Ok(out),
                Some('\\') => match self.bump() {
                    None => return Err(self.located("unterminated string literal")),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('\\') => out.push('\\'),
                    Some('\'') => out.push('\''),
                    Some('"') => out.push('"'),
                    Some(other) => {
                        return Err(self.located(format!("invalid escape sequence `\\{other}`")))
                    }
                },
                Some(c) => out.push(c),
            }
        }
    }
}

struct Parser<'a> {
    path: &'a str,
    tokens: Vec<Token>,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &TokenKind {
        &self.tokens[self.pos].kind
    }

    fn peek_at(&self, offset: usize) -> &TokenKind {
        self.tokens
            .get(self.pos + offset)
            .map(|token| &token.kind)
            .unwrap_or(&TokenKind::Eof)
    }

    fn advance(&mut self) -> Token {
        let token = self.tokens[self.pos].clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        token
    }

    fn location(&self, token: &Token) -> ErrorLocation {
        ErrorLocation {
            path: self.path.to_string(),
            position: TextPosition {
                line: token.line,
                column: token.column,
            },
        }
    }

    fn error(&self, token: &Token, message: impl Into<String>) -> Error {
        Error::new(message).or_location(self.location(token))
    }

    fn parse_file(mut self, builder: &mut PolicyBuilder) -> Result<()> {
        loop {
            while matches!(self.peek(), TokenKind::Newline | TokenKind::Semi) {
                self.advance();
            }
            if matches!(self.peek(), TokenKind::Eof) {
                return Ok(());
            }
            self.parse_call_statement(builder)?;
        }
    }

    fn parse_call_statement(&mut self, builder: &mut PolicyBuilder) -> Result<()> {
        let name_token = self.advance();
        let name = match &name_token.kind {
            TokenKind::Ident(name) => name.clone(),
            other => {
                return Err(self.error(
                    &name_token,
                    format!(
                        "expected a call to prefix_rule, network_rule or host_executable, found {}",
                        other.describe()
                    ),
                ))
            }
        };
        let open = self.advance();
        if !matches!(open.kind, TokenKind::LParen) {
            return Err(self.error(&open, format!("expected `(` after `{name}`")));
        }
        let args = self.parse_arguments()?;
        builder.apply_call(&name, args, self.location(&name_token))
    }

    fn parse_arguments(&mut self) -> Result<Vec<Arg>> {
        let mut args = Vec::new();
        loop {
            while matches!(self.peek(), TokenKind::Newline) {
                self.advance();
            }
            if matches!(self.peek(), TokenKind::RParen) {
                self.advance();
                return Ok(args);
            }
            let keyword = match (self.peek().clone(), self.peek_at(1).clone()) {
                (TokenKind::Ident(name), TokenKind::Eq) => {
                    self.advance();
                    self.advance();
                    Some(name)
                }
                _ => None,
            };
            let value = self.parse_value()?;
            match keyword {
                Some(name) => args.push(Arg::Keyword(name, value)),
                None => args.push(Arg::Positional(value)),
            }
            while matches!(self.peek(), TokenKind::Newline) {
                self.advance();
            }
            match self.peek() {
                TokenKind::Comma => {
                    self.advance();
                }
                TokenKind::RParen => {
                    self.advance();
                    return Ok(args);
                }
                _ => {
                    let token = self.advance();
                    return Err(self.error(
                        &token,
                        format!(
                            "expected `,` or `)` between arguments, found {}",
                            token.kind.describe()
                        ),
                    ));
                }
            }
        }
    }

    fn parse_value(&mut self) -> Result<Value> {
        let token = self.advance();
        match &token.kind {
            TokenKind::Str(raw) => Ok(Value::Str(raw.clone())),
            TokenKind::LBracket => self.parse_list(),
            other => {
                let described = other.describe();
                Err(self.error(
                    &token,
                    format!("expected a string or list, found {described}"),
                ))
            }
        }
    }

    fn parse_list(&mut self) -> Result<Value> {
        let mut items = Vec::new();
        loop {
            while matches!(self.peek(), TokenKind::Newline) {
                self.advance();
            }
            if matches!(self.peek(), TokenKind::RBracket) {
                self.advance();
                return Ok(Value::List(items));
            }
            items.push(self.parse_value()?);
            while matches!(self.peek(), TokenKind::Newline) {
                self.advance();
            }
            match self.peek() {
                TokenKind::Comma => {
                    self.advance();
                }
                TokenKind::RBracket => {
                    self.advance();
                    return Ok(Value::List(items));
                }
                _ => {
                    let token = self.advance();
                    return Err(self.error(
                        &token,
                        format!(
                            "expected `,` or `]` in list, found {}",
                            token.kind.describe()
                        ),
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(tokens: &[&str]) -> Vec<String> {
        tokens.iter().map(|token| token.to_string()).collect()
    }

    fn parse_one(contents: &str) -> Result<Policy> {
        let mut parser = PolicyParser::new();
        parser.parse("test.rules", contents)?;
        Ok(parser.build())
    }

    #[test]
    fn documented_policy_shapes_parse() {
        let host_executable_line = if cfg!(windows) {
            r#"host_executable(name = "git", paths = ["C:\\tools\\git.exe", "D:\\Git\\cmd\\git.exe"])"#
        } else {
            r#"host_executable(name = "git", paths = ["/usr/bin/git", "/opt/homebrew/bin/git"])"#
        };
        let contents = format!(
            r#"
# Allow read-only git commands.
prefix_rule(
    pattern = ["git", "status"],
    decision = "allow",
)
prefix_rule(pattern = ["git", "checkout", "gh-pages"], decision = "forbidden")
prefix_rule(pattern = [["bash", "sh"], "-c"], decision = "prompt", justification = "shells run arbitrary code")
network_rule(host = "api.github.com", protocol = "https", decision = "allow")
{host_executable_line}
"#
        );
        let policy = parse_one(&contents).unwrap();

        let git = policy.rules().get("git").unwrap();
        assert_eq!(git.len(), 2);
        assert_eq!(git[0].decision, Decision::Allow);
        assert_eq!(git[0].justification, None);
        assert_eq!(git[1].decision, Decision::Forbidden);

        // First-token alternatives expand into one rule per alternative.
        let bash = policy.rules().get("bash").unwrap();
        let sh = policy.rules().get("sh").unwrap();
        assert_eq!(bash.len(), 1);
        assert_eq!(sh.len(), 1);
        let matched = bash[0]
            .matches(&tokens(&["bash", "-c", "echo hi"]))
            .unwrap();
        assert_eq!(matched.decision(), Decision::Prompt);
        let matched = sh[0].matches(&tokens(&["sh", "-c", "echo hi"])).unwrap();
        assert_eq!(matched.decision(), Decision::Prompt);
        assert!(sh[0].matches(&tokens(&["sh", "-l"])).is_none());

        assert_eq!(policy.network_rules().len(), 1);
        assert_eq!(policy.network_rules()[0].host, "api.github.com");
        assert_eq!(policy.network_rules()[0].decision, Decision::Allow);
        assert_eq!(policy.host_executables().get("git").unwrap().len(), 2);
    }

    #[test]
    fn decisions_default_to_allow_and_deny_maps_to_forbidden() {
        let policy = parse_one(
            r#"
prefix_rule(pattern = ["ls"])
network_rule(host = "example.com", protocol = "https", decision = "deny")
"#,
        )
        .unwrap();
        let ls = &policy.rules().get("ls").unwrap()[0];
        assert_eq!(ls.decision, Decision::Allow);
        assert_eq!(policy.network_rules()[0].decision, Decision::Forbidden);
    }

    #[test]
    fn match_and_not_match_examples_are_validated_at_parse_time() {
        let policy = parse_one(
            r#"
prefix_rule(
    pattern = ["git", "status"],
    decision = "allow",
    match = ["git status", ["git", "status", "--short"]],
    not_match = ["git log", ["git", "push"]],
)
"#,
        )
        .unwrap();
        assert_eq!(policy.rules().get("git").unwrap().len(), 1);

        let error =
            parse_one("prefix_rule(pattern = [\"git\", \"status\"], match = [\"git log\"])\n")
                .unwrap_err();
        let message = error.to_string();
        assert!(
            message
                .starts_with("test.rules:1:1: expected every example to match at least one rule."),
            "unexpected message: {message}"
        );
        assert!(message.contains("unmatched examples: [\"git log\"]"));

        let error = parse_one(
            "prefix_rule(pattern = [\"git\", \"status\"], not_match = [\"git status\"])\n",
        )
        .unwrap_err();
        let message = error.to_string();
        assert!(
            message
                .starts_with("test.rules:1:1: expected example to not match rule `PrefixRuleMatch"),
            "unexpected message: {message}"
        );
        assert!(message.contains("git status"));
    }

    #[test]
    fn examples_must_be_non_empty() {
        let error = parse_one("prefix_rule(pattern = [\"ls\"], match = [\"   \"])\n").unwrap_err();
        assert!(error
            .message()
            .contains("example cannot be an empty string"));
        let error = parse_one("prefix_rule(pattern = [\"ls\"], not_match = [[]])\n").unwrap_err();
        assert!(error.message().contains("example cannot be an empty list"));
    }

    #[test]
    fn unknown_functions_and_arguments_fail_loudly() {
        let error = parse_one("bogus_rule(pattern = [\"ls\"])\n").unwrap_err();
        assert_eq!(
            error.to_string(),
            "test.rules:1:1: unknown policy function `bogus_rule`"
        );

        let error = parse_one("prefix_rule(patternx = [\"ls\"])\n").unwrap_err();
        assert_eq!(
            error.to_string(),
            "test.rules:1:1: missing required argument `pattern`"
        );

        let error = parse_one("prefix_rule(pattern = [\"ls\"], extra = \"x\")\n").unwrap_err();
        assert_eq!(error.message(), "unknown argument `extra`");

        let error = parse_one(
            "prefix_rule(pattern = [\"ls\"], decision = \"allow\", decision = \"prompt\")\n",
        )
        .unwrap_err();
        assert_eq!(error.message(), "duplicate argument `decision`");

        let error = parse_one("prefix_rule(decision = \"allow\", [\"ls\"])\n").unwrap_err();
        assert_eq!(
            error.message(),
            "positional argument after keyword argument"
        );

        let error = parse_one("prefix_rule([\"ls\"], pattern = [\"ls\"])\n").unwrap_err();
        assert_eq!(error.message(), "argument `pattern` was provided twice");
    }

    #[test]
    fn malformed_patterns_are_rejected() {
        let error = parse_one("prefix_rule(pattern = [])\n").unwrap_err();
        assert_eq!(
            error.message(),
            "invalid pattern element: pattern cannot be empty"
        );

        let error = parse_one("prefix_rule(pattern = [[]])\n").unwrap_err();
        assert_eq!(
            error.message(),
            "invalid pattern element: pattern alternatives cannot be empty"
        );

        let error = parse_one("prefix_rule(pattern = [[\"a\", [\"b\"]]])\n").unwrap_err();
        assert_eq!(
            error.message(),
            "invalid pattern element: pattern alternative must be a string (got list)"
        );

        let error = parse_one("prefix_rule(pattern = \"git\")\n").unwrap_err();
        assert_eq!(
            error.message(),
            "expected a list for `pattern` (got string)"
        );
    }

    #[test]
    fn justifications_must_not_be_blank() {
        let error =
            parse_one("prefix_rule(pattern = [\"ls\"], justification = \"  \")\n").unwrap_err();
        assert_eq!(
            error.message(),
            "invalid rule: justification cannot be empty"
        );
    }

    #[test]
    fn invalid_decisions_and_protocols_report_located_errors() {
        let error =
            parse_one("prefix_rule(pattern = [\"ls\"], decision = \"deny\")\n").unwrap_err();
        assert_eq!(error.to_string(), "test.rules:1:1: invalid decision: deny");

        let error = parse_one(
            "network_rule(host = \"example.com\", protocol = \"ftp\", decision = \"allow\")\n",
        )
        .unwrap_err();
        assert!(error
            .message()
            .contains("network_rule protocol must be one of"));
    }

    #[test]
    fn host_executables_require_absolute_matching_basenames() {
        let error =
            parse_one("host_executable(name = \"git\", paths = [\"bin/git\"])\n").unwrap_err();
        assert!(error
            .message()
            .contains("host_executable paths must be absolute"));

        let wrong_basename = if cfg!(windows) {
            r#"host_executable(name = "git", paths = ["C:\\usr\\bin\\hg.exe"])"#
        } else {
            r#"host_executable(name = "git", paths = ["/usr/bin/hg"])"#
        };
        let error = parse_one(&format!("{wrong_basename}\n")).unwrap_err();
        assert!(error.message().contains("must have basename `git`"));

        let error = parse_one("host_executable(name = \"bin/git\", paths = [])\n").unwrap_err();
        assert!(error
            .message()
            .contains("host_executable name must be a bare executable name"));
    }

    #[test]
    fn structural_errors_carry_positions() {
        let error = parse_one("prefix_rule(pattern = [\"ls\"]\n").unwrap_err();
        assert!(error.to_string().starts_with("test.rules:2:1:"), "{error}");

        let error = parse_one("prefix_rule(pattern = [\"ls\")\n").unwrap_err();
        assert!(
            error.message().contains("expected `,` or `]` in list"),
            "{error}"
        );

        let error = parse_one("prefix_rule(pattern = ['unterminated)\n").unwrap_err();
        assert!(
            error.message().contains("unterminated string literal"),
            "{error}"
        );

        let error = parse_one("x = \"y\"\n").unwrap_err();
        assert!(
            error.message().contains("expected `(` after `x`"),
            "{error}"
        );

        let error = parse_one("\"hello\"\n").unwrap_err();
        assert!(
            error
                .message()
                .contains("expected a call to prefix_rule, network_rule or host_executable"),
            "{error}"
        );

        let error = parse_one("prefix_rule(pattern = [\"ls\"]) $ \n").unwrap_err();
        assert!(
            error.message().contains("unexpected character `$`"),
            "{error}"
        );
    }

    #[test]
    fn multiple_files_and_statements_accumulate() {
        let mut parser = PolicyParser::new();
        parser
            .parse("a.rules", "prefix_rule(pattern = [\"ls\"])\n")
            .unwrap();
        parser
            .parse(
                "b.rules",
                "prefix_rule(pattern = [\"pwd\"], decision = \"prompt\");\n",
            )
            .unwrap();
        let policy = parser.build();
        assert_eq!(policy.rules().len(), 2);
        assert_eq!(
            policy.rules().get("pwd").unwrap()[0].decision,
            Decision::Prompt
        );
    }

    #[test]
    fn shell_split_handles_quotes_and_escapes() {
        assert_eq!(
            shell_split("rm -rf /").unwrap(),
            tokens(&["rm", "-rf", "/"])
        );
        assert_eq!(
            shell_split("echo 'two words' \"three words\"").unwrap(),
            tokens(&["echo", "two words", "three words"])
        );
        assert_eq!(
            shell_split(r#"grep -e "a\"b" /file"#).unwrap(),
            tokens(&["grep", "-e", "a\"b", "/file"])
        );
        assert!(shell_split("'unterminated").is_none());
        assert!(shell_split("trailing\\").is_none());
        assert!(shell_split("   ").unwrap().is_empty());
    }

    #[test]
    fn load_policy_files_reports_read_and_parse_failures() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.rules");
        let error = load_policy_files(&[missing]).unwrap_err();
        assert!(error.message().starts_with("failed to read policy at"));

        let broken = dir.path().join("broken.rules");
        std::fs::write(
            &broken,
            "prefix_rule(pattern = [\"ls\"], decision = \"nope\")\n",
        )
        .unwrap();
        let error = load_policy_files(&[broken]).unwrap_err();
        assert!(error.message().contains("invalid decision: nope"));

        let good = dir.path().join("good.rules");
        std::fs::write(&good, "prefix_rule(pattern = [\"ls\"])\n").unwrap();
        let policy = load_policy_files(&[good]).unwrap();
        assert_eq!(policy.rules().len(), 1);
    }
}
