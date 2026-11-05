//! `SpreadSheetSwarm` (`swarms/structs/spreadsheet_swarm.py` port): runs all
//! agents concurrently across loops and appends one CSV row per execution with
//! the swarms column contract: `Run ID, Agent Name, Task, Result, Timestamp`.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::structures::util::run_bounded;
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{generate_id, OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::Value;
use std::sync::Arc;

/// CSV metadata logger.
pub struct SpreadSheetSwarm {
    ctx: SwarmContext,
    name: String,
    agents: Vec<Arc<SwarmAgent>>,
    max_loops: usize,
    save_file_path: Option<String>,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

/// One CSV row.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SheetRow {
    pub run_id: String,
    pub agent_name: String,
    pub task: String,
    pub result: String,
    pub timestamp: String,
}

/// Minimal CSV escaping (RFC 4180): quote fields containing commas, quotes, or newlines.
pub fn csv_field(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\n') || value.contains('\r') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

impl SpreadSheetSwarm {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        agents: Vec<Arc<SwarmAgent>>,
        max_loops: usize,
        save_file_path: Option<String>,
        output_type: OutputType,
    ) -> Result<Self> {
        if agents.is_empty() {
            return Err(SwarmsError::invalid("SpreadSheetSwarm requires agents"));
        }
        Ok(Self {
            ctx,
            name: name.into(),
            agents,
            max_loops: max_loops.max(1),
            save_file_path,
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        })
    }

    /// Persist rows to the CSV file (header written once).
    pub async fn export_csv(&self, rows: &[SheetRow], path: &str) -> Result<()> {
        use tokio::io::AsyncWriteExt;
        let write_header = !tokio::fs::try_exists(path).await.unwrap_or(false);
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .await
            .map_err(SwarmsError::Io)?;
        if write_header {
            file.write_all(b"Run ID,Agent Name,Task,Result,Timestamp\n")
                .await
                .map_err(SwarmsError::Io)?;
        }
        for row in rows {
            let line = format!(
                "{},{},{},{},{}\n",
                csv_field(&row.run_id),
                csv_field(&row.agent_name),
                csv_field(&row.task),
                csv_field(&row.result),
                csv_field(&row.timestamp),
            );
            file.write_all(line.as_bytes())
                .await
                .map_err(SwarmsError::Io)?;
        }
        Ok(())
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::SpreadSheetSwarm, &self.name, task)
            .await;
        let result = self.execute(task, run_id.as_deref()).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str, run_id: Option<&str>) -> Result<Value> {
        let sheet_run_id = run_id.unwrap_or(&generate_id("run")).to_owned();
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let mut rows: Vec<SheetRow> = Vec::new();
        for _loop_count in 0..self.max_loops {
            let jobs: Vec<_> =
                self.agents
                    .iter()
                    .cloned()
                    .map(|agent| {
                        let conversation = conversation.clone();
                        let _task = task.to_owned();
                        async move {
                            let answer = agent
                                .run_shared(&conversation, None, None)
                                .await
                                .map_err(|e| SwarmsError::Agent {
                                    agent: agent.name.clone(),
                                    message: e.to_string(),
                                })?;
                            Ok::<_, SwarmsError>((agent.name.clone(), answer))
                        }
                    })
                    .collect();
            let results = run_bounded(jobs, self.ctx.max_workers).await;
            for result in results {
                let (name, answer) = result?;
                conversation.add(&name, answer.clone(), None, None);
                rows.push(SheetRow {
                    run_id: sheet_run_id.clone(),
                    agent_name: name,
                    task: task.to_owned(),
                    result: answer,
                    timestamp: chrono::Utc::now().to_rfc3339(),
                });
            }
        }
        if let Some(path) = &self.save_file_path {
            self.export_csv(&rows, path).await?;
        }
        Ok(serde_json::json!({
            "run_id": sheet_run_id,
            "rows": rows,
        }))
    }
}

impl_structure!(SpreadSheetSwarm, SwarmType::SpreadSheetSwarm);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;
    use crate::swarms::structures::SwarmStructure as _;

    #[tokio::test]
    async fn csv_rows_written() {
        let make = |name: &str| {
            let answer = format!("{name} result");
            Arc::new(SwarmAgent::new(
                name,
                Arc::new(ScriptedLlm::from_texts(vec![answer.as_str()])),
            ))
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sheet.csv").to_string_lossy().to_string();
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let swarm = SpreadSheetSwarm::new(
            ctx,
            "sheet",
            vec![make("a"), make("b")],
            2,
            Some(path.clone()),
            OutputType::Dict,
        )
        .unwrap();
        let out = swarm.run("task").await.unwrap();
        assert_eq!(out["rows"].as_array().unwrap().len(), 4); // 2 agents * 2 loops
        let csv = std::fs::read_to_string(&path).unwrap();
        assert!(csv.starts_with("Run ID,Agent Name,Task,Result,Timestamp"));
        assert_eq!(csv.lines().count(), 5); // header + 4 rows
    }

    #[test]
    fn csv_escaping() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("has,comma"), "\"has,comma\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
    }
}
