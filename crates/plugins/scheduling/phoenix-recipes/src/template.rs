//! A small, safe template engine for recipe text.
//!
//! The engine is deliberately *not* a general-purpose template language. It supports exactly
//! what a recipe needs and nothing that could reach outside the recipe's own directory:
//!
//! * `{{ name }}` — substitute a parameter.
//! * `{{ name | upper | default("n/a") }}` — pipe through a fixed set of filters.
//! * `{% if name %} … {% elif other %} … {% else %} … {% endif %}` — conditional text.
//! * `{% if name == "x" %}` — comparisons, `and`/`or`/`not`.
//! * `{% for item in list %} … {% endfor %}` — iterate a list, with `loop.index`,
//!   `loop.index0`, `loop.first` and `loop.last`.
//! * `{% include "partial.md" %}` — splice in a file **from the recipe's own directory**.
//! * `{% raw %} … {% endraw %}` — emit template syntax verbatim.
//!
//! Two properties are load-bearing:
//!
//! * **No code execution.** There is no expression evaluation, no function calls a user can
//!   reach, and no way to name a path outside the recipe directory.
//! * **A missing variable is an error, not an empty string.** A recipe that refers to a
//!   parameter nobody declared would otherwise produce a prompt with a hole in it, and the
//!   agent would fill the hole with a guess. Failing loudly is the only safe behaviour.
//!
//! Undefined behaviour differs between the two phases on purpose. While *parsing*, an
//! unknown name is allowed (the recipe may legitimately be rendered more than once with
//! different parameters). While *rendering*, an unknown name is an error.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::RecipeError;

/// The maximum size of a template, in bytes.
pub const MAX_TEMPLATE_BYTES: usize = 512 * 1024;

/// The maximum depth of `include` nesting.
pub const MAX_INCLUDE_DEPTH: usize = 8;

/// The maximum size of a single included file, in bytes.
pub const MAX_INCLUDE_BYTES: usize = 256 * 1024;

/// Render `content` with `params`, resolving `{% include %}` against `recipe_dir`.
///
/// `recipe_dir` may be `None`, in which case any `{% include %}` is an error: a recipe that
/// includes a partial must say where the partial lives.
pub fn render(
    content: &str,
    params: &BTreeMap<String, Value>,
    recipe_dir: Option<&Path>,
) -> Result<String, RecipeError> {
    if content.len() > MAX_TEMPLATE_BYTES {
        return Err(RecipeError::Template(format!(
            "template is {} bytes, which exceeds the {MAX_TEMPLATE_BYTES} byte limit",
            content.len()
        )));
    }
    let nodes = parse(content)?;
    let mut out = String::new();
    let mut state = RenderState {
        params: params.clone(),
        recipe_dir,
        depth: 0,
    };
    render_nodes(&nodes, &mut state, &mut out)?;
    Ok(out)
}

/// Collect the names of every variable the template reads.
///
/// The result is the set of parameters a recipe must declare for the template to render. A
/// name that is only ever written (`{% for x in list %}`) is not a read.
pub fn referenced_variables(content: &str) -> Result<Vec<String>, RecipeError> {
    let nodes = parse(content)?;
    let mut names = std::collections::BTreeSet::new();
    collect_reads(&nodes, &mut names);
    Ok(names.into_iter().collect())
}

/// A parsed template node.
#[derive(Debug, Clone, PartialEq)]
enum Node {
    Text(String),
    Var(Expr),
    If(Vec<(Expr, Vec<Node>)>, Vec<Node>),
    For {
        binding: String,
        iterable: Expr,
        body: Vec<Node>,
        otherwise: Vec<Node>,
    },
    Include(String),
}

/// A template expression.
#[derive(Debug, Clone, PartialEq)]
enum Expr {
    Literal(Value),
    /// `name`, `name.field`, `name[0]`.
    Var {
        name: String,
        path: Vec<PathStep>,
    },
    Filter {
        input: Box<Expr>,
        name: String,
        args: Vec<Expr>,
    },
    Not(Box<Expr>),
    Compare {
        left: Box<Expr>,
        op: CompareOp,
        right: Box<Expr>,
    },
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PathStep {
    Field(String),
    Index(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CompareOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// Where a template's `{% include %}` may read from.
struct RenderState<'a> {
    /// The visible variables. Owned, because a loop introduces a scope.
    params: BTreeMap<String, Value>,
    recipe_dir: Option<&'a Path>,
    depth: usize,
}

// ---------------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------------

/// Parse a template into nodes.
fn parse(content: &str) -> Result<Vec<Node>, RecipeError> {
    let mut parser = Parser {
        source: content.as_bytes(),
        position: 0,
        pending_close: None,
    };
    let nodes = parser.parse_nodes(&[])?;
    if parser.position < parser.source.len() {
        return Err(RecipeError::Template(format!(
            "unexpected `{}` at byte {}",
            parser.source[parser.position] as char, parser.position
        )));
    }
    Ok(nodes)
}

/// The block tags that close the construct currently being parsed.
type Close = &'static [&'static str];

struct Parser<'a> {
    source: &'a [u8],
    position: usize,
    /// The closing tag that ended the last `parse_nodes` call, if any.
    pending_close: Option<String>,
}

impl<'a> Parser<'a> {
    fn parse_nodes(&mut self, close: Close) -> Result<Vec<Node>, RecipeError> {
        let mut nodes = Vec::new();
        let mut text = String::new();
        loop {
            if self.position >= self.source.len() {
                if !close.is_empty() {
                    return Err(RecipeError::Template(format!(
                        "missing `{}`",
                        close.first().copied().unwrap_or("end")
                    )));
                }
                if !text.is_empty() {
                    nodes.push(Node::Text(std::mem::take(&mut text)));
                }
                return Ok(nodes);
            }
            if self.source[self.position..].starts_with(b"{{") {
                if !text.is_empty() {
                    nodes.push(Node::Text(std::mem::take(&mut text)));
                }
                self.position += 2;
                let expr = self.parse_expression()?;
                nodes.push(Node::Var(expr));
                continue;
            }
            if self.source[self.position..].starts_with(b"{%") {
                self.position += 2;
                let tag = self.read_tag()?;
                let keyword = tag.split_whitespace().next().unwrap_or("").to_string();
                if close.contains(&keyword.as_str()) {
                    // The caller owns the closing tag; record its full text.
                    self.pending_close = Some(tag);
                    if !text.is_empty() {
                        nodes.push(Node::Text(std::mem::take(&mut text)));
                    }
                    return Ok(nodes);
                }
                match keyword.as_str() {
                    "if" => {
                        if !text.is_empty() {
                            nodes.push(Node::Text(std::mem::take(&mut text)));
                        }
                        nodes.push(self.parse_if(&tag)?);
                    }
                    "for" => {
                        if !text.is_empty() {
                            nodes.push(Node::Text(std::mem::take(&mut text)));
                        }
                        nodes.push(self.parse_for(&tag)?);
                    }
                    "include" => {
                        if !text.is_empty() {
                            nodes.push(Node::Text(std::mem::take(&mut text)));
                        }
                        let path = tag
                            .split_once(char::is_whitespace)
                            .map(|(_, rest)| rest.trim().trim_matches(['"', '\''].as_ref()))
                            .unwrap_or_default()
                            .to_string();
                        if path.is_empty() {
                            return Err(RecipeError::Template(
                                "`include` needs a quoted file name".into(),
                            ));
                        }
                        nodes.push(Node::Include(path));
                    }
                    "raw" => {
                        let literal = self.read_raw()?;
                        text.push_str(&literal);
                    }
                    other => return Err(RecipeError::Template(format!("unknown tag `{other}`"))),
                }
                continue;
            }
            let byte = self.source[self.position];
            self.position += 1;
            // Re-decode the UTF-8 sequence so multi-byte characters survive.
            let start = self.position - 1;
            let width = utf8_width(byte);
            self.position = (start + width).min(self.source.len());
            text.push_str(&String::from_utf8_lossy(&self.source[start..self.position]));
        }
    }

    fn parse_if(&mut self, tag: &str) -> Result<Node, RecipeError> {
        let condition = tag
            .split_once(char::is_whitespace)
            .map(|(_, rest)| rest.trim())
            .unwrap_or_default();
        let condition = self.parse_expression_str(condition)?;
        let mut branches = Vec::new();
        let mut otherwise = Vec::new();
        let mut current_condition = condition;
        loop {
            let body = self.parse_nodes(&["elif", "else", "endif"])?;
            branches.push((current_condition.clone(), body));
            let tag = self
                .pending_close
                .take()
                .ok_or_else(|| RecipeError::Template("missing `endif`".into()))?;
            let keyword = tag.split_whitespace().next().unwrap_or("").to_string();
            match keyword.as_str() {
                "elif" => {
                    // The `elif` condition follows the keyword in the same tag.
                    let rest = tag
                        .split_once(char::is_whitespace)
                        .map(|(_, rest)| rest.trim())
                        .unwrap_or_default();
                    current_condition = self.parse_expression_str(rest)?;
                }
                "else" => {
                    otherwise = self.parse_nodes(&["endif"])?;
                    let closing = self
                        .pending_close
                        .take()
                        .ok_or_else(|| RecipeError::Template("missing `endif`".into()))?;
                    if !closing.starts_with("endif") {
                        return Err(RecipeError::Template(format!(
                            "expected `endif`, found `{closing}`"
                        )));
                    }
                    break;
                }
                "endif" => break,
                other => {
                    return Err(RecipeError::Template(format!(
                        "expected `endif`, found `{other}`"
                    )))
                }
            }
        }
        Ok(Node::If(branches, otherwise))
    }

    fn parse_for(&mut self, tag: &str) -> Result<Node, RecipeError> {
        let rest = tag
            .split_once(char::is_whitespace)
            .map(|(_, r)| r.trim())
            .unwrap_or_default();
        let (binding, iterable) = rest
            .split_once(" in ")
            .ok_or_else(|| RecipeError::Template("`for` needs `x in list`".into()))?;
        let binding = binding.trim().to_string();
        if binding.is_empty() || !binding.chars().all(|ch| is_identifier_char(ch as u8)) {
            return Err(RecipeError::Template(format!(
                "`{binding}` is not a valid loop variable"
            )));
        }
        let iterable = self.parse_expression_str(iterable.trim())?;
        let body = self.parse_nodes(&["else", "endfor"])?;
        let mut otherwise = Vec::new();
        let keyword = self
            .pending_close
            .take()
            .ok_or_else(|| RecipeError::Template("missing `endfor`".into()))?;
        let keyword = keyword.split_whitespace().next().unwrap_or("").to_string();
        if keyword == "else" {
            otherwise = self.parse_nodes(&["endfor"])?;
            let closing = self
                .pending_close
                .take()
                .ok_or_else(|| RecipeError::Template("missing `endfor`".into()))?;
            if !closing.starts_with("endfor") {
                return Err(RecipeError::Template(format!(
                    "expected `endfor`, found `{closing}`"
                )));
            }
        }
        Ok(Node::For {
            binding,
            iterable,
            body,
            otherwise,
        })
    }

    /// Read the text between `{% raw %}` and `{% endraw %}` verbatim.
    fn read_raw(&mut self) -> Result<String, RecipeError> {
        let end = find(self.source, self.position, b"{% endraw %}")
            .ok_or_else(|| RecipeError::Template("missing `endraw`".into()))?;
        let literal = String::from_utf8_lossy(&self.source[self.position..end]).to_string();
        self.position = end + b"{% endraw %}".len();
        Ok(literal)
    }

    /// Read the inner text of a tag whose `{%` has already been consumed.
    ///
    /// The `%}` is consumed too, so the position lands on the next character.
    fn read_tag_body(&mut self) -> Result<String, RecipeError> {
        let end = find(self.source, self.position, b"%}")
            .ok_or_else(|| RecipeError::Template("missing `%}`".into()))?;
        let tag = String::from_utf8_lossy(&self.source[self.position..end]).to_string();
        self.position = end + 2;
        Ok(tag)
    }

    /// Read a `{% … %}` tag's inner text and step past it.
    ///
    /// The `{%` must already have been consumed.
    fn read_tag(&mut self) -> Result<String, RecipeError> {
        Ok(self.read_tag_body()?.trim().to_string())
    }

    /// Parse the expression between `{{` and `}}`.
    ///
    /// The `{{` must already have been consumed.
    fn parse_expression(&mut self) -> Result<Expr, RecipeError> {
        let end = find(self.source, self.position, b"}}")
            .ok_or_else(|| RecipeError::Template("missing `}}`".into()))?;
        let text = String::from_utf8_lossy(&self.source[self.position..end]).to_string();
        self.position = end + 2;
        self.parse_expression_str(&text)
    }

    /// Parse an expression from text.
    fn parse_expression_str(&self, text: &str) -> Result<Expr, RecipeError> {
        let tokens = tokenize(text)?;
        let mut cursor = 0usize;
        let expr = parse_or(&tokens, &mut cursor)?;
        if cursor != tokens.len() {
            return Err(RecipeError::Template(format!(
                "unexpected trailing input in `{text}`"
            )));
        }
        Ok(expr)
    }
}

/// A lexical token.
#[derive(Debug, Clone, PartialEq)]
enum Token {
    Ident(String),
    Str(String),
    Number(f64),
    Symbol(String),
}

fn tokenize(text: &str) -> Result<Vec<Token>, RecipeError> {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut position = 0usize;
    while position < bytes.len() {
        let byte = bytes[position];
        if byte.is_ascii_whitespace() {
            position += 1;
            continue;
        }
        if byte == b'"' || byte == b'\'' {
            let quote = byte;
            position += 1;
            let start = position;
            while position < bytes.len() && bytes[position] != quote {
                if bytes[position] == b'\\' && position + 1 < bytes.len() {
                    position += 1;
                }
                position += 1;
            }
            if position >= bytes.len() {
                return Err(RecipeError::Template(format!(
                    "unterminated string in `{text}`"
                )));
            }
            let literal = String::from_utf8_lossy(&bytes[start..position]).to_string();
            position += 1;
            tokens.push(Token::Str(unescape(&literal)));
            continue;
        }
        if byte.is_ascii_digit()
            || (byte == b'-' && position + 1 < bytes.len() && bytes[position + 1].is_ascii_digit())
        {
            let start = position;
            if bytes[position] == b'-' {
                position += 1;
            }
            while position < bytes.len()
                && (bytes[position].is_ascii_digit() || bytes[position] == b'.')
            {
                position += 1;
            }
            let literal = String::from_utf8_lossy(&bytes[start..position]).to_string();
            let number = literal
                .parse::<f64>()
                .map_err(|_| RecipeError::Template(format!("bad number `{literal}`")))?;
            tokens.push(Token::Number(number));
            continue;
        }
        if is_identifier_start(byte) {
            let start = position;
            while position < bytes.len() && is_identifier_char(bytes[position]) {
                position += 1;
            }
            tokens.push(Token::Ident(
                String::from_utf8_lossy(&bytes[start..position]).to_string(),
            ));
            continue;
        }
        // Multi-byte operators first, then single characters.
        let two = if position + 1 < bytes.len() {
            &text[position..position + 2]
        } else {
            ""
        };
        if matches!(two, "==" | "!=" | "<=" | ">=") {
            tokens.push(Token::Symbol(two.to_string()));
            position += 2;
            continue;
        }
        if matches!(
            byte,
            b'=' | b'<' | b'>' | b'!' | b'(' | b')' | b'[' | b']' | b'|' | b',' | b'.' | b':'
        ) {
            tokens.push(Token::Symbol((byte as char).to_string()));
            position += 1;
            continue;
        }
        return Err(RecipeError::Template(format!(
            "unexpected character `{}` in `{text}`",
            byte as char
        )));
    }
    Ok(tokens)
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => break,
        }
    }
    out
}

fn parse_or(tokens: &[Token], cursor: &mut usize) -> Result<Expr, RecipeError> {
    let mut left = parse_and(tokens, cursor)?;
    while matches!(tokens.get(*cursor), Some(Token::Ident(word)) if word == "or") {
        *cursor += 1;
        let right = parse_and(tokens, cursor)?;
        left = Expr::Or(Box::new(left), Box::new(right));
    }
    Ok(left)
}

fn parse_and(tokens: &[Token], cursor: &mut usize) -> Result<Expr, RecipeError> {
    let mut left = parse_not(tokens, cursor)?;
    while matches!(tokens.get(*cursor), Some(Token::Ident(word)) if word == "and") {
        *cursor += 1;
        let right = parse_not(tokens, cursor)?;
        left = Expr::And(Box::new(left), Box::new(right));
    }
    Ok(left)
}

fn parse_not(tokens: &[Token], cursor: &mut usize) -> Result<Expr, RecipeError> {
    if matches!(tokens.get(*cursor), Some(Token::Ident(word)) if word == "not") {
        *cursor += 1;
        let inner = parse_not(tokens, cursor)?;
        return Ok(Expr::Not(Box::new(inner)));
    }
    parse_comparison(tokens, cursor)
}

fn parse_comparison(tokens: &[Token], cursor: &mut usize) -> Result<Expr, RecipeError> {
    let left = parse_filtered(tokens, cursor)?;
    let op = match tokens.get(*cursor) {
        Some(Token::Symbol(symbol)) => match symbol.as_str() {
            "==" => CompareOp::Eq,
            "!=" => CompareOp::Ne,
            "<" => CompareOp::Lt,
            "<=" => CompareOp::Le,
            ">" => CompareOp::Gt,
            ">=" => CompareOp::Ge,
            _ => return Ok(left),
        },
        _ => return Ok(left),
    };
    *cursor += 1;
    let right = parse_filtered(tokens, cursor)?;
    Ok(Expr::Compare {
        left: Box::new(left),
        op,
        right: Box::new(right),
    })
}

fn parse_filtered(tokens: &[Token], cursor: &mut usize) -> Result<Expr, RecipeError> {
    let mut expr = parse_primary(tokens, cursor)?;
    while matches!(tokens.get(*cursor), Some(Token::Symbol(symbol)) if symbol == "|") {
        *cursor += 1;
        let name = match tokens.get(*cursor) {
            Some(Token::Ident(word)) => word.clone(),
            _ => return Err(RecipeError::Template("expected a filter name".into())),
        };
        *cursor += 1;
        let mut args = Vec::new();
        if matches!(tokens.get(*cursor), Some(Token::Symbol(symbol)) if symbol == "(") {
            *cursor += 1;
            loop {
                args.push(parse_filtered(tokens, cursor)?);
                match tokens.get(*cursor) {
                    Some(Token::Symbol(symbol)) if symbol == "," => {
                        *cursor += 1;
                    }
                    _ => break,
                }
            }
            if !matches!(tokens.get(*cursor), Some(Token::Symbol(symbol)) if symbol == ")") {
                return Err(RecipeError::Template(
                    "expected `)` after filter arguments".into(),
                ));
            }
            *cursor += 1;
        }
        expr = Expr::Filter {
            input: Box::new(expr),
            name,
            args,
        };
    }
    Ok(expr)
}

fn parse_primary(tokens: &[Token], cursor: &mut usize) -> Result<Expr, RecipeError> {
    match tokens.get(*cursor) {
        Some(Token::Str(text)) => {
            let value = Value::String(text.clone());
            *cursor += 1;
            Ok(Expr::Literal(value))
        }
        Some(Token::Number(number)) => {
            let value = serde_json::Number::from_f64(*number)
                .map(Value::Number)
                .unwrap_or(Value::Null);
            *cursor += 1;
            Ok(Expr::Literal(value))
        }
        Some(Token::Ident(word)) => {
            *cursor += 1;
            match word.as_str() {
                "true" => return Ok(Expr::Literal(Value::Bool(true))),
                "false" => return Ok(Expr::Literal(Value::Bool(false))),
                "null" | "none" => return Ok(Expr::Literal(Value::Null)),
                _ => {}
            }
            let mut path = Vec::new();
            loop {
                match tokens.get(*cursor) {
                    Some(Token::Symbol(symbol)) if symbol == "." => {
                        *cursor += 1;
                        match tokens.get(*cursor) {
                            Some(Token::Ident(field)) => {
                                path.push(PathStep::Field(field.clone()));
                                *cursor += 1;
                            }
                            _ => {
                                return Err(RecipeError::Template(
                                    "expected a field name after `.`".into(),
                                ))
                            }
                        }
                    }
                    Some(Token::Symbol(symbol)) if symbol == "[" => {
                        *cursor += 1;
                        match tokens.get(*cursor) {
                            Some(Token::Number(index)) => {
                                path.push(PathStep::Index(*index as usize));
                                *cursor += 1;
                            }
                            _ => {
                                return Err(RecipeError::Template(
                                    "expected an index after `[`".into(),
                                ))
                            }
                        }
                        if !matches!(tokens.get(*cursor), Some(Token::Symbol(symbol)) if symbol == "]")
                        {
                            return Err(RecipeError::Template("expected `]`".into()));
                        }
                        *cursor += 1;
                    }
                    _ => break,
                }
            }
            Ok(Expr::Var {
                name: word.clone(),
                path,
            })
        }
        Some(Token::Symbol(symbol)) if symbol == "(" => {
            *cursor += 1;
            let inner = parse_or(tokens, cursor)?;
            if !matches!(tokens.get(*cursor), Some(Token::Symbol(symbol)) if symbol == ")") {
                return Err(RecipeError::Template("expected `)`".into()));
            }
            *cursor += 1;
            Ok(inner)
        }
        other => Err(RecipeError::Template(format!(
            "unexpected token in expression: {other:?}"
        ))),
    }
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

fn render_nodes(
    nodes: &[Node],
    state: &mut RenderState<'_>,
    out: &mut String,
) -> Result<(), RecipeError> {
    for node in nodes {
        match node {
            Node::Text(text) => out.push_str(text),
            Node::Var(expr) => {
                let value = eval(expr, state)?;
                out.push_str(&render_value(&value));
            }
            Node::If(branches, otherwise) => {
                let mut taken = false;
                for (condition, body) in branches {
                    if truthy(&eval(condition, state)?) {
                        render_nodes(body, state, out)?;
                        taken = true;
                        break;
                    }
                }
                if !taken {
                    render_nodes(otherwise, state, out)?;
                }
            }
            Node::For {
                binding,
                iterable,
                body,
                otherwise,
            } => {
                let value = eval(iterable, state)?;
                let items: Vec<Value> = match &value {
                    Value::Array(items) => items.clone(),
                    Value::Null => Vec::new(),
                    other => vec![other.clone()],
                };
                if items.is_empty() {
                    render_nodes(otherwise, state, out)?;
                    continue;
                }
                let total = items.len();
                let mut scope = BTreeMap::new();
                for (index, item) in items.into_iter().enumerate() {
                    scope.insert(binding.clone(), item);
                    let mut loop_scope = serde_json::Map::new();
                    loop_scope.insert("index".into(), Value::from(index + 1));
                    loop_scope.insert("index0".into(), Value::from(index));
                    loop_scope.insert("first".into(), Value::Bool(index == 0));
                    loop_scope.insert("last".into(), Value::Bool(index + 1 == total));
                    loop_scope.insert("length".into(), Value::from(total));
                    scope.insert("loop".into(), Value::Object(loop_scope));
                    let mut merged = state.params.clone();
                    merged.extend(scope.clone());
                    let previous = std::mem::replace(&mut state.params, merged);
                    let result = render_nodes(body, state, out);
                    state.params = previous;
                    result?;
                }
            }
            Node::Include(path) => {
                let content = read_include(path, state)?;
                let nodes = parse(&content)?;
                render_nodes(&nodes, state, out)?;
            }
        }
    }
    Ok(())
}

/// Read an included file, refusing anything outside the recipe's directory.
fn read_include(path: &str, state: &mut RenderState<'_>) -> Result<String, RecipeError> {
    let recipe_dir = state.recipe_dir.ok_or_else(|| {
        RecipeError::Template(format!(
            "`{path}` cannot be included because the recipe has no directory"
        ))
    })?;
    if state.depth >= MAX_INCLUDE_DEPTH {
        return Err(RecipeError::Template(format!(
            "`include` nesting exceeds {MAX_INCLUDE_DEPTH} levels"
        )));
    }
    let relative = Path::new(path);
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(RecipeError::Template(format!(
            "`{path}` must be a relative path inside the recipe directory"
        )));
    }
    let target = recipe_dir.join(relative);
    // Canonicalize both sides so a symlink cannot escape the directory.
    let canonical_dir = recipe_dir.canonicalize().map_err(|error| {
        RecipeError::Template(format!("cannot resolve the recipe directory: {error}"))
    })?;
    let canonical = target
        .canonicalize()
        .map_err(|error| RecipeError::Template(format!("cannot include `{path}`: {error}")))?;
    if !canonical.starts_with(&canonical_dir) {
        return Err(RecipeError::Template(format!(
            "`{path}` must stay within the recipe directory"
        )));
    }
    let metadata = std::fs::metadata(&canonical)
        .map_err(|error| RecipeError::Template(format!("cannot include `{path}`: {error}")))?;
    if metadata.len() as usize > MAX_INCLUDE_BYTES {
        return Err(RecipeError::Template(format!(
            "`{path}` is larger than the {MAX_INCLUDE_BYTES} byte include limit"
        )));
    }
    let content = std::fs::read_to_string(&canonical)
        .map_err(|error| RecipeError::Template(format!("cannot include `{path}`: {error}")))?;
    state.depth += 1;
    let result = Ok(content);
    state.depth -= 1;
    result
}

/// Whether a value counts as true in a condition.
///
/// Recipe parameters are strings, so `"true"` has to mean true. A string that is not a
/// recognised boolean is truthy when it is not empty — the same rule a shell would apply.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().map(|n| n != 0.0).unwrap_or(false),
        Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
            "false" | "no" | "off" | "0" | "" => false,
            _ => true,
        },
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

fn eval(expr: &Expr, state: &mut RenderState<'_>) -> Result<Value, RecipeError> {
    match expr {
        Expr::Literal(value) => Ok(value.clone()),
        Expr::Var { name, path } => {
            let mut value = state
                .params
                .get(name)
                .cloned()
                .ok_or_else(|| RecipeError::Template(format!("`{name}` is not defined")))?;
            for step in path {
                value = match step {
                    PathStep::Field(field) => value.get(field).cloned().ok_or_else(|| {
                        RecipeError::Template(format!("`{name}` has no field `{field}`"))
                    })?,
                    PathStep::Index(index) => value.get(*index).cloned().ok_or_else(|| {
                        RecipeError::Template(format!("`{name}` has no index {index}"))
                    })?,
                };
            }
            Ok(value)
        }
        Expr::Not(inner) => Ok(Value::Bool(!truthy(&eval(inner, state)?))),
        Expr::And(left, right) => {
            let left = truthy(&eval(left, state)?);
            if !left {
                return Ok(Value::Bool(false));
            }
            Ok(Value::Bool(truthy(&eval(right, state)?)))
        }
        Expr::Or(left, right) => {
            let left = truthy(&eval(left, state)?);
            if left {
                return Ok(Value::Bool(true));
            }
            Ok(Value::Bool(truthy(&eval(right, state)?)))
        }
        Expr::Compare { left, op, right } => {
            let left = eval(left, state)?;
            let right = eval(right, state)?;
            Ok(Value::Bool(compare(&left, *op, &right)))
        }
        Expr::Filter { input, name, args } => {
            let value = eval(input, state)?;
            let mut evaluated = Vec::new();
            for arg in args {
                evaluated.push(eval(arg, state)?);
            }
            apply_filter(name, value, &evaluated)
        }
    }
}

fn compare(left: &Value, op: CompareOp, right: &Value) -> bool {
    match op {
        CompareOp::Eq => left == right,
        CompareOp::Ne => left != right,
        _ => {
            let ordering = match (left, right) {
                (Value::Number(a), Value::Number(b)) => a.as_f64().partial_cmp(&b.as_f64()),
                (Value::String(a), Value::String(b)) => Some(a.cmp(b)),
                _ => None,
            };
            match ordering {
                Some(ordering) => match op {
                    CompareOp::Lt => ordering.is_lt(),
                    CompareOp::Le => ordering.is_le(),
                    CompareOp::Gt => ordering.is_gt(),
                    CompareOp::Ge => ordering.is_ge(),
                    _ => false,
                },
                None => false,
            }
        }
    }
}

/// Render a value as the text that replaces it in the template.
pub fn render_value(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::Array(items) => items
            .iter()
            .map(render_value)
            .collect::<Vec<_>>()
            .join(", "),
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| format!("{key}={}", render_value(value)))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

fn apply_filter(name: &str, value: Value, args: &[Value]) -> Result<Value, RecipeError> {
    let first_arg = args.first().cloned().unwrap_or(Value::Null);
    Ok(match name {
        "upper" => Value::String(render_value(&value).to_uppercase()),
        "lower" => Value::String(render_value(&value).to_lowercase()),
        "trim" => Value::String(render_value(&value).trim().to_string()),
        "capitalize" => {
            let text = render_value(&value);
            let mut chars = text.chars();
            match chars.next() {
                Some(first) => Value::String(
                    first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase(),
                ),
                None => Value::String(String::new()),
            }
        }
        "default" => {
            if value.is_null() || render_value(&value).is_empty() {
                first_arg
            } else {
                value
            }
        }
        "length" => Value::from(match &value {
            Value::Array(items) => items.len(),
            Value::Object(map) => map.len(),
            Value::String(text) => text.chars().count(),
            _ => 0,
        }),
        "truncate" => {
            let limit = first_arg.as_u64().unwrap_or(80) as usize;
            let text = render_value(&value);
            if text.chars().count() <= limit {
                Value::String(text)
            } else {
                Value::String(text.chars().take(limit).collect::<String>() + "…")
            }
        }
        "indent" => {
            let width = first_arg.as_u64().unwrap_or(2) as usize;
            let text = render_value(&value);
            let pad = " ".repeat(width);
            Value::String(
                text.lines()
                    .map(|line| format!("{pad}{line}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        }
        "replace" => {
            let from = render_value(&first_arg);
            let to = render_value(&args.get(1).cloned().unwrap_or(Value::Null));
            Value::String(render_value(&value).replace(&from, &to))
        }
        "join" => {
            let separator = render_value(&first_arg);
            match &value {
                Value::Array(items) => Value::String(
                    items
                        .iter()
                        .map(render_value)
                        .collect::<Vec<_>>()
                        .join(&separator),
                ),
                other => Value::String(render_value(other)),
            }
        }
        "first" => match &value {
            Value::Array(items) => items.first().cloned().unwrap_or(Value::Null),
            other => other.clone(),
        },
        "last" => match &value {
            Value::Array(items) => items.last().cloned().unwrap_or(Value::Null),
            other => other.clone(),
        },
        "int" => match &value {
            Value::Number(number) => Value::from(number.as_i64().unwrap_or_default()),
            other => Value::from(
                render_value(other)
                    .trim()
                    .parse::<i64>()
                    .unwrap_or_default(),
            ),
        },
        "string" => Value::String(render_value(&value)),
        other => return Err(RecipeError::Template(format!("unknown filter `{other}`"))),
    })
}

/// Collect every name the template reads.
fn collect_reads(nodes: &[Node], names: &mut std::collections::BTreeSet<String>) {
    for node in nodes {
        match node {
            Node::Text(_) | Node::Include(_) => {}
            Node::Var(expr) => collect_reads_expr(expr, names),
            Node::If(branches, otherwise) => {
                for (condition, body) in branches {
                    collect_reads_expr(condition, names);
                    collect_reads(body, names);
                }
                collect_reads(otherwise, names);
            }
            Node::For {
                binding,
                iterable,
                body,
                otherwise,
            } => {
                collect_reads_expr(iterable, names);
                let mut inner = std::collections::BTreeSet::new();
                collect_reads(body, &mut inner);
                for name in inner {
                    if name.as_str() != binding.as_str() && name != "loop" {
                        names.insert(name);
                    }
                }
                collect_reads(otherwise, names);
            }
        }
    }
}

fn collect_reads_expr(expr: &Expr, names: &mut std::collections::BTreeSet<String>) {
    match expr {
        Expr::Literal(_) => {}
        Expr::Var { name, .. } => {
            names.insert(name.clone());
        }
        Expr::Not(inner) => collect_reads_expr(inner, names),
        Expr::And(left, right) | Expr::Or(left, right) => {
            collect_reads_expr(left, names);
            collect_reads_expr(right, names);
        }
        Expr::Compare { left, right, .. } => {
            collect_reads_expr(left, names);
            collect_reads_expr(right, names);
        }
        Expr::Filter { input, args, .. } => {
            collect_reads_expr(input, names);
            for arg in args {
                collect_reads_expr(arg, names);
            }
        }
    }
}

/// Find `needle` in `haystack` at or after `start`.
fn find(haystack: &[u8], start: usize, needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || start >= haystack.len() {
        return None;
    }
    (start..=haystack.len().saturating_sub(needle.len()))
        .find(|&index| &haystack[index..index + needle.len()] == needle)
}

/// The byte width of the UTF-8 sequence that starts with `byte`.
fn utf8_width(byte: u8) -> usize {
    match byte {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    }
}

fn is_identifier_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_identifier_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The path a recipe directory would use for an included file, for diagnostics.
pub fn include_path(recipe_dir: &Path, name: &str) -> PathBuf {
    recipe_dir.join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(pairs: &[(&str, &str)]) -> BTreeMap<String, Value> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), Value::String(value.to_string())))
            .collect()
    }

    #[test]
    fn a_variable_is_substituted() {
        let out =
            render("Hello {{ name }}!", &params(&[("name", "world")]), None).expect("renders");
        assert_eq!(out, "Hello world!");
    }

    #[test]
    fn an_undefined_variable_is_an_error() {
        let error = render("Hello {{ name }}!", &BTreeMap::new(), None).expect_err("fails");
        assert!(error.to_string().contains("`name` is not defined"));
    }

    #[test]
    fn whitespace_inside_the_braces_is_optional() {
        let out = render("{{name}}", &params(&[("name", "x")]), None).expect("renders");
        assert_eq!(out, "x");
    }

    #[test]
    fn filters_are_applied_in_order() {
        let out = render(
            "{{ name | upper | default(\"n/a\") }}",
            &params(&[("name", "abc")]),
            None,
        )
        .expect("renders");
        assert_eq!(out, "ABC");
    }

    #[test]
    fn the_default_filter_fills_an_empty_value() {
        let out = render(
            "{{ name | default(\"n/a\") }}",
            &params(&[("name", "")]),
            None,
        )
        .expect("renders");
        assert_eq!(out, "n/a");
    }

    #[test]
    fn a_conditional_selects_a_branch() {
        let template = "{% if enabled %}yes{% else %}no{% endif %}";
        let out = render(template, &params(&[("enabled", "true")]), None).expect("renders");
        assert_eq!(out, "yes");
        let out = render(template, &params(&[("enabled", "false")]), None).expect("renders");
        assert_eq!(out, "no");
    }

    #[test]
    fn a_comparison_works() {
        let template = r#"{% if mode == "fast" %}FAST{% else %}SLOW{% endif %}"#;
        let out = render(template, &params(&[("mode", "fast")]), None).expect("renders");
        assert_eq!(out, "FAST");
    }

    #[test]
    fn and_or_not_work() {
        let template = "{% if a and not b %}ok{% endif %}";
        let mut scope = params(&[("a", "true"), ("b", "false")]);
        let out = render(template, &scope, None).expect("renders");
        assert_eq!(out, "ok");
        scope.insert("b".into(), Value::String("true".into()));
        let out = render(template, &scope, None).expect("renders");
        assert_eq!(out, "");
    }

    #[test]
    fn a_loop_iterates_a_list() {
        let scope = BTreeMap::from([
            (
                "items".to_string(),
                Value::Array(vec![Value::String("a".into()), Value::String("b".into())]),
            ),
            ("loop".to_string(), Value::Null),
        ]);
        let out = render(
            "{% for item in items %}{{ loop.index }}:{{ item }} {% endfor %}",
            &scope,
            None,
        )
        .expect("renders");
        assert_eq!(out, "1:a 2:b ");
    }

    #[test]
    fn the_raw_block_emits_template_syntax_verbatim() {
        let out =
            render("{% raw %}{{ name }}{% endraw %}", &BTreeMap::new(), None).expect("renders");
        assert_eq!(out, "{{ name }}");
    }

    #[test]
    fn referenced_variables_are_collected() {
        let names = referenced_variables("Hello {{ name }}, {{ other }}").expect("reads");
        assert_eq!(names, vec!["name".to_string(), "other".to_string()]);
    }

    #[test]
    fn a_loop_binding_is_not_a_read() {
        let names =
            referenced_variables("{% for item in items %}{{ item }}{% endfor %}").expect("reads");
        assert_eq!(names, vec!["items".to_string()]);
    }

    #[test]
    fn an_include_must_stay_inside_the_recipe_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("part.md"), "included").expect("write");
        let out = render(
            "{% include \"part.md\" %}",
            &BTreeMap::new(),
            Some(dir.path()),
        )
        .expect("renders");
        assert_eq!(out, "included");

        let error = render(
            "{% include \"../escape.md\" %}",
            &BTreeMap::new(),
            Some(dir.path()),
        )
        .expect_err("refused");
        assert!(error.to_string().contains("must be a relative path"));
    }

    #[test]
    fn an_include_without_a_directory_is_refused() {
        let error =
            render("{% include \"part.md\" %}", &BTreeMap::new(), None).expect_err("refused");
        assert!(error.to_string().contains("no directory"));
    }

    #[test]
    fn an_unknown_tag_is_refused() {
        let error = render("{% evil %}", &BTreeMap::new(), None).expect_err("refused");
        assert!(error.to_string().contains("unknown tag"));
    }

    #[test]
    fn an_unknown_filter_is_refused() {
        let error =
            render("{{ name | evil }}", &params(&[("name", "x")]), None).expect_err("refused");
        assert!(error.to_string().contains("unknown filter"));
    }

    #[test]
    fn multi_byte_characters_survive() {
        let out =
            render("héllo {{ name }} — ok", &params(&[("name", "wörld")]), None).expect("renders");
        assert_eq!(out, "héllo wörld — ok");
    }
}
