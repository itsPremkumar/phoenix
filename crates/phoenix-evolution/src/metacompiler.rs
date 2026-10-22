//! The metacompiler.
//!
//! The code that changes code is code, and it has to be compiled before it runs. The
//! metacompiler takes a *described* change — a task, not a patch — and compiles it into
//! a plan of edits. The plan is checked against the source before it is applied, and
//! the result is checked against the compiler's feedback before it is believed.
//!
//! Nothing here edits a file by itself. `compile` produces the plan, `apply` produces
//! the new text, and the caller decides what to do with it. A change that cannot be
//! compiled is not a change that runs.

use serde::{Deserialize, Serialize};

use crate::avo::CompilerFeedback;

/// A described change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MetaTask {
    /// Add a function.
    AddFunction {
        /// The function's name.
        name: String,
        /// The function's signature, without the body.
        signature: String,
        /// The function's body, one line per entry.
        body: Vec<String>,
        /// The documentation above the function.
        #[serde(default)]
        doc: Option<String>,
    },
    /// Rename a symbol everywhere it appears.
    RenameSymbol {
        /// The name to replace.
        from: String,
        /// The name to replace it with.
        to: String,
    },
    /// Put a documentation comment above a declaration.
    AddDocComment {
        /// The declaration to document.
        target: String,
        /// The comment.
        doc: String,
    },
    /// Remove a function.
    RemoveFunction {
        /// The function's name.
        name: String,
    },
}

impl MetaTask {
    /// A one-line description of what the task does.
    pub fn summary(&self) -> String {
        match self {
            MetaTask::AddFunction { name, .. } => format!("add the function `{name}`"),
            MetaTask::RenameSymbol { from, to } => format!("rename `{from}` to `{to}`"),
            MetaTask::AddDocComment { target, .. } => format!("document `{target}`"),
            MetaTask::RemoveFunction { name } => format!("remove the function `{name}`"),
        }
    }
}

/// One edit of the plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MetaEdit {
    /// Insert a line after the given line. Zero means before the first line.
    Insert {
        /// The line the text goes after.
        after_line: usize,
        /// The text.
        text: String,
    },
    /// Replace a line.
    Replace {
        /// The line to replace.
        line: usize,
        /// The text that replaces it.
        text: String,
    },
    /// Remove a line.
    Remove {
        /// The line to remove.
        line: usize,
    },
}

/// A compiled plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetaPlan {
    /// What the plan does.
    pub summary: String,
    /// The edits, in the order they were compiled.
    pub edits: Vec<MetaEdit>,
    /// The notes the compilation produced.
    pub notes: Vec<String>,
}

impl MetaPlan {
    /// Whether the plan changes anything.
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }
}

/// Compile a task into a plan.
///
/// The plan is checked against the source as it is compiled: a task that names something
/// the source does not have is refused here, rather than producing a plan that changes
/// nothing and looking like it worked.
pub fn compile(task: &MetaTask, source: &str) -> Result<MetaPlan, String> {
    let lines: Vec<&str> = source.lines().collect();
    let mut notes = Vec::new();
    let edits = match task {
        MetaTask::AddFunction {
            name,
            signature,
            body,
            doc,
        } => {
            if name.trim().is_empty() {
                return Err("a function needs a name".into());
            }
            if lines
                .iter()
                .any(|line| line.contains(&format!("fn {name}(")))
            {
                return Err(format!("the source already has a function named `{name}`"));
            }
            let mut text = Vec::new();
            if let Some(doc) = doc {
                for line in doc.lines() {
                    text.push(format!("/// {line}"));
                }
            }
            text.push(format!("fn {signature} {{"));
            for line in body {
                text.push(format!("    {line}"));
            }
            text.push("}".to_string());
            // The function goes after the last top-level item, which keeps the file
            // readable and keeps the plan stable.
            let after_line = lines.len();
            notes.push(format!(
                "the function is added after line {after_line}, the end of the file"
            ));
            vec![MetaEdit::Insert { after_line, text: text.join("\n") }]
        }
        MetaTask::RenameSymbol { from, to } => {
            if from.trim().is_empty() || to.trim().is_empty() {
                return Err("a rename needs both names".into());
            }
            let edits: Vec<MetaEdit> = lines
                .iter()
                .enumerate()
                .filter(|(_, line)| mentions(line, from))
                .map(|(index, line)| MetaEdit::Replace {
                    line: index + 1,
                    text: replace_word(line, from, to),
                })
                .collect();
            if edits.is_empty() {
                notes.push(format!("the source does not mention `{from}`"));
            }
            edits
        }
        MetaTask::AddDocComment { target, doc } => {
            if doc.trim().is_empty() {
                return Err("a documentation comment needs text".into());
            }
            let Some(index) = lines.iter().position(|line| mentions(line, target)) else {
                return Err(format!("the source does not mention `{target}`"));
            };
            let text = doc
                .lines()
                .map(|line| format!("// {line}"))
                .collect::<Vec<_>>()
                .join("\n");
            vec![MetaEdit::Insert {
                after_line: index,
                text,
            }]
        }
        MetaTask::RemoveFunction { name } => {
            let Some(start) = lines
                .iter()
                .position(|line| line.contains(&format!("fn {name}(")))
            else {
                return Err(format!("the source has no function named `{name}`"));
            };
            let end = end_of_block(&lines, start);
            let edits: Vec<MetaEdit> = ((start + 1)..=end)
                .map(|line| MetaEdit::Remove { line })
                .collect();
            notes.push(format!(
                "the function occupies lines {} to {}",
                start + 1,
                end
            ));
            edits
        }
    };
    Ok(MetaPlan {
        summary: task.summary(),
        edits,
        notes,
    })
}

/// Apply a plan to the source and produce the new text.
///
/// The edits are applied from the bottom up, so the line numbers in the plan stay true
/// while the plan runs.
pub fn apply(plan: &MetaPlan, source: &str) -> Result<String, String> {
    let mut lines: Vec<String> = source.lines().map(|line| line.to_string()).collect();
    let trailing_newline = source.ends_with('\n');
    let mut ordered: Vec<&MetaEdit> = plan.edits.iter().collect();
    ordered.sort_by_key(|edit| match edit {
        MetaEdit::Insert { after_line, .. } => *after_line,
        MetaEdit::Replace { line, .. } => *line,
        MetaEdit::Remove { line } => *line,
    });
    // The edits are applied from the bottom, and the inserts that share a line keep
    // their order.
    for edit in ordered.into_iter().rev() {
        match edit {
            MetaEdit::Insert { after_line, text } => {
                if *after_line > lines.len() {
                    return Err(format!(
                        "the plan inserts after line {after_line}, but the source has {} lines",
                        lines.len()
                    ));
                }
                let mut inserted: Vec<String> = text.lines().map(|line| line.to_string()).collect();
                lines.splice(*after_line..*after_line, inserted.drain(..));
            }
            MetaEdit::Replace { line, text } => {
                let index = line.checked_sub(1).ok_or("a plan replaces line zero")?;
                if index >= lines.len() {
                    return Err(format!(
                        "the plan replaces line {line}, but the source has {} lines",
                        lines.len()
                    ));
                }
                lines[index] = text.clone();
            }
            MetaEdit::Remove { line } => {
                let index = line.checked_sub(1).ok_or("a plan removes line zero")?;
                if index >= lines.len() {
                    return Err(format!(
                        "the plan removes line {line}, but the source has {} lines",
                        lines.len()
                    ));
                }
                lines.remove(index);
            }
        }
    }
    let mut out = lines.join("\n");
    if trailing_newline {
        out.push('\n');
    }
    Ok(out)
}

/// Check a compiled result against the compiler's feedback.
///
/// The feedback is about the *new* code. An error means the change did not compile, and
/// the change is not good however well the plan looked.
pub fn verify(feedback: &CompilerFeedback) -> Result<(), String> {
    if feedback.errors.is_empty() {
        return Ok(());
    }
    let reasons: Vec<String> = feedback
        .errors
        .iter()
        .map(|error| match error.line {
            Some(line) => format!("line {line}: {}", error.message),
            None => error.message.clone(),
        })
        .collect();
    Err(format!(
        "the change did not compile: {}",
        reasons.join("; ")
    ))
}

/// Whether a line mentions a name as a whole word.
fn mentions(line: &str, name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let mut rest = line;
    while let Some(index) = rest.find(name) {
        if whole_word_at(rest, index, name.len()) {
            return true;
        }
        rest = &rest[index + 1..];
    }
    false
}

/// Replace a name in a line, but only where it is a whole word.
fn replace_word(line: &str, from: &str, to: &str) -> String {
    if from.is_empty() {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(index) = rest.find(from) {
        let after = index + from.len();
        if whole_word_at(rest, index, from.len()) {
            out.push_str(&rest[..index]);
            out.push_str(to);
            rest = &rest[after..];
        } else {
            out.push_str(&rest[..index + 1]);
            rest = &rest[index + 1..];
        }
    }
    out.push_str(rest);
    out
}

/// Whether the occurrence at `index` sits between whole-word boundaries: the
/// characters just before and just after it must not be word characters.
fn whole_word_at(text: &str, index: usize, length: usize) -> bool {
    let before_ok = index == 0
        || !text[..index]
            .chars()
            .next_back()
            .map(is_word)
            .unwrap_or(false);
    let after = index + length;
    let after_ok = after >= text.len()
        || !text[after..]
            .chars()
            .next()
            .map(is_word)
            .unwrap_or(false);
    before_ok && after_ok
}

/// Whether a character belongs to a word.
fn is_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// The last line of the block that starts at the given line.
fn end_of_block(lines: &[&str], start: usize) -> usize {
    let indent = lines[start].len() - lines[start].trim_start().len();
    for (offset, line) in lines.iter().enumerate().skip(start + 1) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let line_indent = line.len() - line.trim_start().len();
        if line_indent <= indent && trimmed.starts_with('}') {
            return offset + 1;
        }
    }
    lines.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::avo::Diagnostic;

    const SOURCE: &str = "fn alpha() {\n    let x = 1;\n}\n\nfn beta() {\n    let y = 2;\n}\n";

    #[test]
    fn a_function_is_compiled_into_a_plan_and_applied() {
        let task = MetaTask::AddFunction {
            name: "gamma".into(),
            signature: "gamma() -> i32".into(),
            body: vec!["3".into()],
            doc: Some("The third function.".into()),
        };
        let plan = compile(&task, SOURCE).unwrap();
        assert_eq!(plan.edits.len(), 1);
        let applied = apply(&plan, SOURCE).unwrap();
        assert!(applied.contains("fn gamma() -> i32 {"));
        assert!(applied.contains("/// The third function."));
        assert!(applied.ends_with('\n'));
    }

    #[test]
    fn a_rename_only_touches_the_whole_word() {
        let task = MetaTask::RenameSymbol {
            from: "alpha".into(),
            to: "alphabet".into(),
        };
        let plan = compile(&task, SOURCE).unwrap();
        let applied = apply(&plan, SOURCE).unwrap();
        assert!(applied.contains("fn alphabet()"));
        assert!(!applied.contains("fn alpha()"));
    }

    #[test]
    fn a_function_is_removed_with_its_body() {
        let task = MetaTask::RemoveFunction {
            name: "beta".into(),
        };
        let plan = compile(&task, SOURCE).unwrap();
        let applied = apply(&plan, SOURCE).unwrap();
        assert!(!applied.contains("fn beta()"));
        assert!(applied.contains("fn alpha()"));
    }

    #[test]
    fn a_task_that_names_something_absent_is_refused() {
        let task = MetaTask::RemoveFunction {
            name: "nothing".into(),
        };
        assert!(compile(&task, SOURCE).is_err());
    }

    #[test]
    fn a_function_that_already_exists_is_refused() {
        let task = MetaTask::AddFunction {
            name: "alpha".into(),
            signature: "alpha()".into(),
            body: vec![],
            doc: None,
        };
        assert!(compile(&task, SOURCE).is_err());
    }

    #[test]
    fn a_compilation_error_fails_the_verification() {
        let feedback = CompilerFeedback {
            exit_code: 1,
            errors: vec![Diagnostic::new("E0425", "cannot find value `x`").at_line(3)],
            warnings: Vec::new(),
        };
        let error = verify(&feedback).unwrap_err();
        assert!(error.contains("line 3"));
        assert!(error.contains("cannot find value"));
    }

    #[test]
    fn a_clean_compilation_passes_the_verification() {
        assert!(verify(&CompilerFeedback::clean()).is_ok());
    }
}
