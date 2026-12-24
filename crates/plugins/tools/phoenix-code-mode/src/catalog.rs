use phoenix_core::RiskLevel;
use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub struct CallableTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub risk: RiskLevel,
}

impl CallableTool {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        input_schema: Value,
        risk: RiskLevel,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema,
            risk,
        }
    }

    #[must_use]
    pub fn summary(&self) -> String {
        self.description
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(240)
            .collect()
    }
}

#[must_use]
pub fn list_functions(tools: &[CallableTool]) -> Value {
    Value::Array(
        tools
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.summary(),
                    "risk": tool.risk.as_str(),
                })
            })
            .collect(),
    )
}

/// # Errors
///
/// Returns an error when a requested tool name is not callable.
pub fn function_details(tools: &[CallableTool], names: &[String]) -> Result<Value, String> {
    let mut details = Vec::with_capacity(names.len());
    for name in names {
        let Some(tool) = tools.iter().find(|tool| &tool.name == name) else {
            return Err(unknown_tool(name));
        };
        details.push(json!({
            "name": tool.name,
            "description": tool.description,
            "risk": tool.risk.as_str(),
            "input_schema": tool.input_schema,
        }));
    }
    Ok(Value::Array(details))
}

#[must_use]
pub fn unknown_tool(name: &str) -> String {
    format!(
        "Unknown tool {name:?}; use list_functions and get_function_details to discover the callable tools"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tools() -> Vec<CallableTool> {
        vec![
            CallableTool::new(
                "fs_read",
                "Read a file.\nSecond line is not part of the summary.",
                json!({"type": "object", "properties": {"path": {"type": "string"}}}),
                RiskLevel::ReadOnly,
            ),
            CallableTool::new(
                "fs_write",
                "Write a file.",
                json!({"type": "object"}),
                RiskLevel::Mutating,
            ),
        ]
    }

    #[test]
    fn the_listing_carries_names_summaries_and_risk() {
        let listing = list_functions(&tools());
        let entries = listing.as_array().cloned().unwrap_or_default();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["name"], "fs_read");
        assert_eq!(entries[0]["description"], "Read a file.");
        assert_eq!(entries[0]["risk"], "read_only");
    }

    #[test]
    fn details_carry_the_schema_and_reject_an_unknown_name() -> Result<(), String> {
        let details = function_details(&tools(), &["fs_read".to_string()])?;
        assert_eq!(details[0]["name"], "fs_read");
        assert!(details[0]["input_schema"]["properties"]["path"].is_object());
        let error = function_details(&tools(), &["nope".to_string()]).unwrap_err();
        assert!(error.contains("list_functions"), "{error}");
        Ok(())
    }

    #[test]
    fn recursive_schemas_are_preserved_as_data() -> Result<(), String> {
        let recursive = json!({
            "$ref": "#/$defs/Any",
            "$defs": {"Any": {"anyOf": [{"type": "string"}, {"type": "object"}]}}
        });
        let tools = vec![CallableTool::new(
            "weird",
            "A tool with a recursive schema.",
            recursive.clone(),
            RiskLevel::ReadOnly,
        )];
        let details = function_details(&tools, &["weird".to_string()])?;
        assert_eq!(details[0]["input_schema"], recursive);
        Ok(())
    }
}
