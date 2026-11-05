//! `AgentLoader` (`swarms/structs/agent_loader.py` port): build [`SwarmAgent`]s
//! from declarative files. Supported: Claude-Code-style markdown (YAML frontmatter
//! + body = system prompt), JSON, and CSV (name/model/prompt columns). YAML files
//! load if they are actually JSON (YAML is a JSON superset); raw YAML requires the
//! host to pre-convert.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::llm::SwarmLlm;
use crate::swarms::types::OutputType;
use serde::Deserialize;
use std::sync::Arc;

/// Declarative agent config (mirrors `AgentConfig` with its aliases).
#[derive(Debug, Clone, Deserialize)]
pub struct AgentConfig {
    #[serde(default, alias = "name")]
    pub agent_name: String,
    #[serde(default)]
    pub agent_description: String,
    #[serde(default)]
    pub system_prompt: String,
    #[serde(default, alias = "model")]
    pub model_name: String,
    #[serde(default = "default_max_loops")]
    pub max_loops: usize,
    #[serde(default)]
    pub temperature: Option<f32>,
    #[serde(default = "default_role")]
    pub role: String,
    #[serde(default = "default_output_type")]
    pub output_type: String,
    #[serde(default)]
    pub fallback_models: Vec<String>,
    #[serde(default)]
    pub autosave: bool,
}

fn default_max_loops() -> usize {
    1
}
fn default_role() -> String {
    "worker".to_owned()
}
fn default_output_type() -> String {
    "str-all-except-first".to_owned()
}

/// Build one agent from a config.
pub fn agent_from_config(
    config: &AgentConfig,
    llm: Arc<dyn SwarmLlm>,
    default_model: &str,
) -> SwarmAgent {
    let model = if config.model_name.is_empty() {
        default_model.to_owned()
    } else {
        config.model_name.clone()
    };
    let mut builder = SwarmAgent::builder(&config.agent_name, llm)
        .description(config.agent_description.clone())
        .system_prompt(config.system_prompt.clone())
        .role(config.role.clone())
        .model_name(model)
        .max_loops(config.max_loops)
        .autosave(config.autosave);
    if let Some(temperature) = config.temperature {
        builder = builder.temperature(temperature);
    }
    if !config.fallback_models.is_empty() {
        builder = builder.fallback_models(config.fallback_models.clone());
    }
    if let Ok(output_type) = OutputType::parse(&config.output_type) {
        builder = builder.output_type(output_type);
    }
    builder.build()
}

/// Parse Claude-Code-style markdown: `---` fenced YAML frontmatter with metadata,
/// then the markdown body becomes the system prompt.
pub fn parse_markdown(content: &str) -> Result<AgentConfig> {
    let trimmed = content.trim();
    if !trimmed.starts_with("---") {
        return Err(SwarmsError::Parse(
            "markdown agent file must start with '---' frontmatter".into(),
        ));
    }
    let rest = &trimmed[3..];
    let end = rest
        .find("---")
        .ok_or_else(|| SwarmsError::Parse("frontmatter not terminated with '---'".into()))?;
    let frontmatter = &rest[..end];
    let body = rest[end + 3..].trim().to_owned();
    // Frontmatter is name: value lines (a JSON-safe subset of YAML).
    let mut name = String::new();
    let mut description = String::new();
    let mut model_name = String::new();
    for line in frontmatter.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim().trim_matches('"').trim_matches('\'');
        match key {
            "name" | "agent_name" => name = value.to_owned(),
            "description" | "agent_description" => description = value.to_owned(),
            "model" | "model_name" => model_name = value.to_owned(),
            _ => {}
        }
    }
    if name.is_empty() {
        return Err(SwarmsError::Parse("frontmatter must declare 'name'".into()));
    }
    Ok(AgentConfig {
        agent_name: name,
        agent_description: description,
        system_prompt: body,
        model_name,
        max_loops: 1,
        temperature: None,
        role: "worker".to_owned(),
        output_type: "str-all-except-first".to_owned(),
        fallback_models: Vec::new(),
        autosave: false,
    })
}

/// Load a single agent from a markdown file.
pub async fn load_agent_from_markdown(
    path: &std::path::Path,
    llm: Arc<dyn SwarmLlm>,
    default_model: &str,
) -> Result<SwarmAgent> {
    let content = tokio::fs::read_to_string(path)
        .await
        .map_err(SwarmsError::Io)?;
    let config = parse_markdown(&content)?;
    Ok(agent_from_config(&config, llm, default_model))
}

/// Load many agents from markdown files.
pub async fn load_agents_from_markdown(
    paths: &[std::path::PathBuf],
    llm: Arc<dyn SwarmLlm>,
    default_model: &str,
) -> Result<Vec<SwarmAgent>> {
    let mut agents = Vec::new();
    for path in paths {
        agents.push(load_agent_from_markdown(path, llm.clone(), default_model).await?);
    }
    Ok(agents)
}

/// Load agents from a JSON file (array of configs or a single config).
pub async fn load_agents_from_json(
    path: &std::path::Path,
    llm: Arc<dyn SwarmLlm>,
    default_model: &str,
) -> Result<Vec<SwarmAgent>> {
    let content = tokio::fs::read_to_string(path)
        .await
        .map_err(SwarmsError::Io)?;
    let value: serde_json::Value =
        serde_json::from_str(&content).map_err(|e| SwarmsError::Parse(e.to_string()))?;
    let configs: Vec<AgentConfig> = match value {
        serde_json::Value::Array(items) => items
            .into_iter()
            .map(serde_json::from_value)
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| SwarmsError::Parse(e.to_string()))?,
        object => {
            vec![serde_json::from_value(object).map_err(|e| SwarmsError::Parse(e.to_string()))?]
        }
    };
    Ok(configs
        .iter()
        .map(|config| agent_from_config(config, llm.clone(), default_model))
        .collect())
}

/// Load agents from CSV with `name,model,prompt,description` columns.
pub async fn load_agents_from_csv(
    path: &std::path::Path,
    llm: Arc<dyn SwarmLlm>,
    default_model: &str,
) -> Result<Vec<SwarmAgent>> {
    let content = tokio::fs::read_to_string(path)
        .await
        .map_err(SwarmsError::Io)?;
    let mut lines = content.lines();
    let header: Vec<String> = lines
        .next()
        .unwrap_or_default()
        .split(',')
        .map(|h| h.trim().to_lowercase())
        .collect();
    let name_idx = header
        .iter()
        .position(|h| h == "name" || h == "agent_name")
        .ok_or_else(|| SwarmsError::Parse("CSV must have a 'name' column".into()))?;
    let model_idx = header
        .iter()
        .position(|h| h == "model" || h == "model_name");
    let prompt_idx = header
        .iter()
        .position(|h| h == "prompt" || h == "system_prompt");
    let desc_idx = header.iter().position(|h| h == "description");
    let mut agents = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let columns: Vec<&str> = line.splitn(header.len().max(1), ',').collect();
        let pick = |idx: Option<usize>| -> String {
            idx.and_then(|i| columns.get(i))
                .map(|s| s.trim().to_owned())
                .unwrap_or_default()
        };
        let config = AgentConfig {
            agent_name: pick(Some(name_idx)),
            agent_description: pick(desc_idx),
            system_prompt: pick(prompt_idx),
            model_name: pick(model_idx),
            max_loops: 1,
            temperature: None,
            role: "worker".to_owned(),
            output_type: "str-all-except-first".to_owned(),
            fallback_models: Vec::new(),
            autosave: false,
        };
        if config.agent_name.is_empty() {
            continue;
        }
        agents.push(agent_from_config(&config, llm.clone(), default_model));
    }
    Ok(agents)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;
    use crate::swarms::structures::SwarmStructure as _;

    #[test]
    fn markdown_frontmatter_parsing() {
        let md = "---\nname: researcher\ndescription: finds facts\nmodel: gpt-5.4\n---\n\nYou are a meticulous researcher.\n";
        let config = parse_markdown(md).unwrap();
        assert_eq!(config.agent_name, "researcher");
        assert_eq!(config.system_prompt, "You are a meticulous researcher.");
        assert!(parse_markdown("no frontmatter").is_err());
    }

    #[tokio::test]
    async fn json_loading() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.json");
        std::fs::write(
            &path,
            r#"[{"name": "alpha", "model": "m1", "system_prompt": "be alpha"},
                {"agent_name": "beta", "max_loops": 3}]"#,
        )
        .unwrap();
        let agents = load_agents_from_json(
            &path,
            Arc::new(ScriptedLlm::from_texts(vec!["x"])),
            "gpt-5.4",
        )
        .await
        .unwrap();
        assert_eq!(agents.len(), 2);
        assert_eq!(agents[0].name, "alpha");
        assert_eq!(agents[0].model_name, "m1");
        assert_eq!(agents[1].model_name, "gpt-5.4");
        assert_eq!(agents[1].max_loops, 3);
        let system_row = agents[0]
            .conversation()
            .messages()
            .into_iter()
            .find(|m| m.role == "System")
            .unwrap();
        assert_eq!(system_row.content, "be alpha");
    }

    #[tokio::test]
    async fn csv_loading() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.csv");
        std::fs::write(
            &path,
            "name,model,prompt,description\nalpha,m1,be alpha,does alpha things\nbeta,,be beta,\n",
        )
        .unwrap();
        let agents = load_agents_from_csv(
            &path,
            Arc::new(ScriptedLlm::from_texts(vec!["x"])),
            "gpt-5.4",
        )
        .await
        .unwrap();
        assert_eq!(agents.len(), 2);
        assert_eq!(agents[0].model_name, "m1");
        assert_eq!(agents[1].model_name, "gpt-5.4");
    }
}
