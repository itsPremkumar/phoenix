//! `phoenix features` — the effective capability report.
//!
//! The report is derived from the configuration and from the detected backends, so it
//! answers "what can this installation actually do?" rather than listing what the code
//! could do in principle.

use anyhow::Result;
use phoenix_config::Config;

/// The state of one capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeatureState {
    /// On in this configuration.
    Enabled,
    /// Off, but it can be turned on.
    Available,
    /// It cannot work here (a missing backend, a missing key).
    Unavailable,
    /// It does not apply to this platform.
    NotApplicable,
}

impl FeatureState {
    pub fn as_str(self) -> &'static str {
        match self {
            FeatureState::Enabled => "enabled",
            FeatureState::Available => "available",
            FeatureState::Unavailable => "unavailable",
            FeatureState::NotApplicable => "n/a",
        }
    }
}

/// One capability in the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feature {
    pub name: &'static str,
    pub state: FeatureState,
    /// The configuration key that controls the capability.
    pub control: &'static str,
    /// What the capability does and why it is in this state.
    pub note: String,
}

/// Build the report for a configuration.
pub fn report(config: &Config) -> Vec<Feature> {
    let mut features: Vec<Feature> = Vec::new();

    // The process sandbox.
    let capability = phoenix_sandbox::detect();
    let (state, note) = match config.security.process_sandbox {
        phoenix_core::ProcessSandboxMode::Disabled => (
            FeatureState::Available,
            format!(
                "the OS-enforced sandbox is off; the {} backend is {}",
                capability.backend.name(),
                if capability.available {
                    "available"
                } else {
                    "not available here"
                }
            ),
        ),
        phoenix_core::ProcessSandboxMode::TrustedLocal => (
            FeatureState::Enabled,
            "shell commands run with operator trust, not OS isolation".into(),
        ),
        phoenix_core::ProcessSandboxMode::OsEnforced => {
            if capability.available {
                (
                    FeatureState::Enabled,
                    format!(
                        "shell commands are contained by the {} backend",
                        capability.backend.name()
                    ),
                )
            } else {
                (
                    FeatureState::Unavailable,
                    capability
                        .reason
                        .clone()
                        .unwrap_or_else(|| "the OS sandbox backend is unavailable".into()),
                )
            }
        }
    };
    features.push(Feature {
        name: "sandbox",
        state,
        control: "security.process_sandbox",
        note,
    });

    // The shell tools.
    let shell_ready = config.security.allow_shell
        && !config.tools.shell_allowlist.is_empty()
        && !matches!(
            config.security.process_sandbox,
            phoenix_core::ProcessSandboxMode::Disabled
        );
    features.push(Feature {
        name: "shell",
        state: if shell_ready {
            FeatureState::Enabled
        } else {
            FeatureState::Available
        },
        control: "security.allow_shell",
        note: if shell_ready {
            format!(
                "{} allowlisted executable(s) may run",
                config.tools.shell_allowlist.len()
            )
        } else {
            "the shell needs security.allow_shell, an executable allowlist and a process mode"
                .into()
        },
    });

    // The memory tools.
    features.push(Feature {
        name: "memory",
        state: if config.memory.retrieval_enabled {
            FeatureState::Enabled
        } else {
            FeatureState::Available
        },
        control: "memory.retrieval_enabled",
        note: format!(
            "workspace memory with a {} byte context budget",
            config.memory.context_budget_bytes
        ),
    });

    // The hybrid half of memory retrieval.
    features.push(Feature {
        name: "memory.hybrid_search",
        state: if !config.memory.retrieval_enabled {
            FeatureState::Unavailable
        } else if config.memory.hybrid_search {
            FeatureState::Enabled
        } else {
            FeatureState::Available
        },
        control: "memory.hybrid_search",
        note: "the keyword index and the vector index are fused with reciprocal rank fusion".into(),
    });

    // The semantic half of memory retrieval.
    features.push(Feature {
        name: "memory.embeddings",
        state: if config.memory.embedding_provider.is_some() {
            FeatureState::Enabled
        } else if config.memory.local_embedder {
            FeatureState::Enabled
        } else {
            FeatureState::Unavailable
        },
        control: "memory.local_embedder",
        note: match &config.memory.embedding_provider {
            Some(provider) => format!("the {provider} embedding provider is configured"),
            None => "the built-in local embedder is in use".into(),
        },
    });

    // The forgetting curve.
    features.push(Feature {
        name: "memory.decay",
        state: if config.memory.decay_enabled {
            FeatureState::Enabled
        } else {
            FeatureState::Available
        },
        control: "memory.decay_enabled",
        note: "a record fades when it is not used; reinforcement resets the clock".into(),
    });

    // The consolidation pipeline.
    features.push(Feature {
        name: "memory.consolidation",
        state: if config.memory.consolidation_enabled {
            FeatureState::Enabled
        } else {
            FeatureState::Available
        },
        control: "memory.consolidation_enabled",
        note: "episodes are distilled into facts, duplicates are merged and old records expire"
            .into(),
    });

    // The skills loader.
    features.push(Feature {
        name: "skills",
        state: FeatureState::Available,
        control: "(no switch)",
        note: "SKILL.md files under the user and project skill directories are indexed".into(),
    });

    // The MCP client and server.
    let mcp_servers = config.tools.mcp_servers.len();
    features.push(Feature {
        name: "mcp",
        state: if mcp_servers > 0 {
            FeatureState::Enabled
        } else {
            FeatureState::Available
        },
        control: "tools.mcp_servers",
        note: if mcp_servers > 0 {
            format!("{mcp_servers} MCP server(s) configured; Phoenix also serves its own tools")
        } else {
            "no MCP server is configured; Phoenix can still serve its own tools".into()
        },
    });

    // Code Mode, where the model writes a program that calls the tools.
    features.push(Feature {
        name: "code_mode",
        state: match config.code_mode.mode.trim() {
            "full" => FeatureState::Enabled,
            "off" | "false" | "disabled" => FeatureState::Available,
            _ => FeatureState::Enabled,
        },
        control: "code_mode.mode",
        note: match config.code_mode.mode.trim() {
            "full" => "the model reaches the tool catalogue through a JavaScript program".into(),
            "off" | "false" | "disabled" => {
                "the model calls tools one at a time; Code Mode can be turned on".into()
            }
            other => format!(
                "Code Mode is `{other}`: the model may write a program that calls the tools"
            ),
        },
    });

    // The hooks.
    let hooks = config.tools.hooks.len();
    features.push(Feature {
        name: "hooks",
        state: if hooks > 0 {
            FeatureState::Enabled
        } else {
            FeatureState::Available
        },
        control: "tools.hooks",
        note: if hooks > 0 {
            format!("{hooks} hook(s) configured")
        } else {
            "pre/post tool and turn hooks can be configured".into()
        },
    });

    // The web search and the image generation.
    // `tools.web` is the current live web stack and also registers `web_search`;
    // keep the feature report aligned with the tool policy's legacy-compatible
    // `web.enabled || web_search` rule.
    let web_search_enabled = config.tools.web_search || config.tools.web;
    features.push(Feature {
        name: "web_search",
        state: if web_search_enabled {
            FeatureState::Enabled
        } else {
            FeatureState::Available
        },
        control: "tools.web_search or tools.web",
        note: if config.tools.web {
            format!("the live web stack ({} mode)", config.tools.web_search_mode)
        } else {
            format!("the {} backend", config.tools.web_search_backend)
        },
    });
    features.push(Feature {
        name: "image_generation",
        state: match (&config.tools.image_generation, &config.tools.image_model) {
            (true, Some(_model)) => FeatureState::Enabled,
            (true, None) => FeatureState::Unavailable,
            _ => FeatureState::Available,
        },
        control: "tools.image_generation",
        note: match (&config.tools.image_generation, &config.tools.image_model) {
            (true, Some(model)) => format!("the {model} model"),
            (true, None) => "no image model is configured".into(),
            _ => "off by default: it reaches a provider and costs money".into(),
        },
    });

    // The wall-clock scheduler.
    features.push(Feature {
        name: "scheduler",
        state: if config.scheduler.max_parallel_jobs > 0 {
            FeatureState::Enabled
        } else {
            FeatureState::Available
        },
        control: "scheduler.max_parallel_jobs",
        note: format!(
            "the scheduler ticks every {}s and runs at most {} job(s) at a time",
            config.scheduler.tick_seconds, config.scheduler.max_parallel_jobs
        ),
    });

    // The workspace directive files.
    let brain_root = phoenix_memory::brain::resolve_root(&config.brain.root);
    let brain_files = if brain_root.is_dir() {
        std::fs::read_dir(&brain_root)
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|entry| {
                        entry
                            .file_name()
                            .to_str()
                            .is_some_and(|name| name.ends_with(".md"))
                    })
                    .count()
            })
            .unwrap_or(0)
    } else {
        0
    };
    features.push(Feature {
        name: "brain",
        state: if !config.brain.enabled {
            FeatureState::Available
        } else if brain_files == 0 {
            FeatureState::Unavailable
        } else {
            FeatureState::Enabled
        },
        control: "brain.enabled",
        note: format!(
            "{} directive file(s) in {}",
            brain_files,
            brain_root.display()
        ),
    });

    // The slash-command catalog.
    let command_path = phoenix_memory::brain::resolve_root(&config.commands.path);
    features.push(Feature {
        name: "commands",
        state: if !config.commands.enabled {
            FeatureState::Available
        } else {
            FeatureState::Enabled
        },
        control: "commands.enabled",
        note: format!("the catalog is read from {}", command_path.display()),
    });

    // The tool tiering.
    features.push(Feature {
        name: "tool_tiering",
        state: if config.tools.lazy_tools {
            FeatureState::Enabled
        } else {
            FeatureState::Available
        },
        control: "tools.lazy_tools",
        note: if config.tools.lazy_tools {
            "only the core tool schemas are sent; the rest are found with `tool_search`".into()
        } else {
            "every tool schema is sent with every request".into()
        },
    });

    // The OTLP export.
    features.push(Feature {
        name: "otel",
        state: if config.observability.otlp_endpoint.trim().is_empty() {
            FeatureState::Available
        } else {
            FeatureState::Enabled
        },
        control: "observability.otlp_endpoint",
        note: if config.observability.otlp_endpoint.trim().is_empty() {
            "no OTLP endpoint is configured".into()
        } else {
            config.observability.otlp_endpoint.clone()
        },
    });

    // The compaction and the guardian.
    features.push(Feature {
        name: "compaction",
        state: if config.agent.compaction_threshold > 0 {
            FeatureState::Enabled
        } else {
            FeatureState::Available
        },
        control: "agent.compaction_threshold",
        note: format!(
            "the history is compacted above {} message(s), keeping {}",
            config.agent.compaction_threshold, config.agent.compaction_keep_recent
        ),
    });
    features.push(Feature {
        name: "context-archive",
        state: if config.agent.context_archive.enabled {
            FeatureState::Enabled
        } else {
            FeatureState::Available
        },
        control: "agent.context_archive.enabled",
        note: format!(
            "a window is archived every {} message(s), keeping {} window(s) and naming {} of them in the lineage; each window is bounded at {} byte(s)",
            config.agent.context_archive.window_span,
            config.agent.context_archive.max_windows,
            config.agent.context_archive.lineage_windows,
            config.agent.context_archive.max_window_bytes,
        ),
    });
    features.push(Feature {
        name: "guardian",
        state: if config.orchestrator.guardian {
            FeatureState::Enabled
        } else {
            FeatureState::Available
        },
        control: "orchestrator.guardian",
        note: "a guardian review must approve a scheduled task before it completes".into(),
    });

    // The collaboration mode and the subagent worker.
    features.push(Feature {
        name: "collaboration",
        state: FeatureState::Enabled,
        control: "orchestrator.collaboration",
        note: format!("the {} mode", config.orchestrator.collaboration),
    });
    features.push(Feature {
        name: "subagents",
        state: if config.orchestrator.enable_subagents {
            FeatureState::Enabled
        } else {
            FeatureState::Available
        },
        control: "orchestrator.enable_subagents",
        note: "the scheduled worker that runs the goal's tasks".into(),
    });

    // The automation scheduler.
    features.push(Feature {
        name: "automations",
        state: if config.automations.enabled {
            FeatureState::Enabled
        } else {
            FeatureState::Available
        },
        control: "automations.enabled",
        note: format!(
            "the scheduler wakes every {} second(s) and runs the automations that are due",
            config.automations.tick_seconds
        ),
    });

    features
}

/// Run `phoenix features`.
pub fn run(json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let features = report(&config);
    if json {
        let payload: Vec<_> = features
            .iter()
            .map(|feature| {
                serde_json::json!({
                    "name": feature.name,
                    "state": feature.state.as_str(),
                    "control": feature.control,
                    "note": feature.note,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    println!(
        "{:<18} {:<12} {:<28} {}",
        "FEATURE", "STATE", "CONTROL", "NOTE"
    );
    for feature in &features {
        println!(
            "{:<18} {:<12} {:<28} {}",
            feature.name,
            feature.state.as_str(),
            feature.control,
            feature.note
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_reflects_the_configuration() {
        let mut config = Config::default();
        assert!(report(&config).iter().any(
            |feature| feature.name == "web_search" && feature.state == FeatureState::Available
        ));
        config.tools.web_search = true;
        assert!(report(&config)
            .iter()
            .any(|feature| feature.name == "web_search" && feature.state == FeatureState::Enabled));
        config.tools.web_search = false;
        config.tools.web = true;
        let web_feature = report(&config)
            .into_iter()
            .find(|feature| feature.name == "web_search")
            .expect("web search feature is reported");
        assert_eq!(web_feature.state, FeatureState::Enabled);
        assert_eq!(web_feature.control, "tools.web_search or tools.web");
        assert!(web_feature.note.contains("live web stack"));
        config.tools.image_generation = true;
        assert!(
            report(&config)
                .iter()
                .any(|feature| feature.name == "image_generation"
                    && feature.state == FeatureState::Unavailable),
            "image generation without a model is unavailable"
        );
    }
}
