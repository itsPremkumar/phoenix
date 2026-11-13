//! `phoenix-arch-gates`: run the architecture ratchets G2–G6.
//!
//! The gates compare the workspace against committed baselines. A violation the
//! baseline does not know fails the run; reality that shrank is reported so the
//! baseline can be lowered. Updating the baselines is a deliberate act, so it is a
//! separate flag: `--update-baselines` records current reality, everything else
//! checks against it.

use std::collections::{BTreeMap, BTreeSet};
use std::process::ExitCode;

use phoenix_arch_tests::gates::{
    self, CompatCountBaseline, ConcernBaseline, EngineDepBaseline, SurrealFilesBaseline,
    SurrealVersionsBaseline, UnreachableCrateBaseline, UnusedDepsBaseline,
};
use phoenix_arch_tests::repo_root;

fn main() -> ExitCode {
    let update = std::env::args().any(|argument| argument == "--update-baselines");
    if std::env::args().any(|argument| argument == "--help" || argument == "-h") {
        println!("phoenix-arch-gates [--update-baselines]");
        println!("  default: check the workspace against the committed baselines");
        println!("  --update-baselines: record current reality into the baselines");
        return ExitCode::SUCCESS;
    }

    let root = repo_root();
    let members = match gates::workspace_members(&root.join("Cargo.toml")) {
        Ok(members) => members,
        Err(error) => {
            eprintln!("could not read the workspace members: {error}");
            return ExitCode::from(2);
        }
    };
    let workspace = match gates::workspace_dependencies(&root.join("Cargo.toml")) {
        Ok(workspace) => workspace,
        Err(error) => {
            eprintln!("could not read the workspace dependencies: {error}");
            return ExitCode::from(2);
        }
    };

    if update {
        return update_baselines(&root, &members, &workspace);
    }
    check_baselines(&root, &members, &workspace)
}

fn load_baseline<T: serde::de::DeserializeOwned>(
    path: &std::path::Path,
    name: &str,
) -> Result<T, ExitCode> {
    let contents = match std::fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) => {
            eprintln!(
                "could not read the {name} baseline at {}: {error}\nRun `cargo run -p phoenix-arch-tests --bin phoenix-arch-gates -- --update-baselines` once to record it.",
                path.display()
            );
            return Err(ExitCode::from(2));
        }
    };
    serde_json::from_str(&contents).map_err(|error| {
        eprintln!(
            "could not parse the {name} baseline at {}: {error}",
            path.display()
        );
        ExitCode::from(2)
    })
}

fn write_baseline<T: serde::Serialize>(path: &std::path::Path, baseline: &T) -> bool {
    let rendered = match serde_json::to_string_pretty(baseline) {
        Ok(rendered) => rendered,
        Err(error) => {
            eprintln!("could not render {}: {error}", path.display());
            return false;
        }
    };
    if let Err(error) = std::fs::write(path, rendered + "\n") {
        eprintln!("could not write {}: {error}", path.display());
        return false;
    }
    println!("updated {}", path.display());
    true
}

fn update_baselines(
    root: &std::path::Path,
    members: &[gates::Member],
    workspace: &BTreeMap<String, gates::WorkspaceDependency>,
) -> ExitCode {
    let baselines = gates::baselines_dir();
    if let Err(error) = std::fs::create_dir_all(&baselines) {
        eprintln!("could not create {}: {error}", baselines.display());
        return ExitCode::from(2);
    }

    let engine_deps = gates::engine_dep_crates(members, workspace);
    let baseline = EngineDepBaseline {
        crates: engine_deps.clone(),
    };
    if !write_baseline(&baselines.join("g2-engine-deps.json"), &baseline) {
        return ExitCode::from(2);
    }
    println!(
        "  G2: {} crates pull in the storage engine",
        engine_deps.len()
    );

    let files = gates::surreal_files(root, &gates::tree_crates(root));
    let total: usize = files.values().map(BTreeSet::len).sum();
    let baseline = SurrealFilesBaseline { files };
    if !write_baseline(&baselines.join("g3-surrealql-files.json"), &baseline) {
        return ExitCode::from(2);
    }
    println!("  G3: {total} files outside the storage provider touch Surreal");

    let unused = gates::unused_workspace_deps(root, members);
    let total: usize = unused.values().map(BTreeSet::len).sum();
    let baseline = UnusedDepsBaseline { unused };
    if !write_baseline(&baselines.join("g4-unused-workspace-deps.json"), &baseline) {
        return ExitCode::from(2);
    }
    println!("  G4: {total} declared workspace dependencies are unused");

    let requirements = gates::surrealdb_requirements(members, workspace);
    let baseline = SurrealVersionsBaseline { requirements };
    if !write_baseline(&baselines.join("g5-surrealdb-versions.json"), &baseline) {
        return ExitCode::from(2);
    }
    println!(
        "  G5: {} distinct surrealdb version requirement(s)",
        baseline.requirements.len()
    );

    let count = gates::count_compat_shims(&root.join("crates").join("compat"));
    let baseline = CompatCountBaseline { count };
    if !write_baseline(&baselines.join("g6-compat-shims.json"), &baseline) {
        return ExitCode::from(2);
    }
    println!("  G6: {count} compat shims");

    let owners = gates::concern_owners(root, &gates::tree_crates(root));
    let baseline = ConcernBaseline { owners };
    if !write_baseline(&baselines.join("g7-concern-owners.json"), &baseline) {
        return ExitCode::from(2);
    }
    println!(
        "  G7: {} concern(s), {} owning file(s) in total",
        baseline.owners.len(),
        baseline
            .owners
            .values()
            .map(|crates| crates.values().map(BTreeSet::len).sum::<usize>())
            .sum::<usize>()
    );

    let unreachable = gates::unreachable_crates(members);
    let baseline = UnreachableCrateBaseline {
        crates: unreachable.clone(),
    };
    if !write_baseline(&baselines.join("g8-unreachable-crates.json"), &baseline) {
        return ExitCode::from(2);
    }
    println!("  G8: {} crate(s) have no consumer", unreachable.len());

    // The shared names that still break their decision. Each collapse lowers this.
    let vocabulary = root.join(gates::VOCABULARY_MANIFEST);
    let Ok(decisions) = gates::vocabulary_decisions(&vocabulary) else {
        eprintln!("could not read the shared-vocabulary manifest");
        return ExitCode::from(2);
    };
    let current = gates::vocabulary_findings(root, &decisions);
    let baseline = gates::VocabularyBaseline {
        names: current.iter().map(|finding| finding.name.clone()).collect(),
    };
    if !write_baseline(&baselines.join("g12-shared-vocabulary.json"), &baseline) {
        return ExitCode::from(2);
    }
    println!(
        "  G12: {} shared name(s) still break their decision",
        baseline.names.len()
    );

    // The public symbols the bot crate publishes that nothing reaches.
    let reachability = gates::bot_reachability_findings(&root);
    let reachability_baseline = gates::BotReachabilityBaseline {
        names: reachability
            .iter()
            .map(|finding| finding.name.clone())
            .collect(),
    };
    if !write_baseline(
        &baselines.join("g15-bot-reachability.json"),
        &reachability_baseline,
    ) {
        return ExitCode::from(2);
    }
    println!(
        "  G15: {} public symbol(s) in the bot crate reach nothing",
        reachability_baseline.names.len()
    );

    // The second stores the tree still has. Each collapse lowers this.
    let stores = gates::concern_store_findings(&root);
    let store_baseline = gates::StoreBaseline {
        findings: stores.clone(),
    };
    if !write_baseline(&baselines.join("g18-concern-stores.json"), &store_baseline) {
        return ExitCode::from(2);
    }
    println!(
        "  G18: {} second store(s) for a concern",
        store_baseline.findings.len()
    );

    // The second vocabularies the tree still has. Each collapse lowers this.
    let vocabularies = gates::concern_vocabulary_findings(&root);
    let vocabulary_baseline = gates::VocabularyOfStoresBaseline {
        findings: vocabularies.clone(),
    };
    if !write_baseline(
        &baselines.join("g19-concern-vocabularies.json"),
        &vocabulary_baseline,
    ) {
        return ExitCode::from(2);
    }
    println!(
        "  G19: {} second state vocabulary(ies) for a concern",
        vocabulary_baseline.findings.len()
    );

    // The crate index is generated from the manifest, so it cannot go stale the
    // way a hand-written index does.
    let owners = root.join("crates").join("OWNERS.toml");
    match gates::declared_crates(&owners) {
        Ok(declared) => {
            if !write_crate_index(root, &declared) {
                return ExitCode::from(2);
            }
            println!("  the crate index is written from the manifest");
        }
        Err(error) => {
            eprintln!("could not read the owners manifest: {error}");
            return ExitCode::from(2);
        }
    }

    ExitCode::SUCCESS
}

/// Write the crate index from the owners manifest.
///
/// The index is a view, not a source: it is written from the manifest so that it
/// cannot disagree with it.
fn write_crate_index(
    root: &std::path::Path,
    declared: &[phoenix_arch_tests::gates::CrateDeclaration],
) -> bool {
    let mut out = String::from("# The crates\n\n");
    out.push_str("Generated from `crates/OWNERS.toml` by `phoenix-arch-gates --update-baselines`.\n");
    out.push_str("Do not edit it: the manifest is the source, and `phoenix crates` prints the\n");
    out.push_str("same thing for the running binary.\n\n");
    out.push_str("| Crate | Role | Status | Concern | Owner |\n");
    out.push_str("| --- | --- | --- | --- | --- |\n");
    let mut rows = declared.to_vec();
    rows.sort_by(|left, right| {
        left.role
            .cmp(&right.role)
            .then_with(|| left.concern.cmp(&right.concern))
            .then_with(|| left.name.cmp(&right.name))
    });
    for entry in &rows {
        let owner = if entry.owner == entry.name {
            "-".to_string()
        } else {
            entry.owner.clone()
        };
        out.push_str(&format!(
            "| `{}` | {} | {} | {} | {} |\n",
            entry.name, entry.role, entry.status, entry.concern, owner
        ));
    }
    let path = root.join("crates").join("CRATE_INDEX.md");
    if let Err(error) = std::fs::write(&path, out) {
        eprintln!("could not write {}: {error}", path.display());
        return false;
    }
    println!("updated {}", path.display());
    true
}

fn check_baselines(
    root: &std::path::Path,
    members: &[gates::Member],
    workspace: &BTreeMap<String, gates::WorkspaceDependency>,
) -> ExitCode {
    let baselines = gates::baselines_dir();
    let mut violations: Vec<String> = Vec::new();

    let engine_deps = gates::engine_dep_crates(members, workspace);
    let Ok(baseline) =
        load_baseline::<EngineDepBaseline>(&baselines.join("g2-engine-deps.json"), "G2")
    else {
        return ExitCode::from(2);
    };
    for finding in gates::engine_dep_findings(&baseline, &engine_deps) {
        violations.push(finding.to_string());
    }

    let files = gates::surreal_files(root, &gates::tree_crates(root));
    let Ok(baseline) =
        load_baseline::<SurrealFilesBaseline>(&baselines.join("g3-surrealql-files.json"), "G3")
    else {
        return ExitCode::from(2);
    };
    for finding in gates::surreal_file_findings(&baseline, &files) {
        violations.push(finding.to_string());
    }

    let unused = gates::unused_workspace_deps(root, members);
    let Ok(baseline) =
        load_baseline::<UnusedDepsBaseline>(&baselines.join("g4-unused-workspace-deps.json"), "G4")
    else {
        return ExitCode::from(2);
    };
    for finding in gates::unused_dep_findings(&baseline, &unused) {
        violations.push(finding.to_string());
    }

    let requirements = gates::surrealdb_requirements(members, workspace);
    let Ok(baseline) = load_baseline::<SurrealVersionsBaseline>(
        &baselines.join("g5-surrealdb-versions.json"),
        "G5",
    ) else {
        return ExitCode::from(2);
    };
    for finding in gates::surreal_version_findings(&baseline, &requirements) {
        violations.push(finding.to_string());
    }

    let count = gates::count_compat_shims(&root.join("crates").join("compat"));
    let Ok(baseline) =
        load_baseline::<CompatCountBaseline>(&baselines.join("g6-compat-shims.json"), "G6")
    else {
        return ExitCode::from(2);
    };
    if let Some(finding) = gates::compat_count_finding(&baseline, count) {
        violations.push(finding.to_string());
    }

    let owners = gates::concern_owners(root, &gates::tree_crates(root));
    let Ok(baseline) =
        load_baseline::<ConcernBaseline>(&baselines.join("g7-concern-owners.json"), "G7")
    else {
        return ExitCode::from(2);
    };
    for finding in gates::concern_findings(&baseline, &owners) {
        violations.push(finding.to_string());
    }

    let unreachable = gates::unreachable_crates(members);
    let Ok(baseline) = load_baseline::<UnreachableCrateBaseline>(
        &baselines.join("g8-unreachable-crates.json"),
        "G8",
    ) else {
        return ExitCode::from(2);
    };
    for finding in gates::unreachable_crate_findings(&baseline, &unreachable) {
        violations.push(finding.to_string());
    }
    // Every crate without a consumer has to be declared, with a reason. A crate
    // that nothing mounts is a feature that was written and never wired in;
    // deleting it loses that work, so the list is explicit.
    let manifest = root.join("crates").join("kernel").join("phoenix-arch-tests");
    match gates::declared_unwired(&manifest.join(gates::UNWIRED_MANIFEST)) {
        Ok(declared) => {
            for finding in gates::undeclared_unwired_findings(&unreachable, &declared) {
                violations.push(finding.to_string());
            }
        }
        Err(error) => {
            eprintln!("could not read the unwired-crate manifest: {error}");
            return ExitCode::from(2);
        }
    }

    // Every crate says what it is: a row in the owners manifest, with a role, a
    // status, a concern and an owner.
    let owners = root.join("crates").join("OWNERS.toml");
    match gates::declared_crates(&owners) {
        Ok(declared) => {
            for finding in gates::crate_declaration_findings(&root, &declared) {
                violations.push(finding.to_string());
            }
            for finding in gates::shadow_description_findings(&root, &declared) {
                violations.push(finding.to_string());
            }
        }
        Err(error) => {
            eprintln!("could not read the owners manifest: {error}");
            return ExitCode::from(2);
        }
    }

    // Every shared type name has a decision, and a `same` decision means only
    // the owner declares it. The baseline records the names that still break
    // theirs, so a collapse lowers it and a new copy fails.
    let vocabulary = root.join(gates::VOCABULARY_MANIFEST);
    let Ok(decisions) = gates::vocabulary_decisions(&vocabulary) else {
        eprintln!("could not read the shared-vocabulary manifest");
        return ExitCode::from(2);
    };
    let current = gates::vocabulary_findings(root, &decisions);
    let Ok(baseline) = load_baseline::<gates::VocabularyBaseline>(
        &baselines.join("g12-shared-vocabulary.json"),
        "G12",
    ) else {
        return ExitCode::from(2);
    };
    for finding in gates::vocabulary_new_findings(&baseline, &current) {
        violations.push(finding.to_string());
    }

    // The bot's vocabulary has one owner. Every word a bot is made of is
    // declared by exactly one crate, and a second copy of one is a second bot
    // that does not know it is a copy.
    for finding in gates::bot_vocabulary_findings(&root) {
        violations.push(finding.to_string());
    }

    // A bot's numbers are measurements. A constant standing in for one is a
    // number the operator cannot trust.
    for finding in gates::bot_fact_findings(&root) {
        violations.push(finding.to_string());
    }

    // Every capability the bot plugin advertises has a route behind it.
    for finding in gates::bot_capability_findings(&root) {
        violations.push(finding.to_string());
    }

    // One owner label. A store opened under one owner and asked for under
    // another makes the row invisible to the turn that asks for it.
    for finding in gates::owner_label_findings(&root) {
        violations.push(finding.to_string());
    }

    // The bot crate publishes nothing that nothing reaches. The baseline holds
    // the symbols that are still dead, and each removal takes one out.
    let reachability = gates::bot_reachability_findings(&root);
    let Ok(reachability_baseline) = load_baseline::<gates::BotReachabilityBaseline>(
        &baselines.join("g15-bot-reachability.json"),
        "G15",
    ) else {
        return ExitCode::from(2);
    };
    for finding in gates::bot_reachability_new_findings(&reachability_baseline, &reachability) {
        violations.push(finding.to_string());
    }

    // One store per concern. The schema's own fields say where a concern's data
    // lives; a second table with the same marker fields is a second store.
    let stores = gates::concern_store_findings(&root);
    let Ok(store_baseline) = load_baseline::<gates::StoreBaseline>(
        &baselines.join("g18-concern-stores.json"),
        "G18",
    ) else {
        return ExitCode::from(2);
    };
    // One vocabulary per concern. Two enums that both carry a concern's whole
    // state set are two vocabularies for one thing.
    let vocabularies = gates::concern_vocabulary_findings(&root);
    let Ok(vocabulary_baseline) = load_baseline::<gates::VocabularyOfStoresBaseline>(
        &baselines.join("g19-concern-vocabularies.json"),
        "G19",
    ) else {
        return ExitCode::from(2);
    };
    for finding in gates::concern_store_new_findings(&store_baseline, &stores) {
        violations.push(finding);
    }
    for finding in gates::concern_vocabulary_new_findings(&vocabulary_baseline, &vocabularies) {
        violations.push(finding);
    }
    for finding in gates::concern_store_new_findings(&store_baseline, &stores) {
        violations.push(finding);
    }
    for finding in gates::concern_vocabulary_new_findings(&vocabulary_baseline, &vocabularies) {
        violations.push(finding);
    }

    if violations.is_empty() {
        println!(
            "architecture gates G2-G8 green: no new violations across {} workspace members",
            members.len()
        );
        return ExitCode::SUCCESS;
    }
    eprintln!("new architecture gate violations ({}):", violations.len());
    for violation in &violations {
        eprintln!("  {violation}");
    }
    eprintln!(
        "A ratchet only forbids new violations. Fix the regression, or widen the \
         baseline deliberately with --update-baselines."
    );
    ExitCode::from(1)
}
