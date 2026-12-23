use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    pub fields: BTreeMap<String, String>,
    pub body: String,
}

impl Document {
    #[must_use]
    pub fn parse(contents: &str) -> Self {
        let trimmed = contents.trim_start_matches('\u{feff}');
        if !trimmed.starts_with("---") {
            return Self {
                fields: BTreeMap::new(),
                body: contents.to_string(),
            };
        }
        let rest = &trimmed[3..];
        let Some(end) = rest.find("\n---") else {
            return Self {
                fields: BTreeMap::new(),
                body: contents.to_string(),
            };
        };
        let front = &rest[..end];
        let body = &rest[end + 4..];
        let mut fields = BTreeMap::new();
        for line in front.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let key = key.trim().to_string();
            if key.is_empty() {
                continue;
            }
            fields.insert(key, unquote(value.trim()));
        }
        Self {
            fields,
            body: body.trim_start_matches('\n').to_string(),
        }
    }

    #[must_use]
    pub fn render(&self, body: &str) -> String {
        let mut output = String::from("---\n");
        for (key, value) in &self.fields {
            // The parser reads one field per line, so a line break inside a
            // value would inject extra lines and could end the frontmatter
            // early. Keep each field on a single line.
            let value = value.replace('\r', " ").replace('\n', " ");
            let line = format!("{key}: {value}\n");
            output.push_str(&line);
        }
        output.push_str("---\n");
        output.push_str(body);
        if !body.ends_with('\n') {
            output.push('\n');
        }
        output
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields.get(key).map(String::as_str)
    }

    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        self.fields.insert(key.to_string(), value.into());
    }

    #[must_use]
    pub fn list(&self, key: &str) -> Vec<String> {
        self.get(key)
            .map(|value| {
                value
                    .trim()
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .split(',')
                    .map(|item| unquote(item.trim()))
                    .filter(|item| !item.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn set_list(&mut self, key: &str, values: &[String]) {
        let rendered = values
            .iter()
            .map(|value| value.replace(',', " "))
            .collect::<Vec<_>>()
            .join(", ");
        self.set(key, format!("[{rendered}]"));
    }
}

fn unquote(value: &str) -> String {
    value
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_round_trips_through_its_frontmatter() {
        let source = "---\ntitle: Ship it\nstatus: open\ntags: [a, b]\n---\nThe body.\n";
        let parsed = Document::parse(source);
        assert_eq!(parsed.get("title"), Some("Ship it"));
        assert_eq!(parsed.get("status"), Some("open"));
        assert_eq!(parsed.list("tags"), vec!["a", "b"]);
        assert_eq!(parsed.body.trim(), "The body.");
    }

    #[test]
    fn a_document_without_frontmatter_keeps_its_whole_body() {
        let parsed = Document::parse("just text\n");
        assert!(parsed.fields.is_empty());
        assert_eq!(parsed.body, "just text\n");
    }

    #[test]
    fn an_unterminated_frontmatter_block_is_treated_as_body() {
        let parsed = Document::parse("---\ntitle: x\nno end");
        assert!(parsed.fields.is_empty());
    }

    #[test]
    fn a_value_with_line_breaks_cannot_corrupt_the_frontmatter() {
        let mut document = Document::default();
        document.set("title", "first\n---\nstatus: injected");
        let rendered = document.render("body");
        let reparsed = Document::parse(&rendered);
        assert_eq!(reparsed.get("title"), Some("first --- status: injected"));
        assert_eq!(reparsed.get("status"), None);
        assert_eq!(reparsed.body.trim(), "body");
    }

    #[test]
    fn rendering_reparses_to_the_same_fields() {
        let mut document = Document::default();
        document.set("title", "A title");
        document.set_list("tags", &["one".to_string(), "two".to_string()]);
        let rendered = document.render("body text");
        let reparsed = Document::parse(&rendered);
        assert_eq!(reparsed.get("title"), Some("A title"));
        assert_eq!(reparsed.list("tags"), vec!["one", "two"]);
        assert_eq!(reparsed.body.trim(), "body text");
    }
}
