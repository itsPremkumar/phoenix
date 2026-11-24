use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Frontmatter {
    pub name: Option<String>,
    pub description: Option<String>,
    pub read_only: Option<bool>,
    pub limit: Option<usize>,
}

impl Frontmatter {
    pub fn allowed_keys(format: Format) -> &'static [&'static str] {
        match format {
            Format::V2 => &["name", "description"],
            Format::Legacy => &["name", "description", "read_only", "limit"],
        }
    }

    pub fn render(&self, format: Format) -> String {
        let mut lines = Vec::new();
        match format {
            Format::V2 => {
                if let Some(name) = &self.name {
                    lines.push(format!("name: {name}"));
                }
                if let Some(description) = &self.description {
                    lines.push(format!("description: {description}"));
                }
            }
            Format::Legacy => {
                if let Some(name) = &self.name {
                    lines.push(format!("name: {name}"));
                }
                if let Some(description) = &self.description {
                    lines.push(format!("description: {description}"));
                }
                if let Some(read_only) = self.read_only {
                    lines.push(format!("read_only: {read_only}"));
                }
                if let Some(limit) = self.limit {
                    lines.push(format!("limit: {limit}"));
                }
            }
        }
        lines.join("\n")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    V2,
    Legacy,
}

impl Format {
    pub fn as_str(self) -> &'static str {
        match self {
            Format::V2 => "memfs-v2",
            Format::Legacy => "legacy",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    pub frontmatter: Frontmatter,
    pub body: String,
    pub errors: Vec<String>,
}

pub fn parse(path: &str, content: &str, format: Format) -> Parsed {
    let mut errors = Vec::new();

    if format == Format::V2 && path.rsplit('/').next() == Some("MEMORY.md") {
        if content.lines().next() == Some("---") {
            errors.push(format!("{path}: MEMORY.md must not have frontmatter"));
        }
        return Parsed {
            frontmatter: Frontmatter::default(),
            body: content.to_string(),
            errors,
        };
    }

    let lines: Vec<&str> = content.split('\n').collect();
    if lines.first().copied() != Some("---") {
        errors.push(format!("{path}: missing frontmatter (must start with ---)"));
        return Parsed {
            frontmatter: Frontmatter::default(),
            body: content.to_string(),
            errors,
        };
    }

    let closing = lines.iter().skip(1).position(|line| *line == "---");
    let Some(closing) = closing else {
        errors.push(format!(
            "{path}: frontmatter opened but never closed (missing closing ---)"
        ));
        return Parsed {
            frontmatter: Frontmatter::default(),
            body: content.to_string(),
            errors,
        };
    };

    let mut frontmatter = Frontmatter::default();
    let mut seen: Vec<String> = Vec::new();

    for line in lines.iter().take(closing + 1).skip(1) {
        if line.is_empty() {
            continue;
        }
        if format == Format::Legacy && (line.starts_with(' ') || line.starts_with('\t')) {
            if let Some(key) = seen.last().map(|value| value.as_str()) {
                let continuation = line.trim();
                if let Some(existing) = value_mut(&mut frontmatter, key) {
                    existing.push('\n');
                    existing.push_str(continuation);
                }
            }
            continue;
        }
        let (raw_key, raw_value) = match line.split_once(':') {
            Some((key, value)) => (key, value),
            None => (*line, ""),
        };
        let key = match format {
            Format::V2 => raw_key.trim().to_string(),
            Format::Legacy => raw_key.replace(' ', ""),
        };
        let value = raw_value.trim().to_string();

        if !Frontmatter::allowed_keys(format).contains(&key.as_str()) {
            errors.push(format!(
                "{path}: unknown frontmatter key '{key}' (allowed: {})",
                Frontmatter::allowed_keys(format).join(" ")
            ));
            continue;
        }
        if format == Format::V2 && seen.iter().any(|entry| entry == &key) {
            errors.push(format!("{path}: duplicate frontmatter key '{key}'"));
        }
        seen.push(key.clone());

        match key.as_str() {
            "name" => {
                if value.is_empty() || value == "\"\"" || value == "''" {
                    errors.push(format!("{path}: 'name' must not be empty"));
                } else {
                    frontmatter.name = Some(value);
                }
            }
            "description" => {
                if value.is_empty() || (format == Format::V2 && (value == "\"\"" || value == "''"))
                {
                    errors.push(format!("{path}: 'description' must not be empty"));
                } else {
                    frontmatter.description = Some(value);
                }
            }
            "read_only" => {
                frontmatter.read_only = Some(value == "true");
            }
            "limit" => match value.parse::<usize>() {
                Ok(limit) => frontmatter.limit = Some(limit),
                Err(_) => errors.push(format!("{path}: 'limit' must be a positive integer")),
            },
            _ => {}
        }
    }

    for key in Frontmatter::allowed_keys(format) {
        if *key == "read_only" || *key == "limit" {
            continue;
        }
        let present = match *key {
            "name" => frontmatter.name.is_some(),
            "description" => frontmatter.description.is_some(),
            _ => false,
        };
        if !present {
            errors.push(format!("{path}: missing required field '{key}'"));
        }
    }

    let body = lines[(closing + 2).min(lines.len())..].join("\n");

    Parsed {
        frontmatter,
        body,
        errors,
    }
}

fn value_mut<'a>(frontmatter: &'a mut Frontmatter, key: &str) -> Option<&'a mut String> {
    match key {
        "name" => frontmatter.name.as_mut(),
        "description" => frontmatter.description.as_mut(),
        _ => None,
    }
}

pub fn validate_protected(
    path: &str,
    previous: Option<&str>,
    proposed: &str,
    format: Format,
) -> Vec<String> {
    if format != Format::Legacy {
        return Vec::new();
    }
    let mut errors = Vec::new();
    let previous_value = previous.map(|text| legacy_value(text, "read_only"));
    let proposed_value = legacy_value(proposed, "read_only");

    match &previous_value {
        Some(value) if value == "true" => {
            if proposed_value != "true" {
                errors.push(format!("{path}: file is read_only and cannot be modified"));
            }
            return errors;
        }
        _ => {}
    }

    if previous.is_none() && proposed_value == "true" {
        errors.push(format!(
            "{path}: 'read_only' is a protected field and cannot be set by the agent"
        ));
        return errors;
    }

    if previous_value.as_deref().unwrap_or("").is_empty() && !proposed_value.is_empty() {
        errors.push(format!(
            "{path}: 'read_only' is a protected field and cannot be set by the agent"
        ));
    } else if previous_value.as_deref().unwrap_or("") != proposed_value {
        errors.push(format!(
            "{path}: 'read_only' is a protected field and cannot be changed by the agent"
        ));
    }

    errors
}

fn legacy_value(content: &str, key: &str) -> String {
    let lines: Vec<&str> = content.split('\n').collect();
    let Some(end) = lines.iter().skip(1).position(|line| *line == "---") else {
        return String::new();
    };
    lines
        .iter()
        .take(end + 1)
        .skip(1)
        .filter(|line| line.starts_with(&format!("{key}:")))
        .map(|line| line[key.len() + 1..].trim().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn collect(trees: &BTreeMap<String, String>, format: Format) -> BTreeMap<String, Parsed> {
    trees
        .iter()
        .map(|(path, content)| (path.clone(), parse(path, content, format)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_v2_header() {
        let content = "---\nname: persona\ndescription: Who I am.\n---\nI am Phoenix.\n";
        let parsed = parse("persona.md", content, Format::V2);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert_eq!(parsed.frontmatter.name.as_deref(), Some("persona"));
        assert_eq!(parsed.frontmatter.description.as_deref(), Some("Who I am."));
        assert_eq!(parsed.body.trim(), "I am Phoenix.");
    }

    #[test]
    fn refuses_a_file_with_no_header() {
        let parsed = parse("persona.md", "I am Phoenix.\n", Format::V2);
        assert_eq!(parsed.errors.len(), 1);
        assert!(parsed.errors[0].contains("missing frontmatter"));
    }

    #[test]
    fn refuses_an_unknown_key() {
        let content = "---\nname: persona\ndescription: d\nlimit: 10\n---\nbody\n";
        let parsed = parse("persona.md", content, Format::V2);
        assert!(parsed.errors[0].contains("unknown frontmatter key 'limit'"));
    }

    #[test]
    fn refuses_a_missing_name() {
        let content = "---\ndescription: d\n---\nbody\n";
        let parsed = parse("persona.md", content, Format::V2);
        assert!(parsed.errors[0].contains("missing required field 'name'"));
    }

    #[test]
    fn refuses_a_duplicate_key() {
        let content = "---\nname: a\nname: b\ndescription: d\n---\nbody\n";
        let parsed = parse("persona.md", content, Format::V2);
        assert!(parsed.errors[0].contains("duplicate frontmatter key 'name'"));
    }

    #[test]
    fn the_index_carries_no_header() {
        let parsed = parse("MEMORY.md", "---\nname: x\n---\n", Format::V2);
        assert!(parsed.errors[0].contains("must not have frontmatter"));
    }

    #[test]
    fn a_read_only_file_cannot_be_changed() {
        let previous = "---\ndescription: d\nread_only: true\n---\nbody\n";
        let proposed = "---\ndescription: d\nread_only: false\n---\nother\n";
        let errors = validate_protected("persona.md", Some(previous), proposed, Format::Legacy);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("read_only and cannot be modified"));
    }

    #[test]
    fn read_only_cannot_be_set_by_the_agent() {
        let proposed = "---\ndescription: d\nread_only: true\n---\nbody\n";
        let errors = validate_protected("persona.md", None, proposed, Format::Legacy);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("cannot be set by the agent"));
    }
}
