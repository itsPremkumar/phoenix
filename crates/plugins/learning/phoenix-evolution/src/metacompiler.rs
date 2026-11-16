use serde::{Deserialize, Serialize};

use crate::avo::CompilerFeedback;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MetaTask {
    AddFunction {
        name: String,
        signature: String,
        body: Vec<String>,
        #[serde(default)]
        doc: Option<String>,
    },
    RenameSymbol {
        from: String,
        to: String,
    },
    AddDocComment {
        target: String,
        doc: String,
    },
    RemoveFunction {
        name: String,
    },
}

impl MetaTask {
    pub fn summary(&self) -> String {
        match self {
            MetaTask::AddFunction { name, .. } => format!("add the function `{name}`"),
            MetaTask::RenameSymbol { from, to } => format!("rename `{from}` to `{to}`"),
            MetaTask::AddDocComment { target, .. } => format!("document `{target}`"),
            MetaTask::RemoveFunction { name } => format!("remove the function `{name}`"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MetaEdit {
    Insert {
        after_line: usize,
        text: String,
    },
    Replace {
        line: usize,
        text: String,
    },
    Remove {
        line: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetaPlan {
    pub summary: String,
    pub edits: Vec<MetaEdit>,
    pub notes: Vec<String>,
}

impl MetaPlan {
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }
}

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
            let after_line = lines.len();
            notes.push(format!(
                "the function is added after line {after_line}, the end of the file"
            ));
            vec![MetaEdit::Insert {
                after_line,
                text: text.join("\n"),
            }]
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

pub fn apply(plan: &MetaPlan, source: &str) -> Result<String, String> {
    let mut lines: Vec<String> = source.lines().map(|line| line.to_string()).collect();
    let trailing_newline = source.ends_with('\n');
    let mut ordered: Vec<&MetaEdit> = plan.edits.iter().collect();
    ordered.sort_by_key(|edit| match edit {
        MetaEdit::Insert { after_line, .. } => *after_line,
        MetaEdit::Replace { line, .. } => *line,
        MetaEdit::Remove { line } => *line,
    });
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

fn whole_word_at(text: &str, index: usize, length: usize) -> bool {
    let before_ok = index == 0
        || !text[..index]
            .chars()
            .next_back()
            .map(is_word)
            .unwrap_or(false);
    let after = index + length;
    let after_ok =
        after >= text.len() || !text[after..].chars().next().map(is_word).unwrap_or(false);
    before_ok && after_ok
}

fn is_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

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
