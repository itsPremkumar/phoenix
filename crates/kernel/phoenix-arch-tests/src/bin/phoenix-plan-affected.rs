//! `phoenix-plan-affected`: decide which packages a change can break.
//!
//! The binary exists so a CI workflow can ask the question without reimplementing it in
//! a shell script. It prints a JSON plan and exits non-zero when the plan is not
//! actionable, because an unclassified path is not a path that can be ignored.

use std::collections::{BTreeMap, BTreeSet};
use std::process::ExitCode;

use phoenix_arch_tests::{affected, boundaries, repo_root};

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let mut paths: Vec<String> = Vec::new();
    let mut allow_unclassified = false;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--paths-from" => {
                let Some(file) = arguments.next() else {
                    eprintln!("--paths-from needs a file");
                    return ExitCode::from(2);
                };
                match std::fs::read_to_string(&file) {
                    Ok(contents) => paths.extend(
                        contents
                            .lines()
                            .filter(|line| !line.trim().is_empty())
                            .map(|line| line.trim().to_string()),
                    ),
                    Err(error) => {
                        eprintln!("could not read {file}: {error}");
                        return ExitCode::from(2);
                    }
                }
            }
            "--allow-unclassified" => allow_unclassified = true,
            "--help" | "-h" => {
                println!("phoenix-plan-affected --paths-from <file> [--allow-unclassified]");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("unknown argument: {other}");
                return ExitCode::from(2);
            }
        }
    }

    let mut planner = affected::Planner::default();
    let edges = match boundaries::workspace_edges(
        &repo_root().join("crates"),
        &repo_root().join("Cargo.toml"),
    ) {
        Ok(edges) => edges,
        Err(error) => {
            eprintln!("could not read the workspace: {error}");
            return ExitCode::from(2);
        }
    };
    planner.packages = edges.keys().cloned().collect();
    let mut dependents: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (crate_name, dependencies) in &edges {
        for dependency in dependencies {
            dependents
                .entry(dependency.clone())
                .or_default()
                .insert(crate_name.clone());
        }
    }
    planner.dependents = dependents;

    let plan = affected::plan(&planner, &paths);
    let rendered = serde_json::to_string_pretty(&plan).unwrap_or_default();
    println!("{rendered}");

    if !plan.is_actionable() && !allow_unclassified {
        eprintln!("the affected-area planner could not classify these paths:");
        for path in &plan.unclassified {
            eprintln!("  {path}");
        }
        eprintln!(
            "An unclassified path is never safe to ignore. Add it to the planner, or \
             pass --allow-unclassified when widening on purpose."
        );
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}
