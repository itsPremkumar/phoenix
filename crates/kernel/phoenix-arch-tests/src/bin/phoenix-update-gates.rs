use std::collections::BTreeMap;
use std::process::ExitCode;

use phoenix_arch_tests::{composition, declarations_dir, panics, repo_root};

fn main() -> ExitCode {
    let crates_dir = repo_root().join("crates");

    let measured = composition::measure_crates(&crates_dir);
    let mut budget = composition::CompositionBudget {
        budgets: measured.clone(),
    };
    budget.budgets.remove("phoenix-arch-tests");
    let budget_path = declarations_dir().join("composition_budget.toml");
    let rendered = toml::to_string_pretty(&budget).unwrap_or_default();
    if let Err(error) = std::fs::write(&budget_path, rendered) {
        eprintln!("could not write {}: {error}", budget_path.display());
        return ExitCode::from(2);
    }
    println!("updated {}", budget_path.display());
    for (name, lines) in measured.iter().rev() {
        println!("  {name}: {lines}");
    }

    let counts = panics::measure_crates(&crates_dir);
    let baseline = panics::PanicBaseline { files: counts };
    let baseline_path = declarations_dir().join("no_panics_baseline.toml");
    let rendered = toml::to_string_pretty(&baseline).unwrap_or_default();
    if let Err(error) = std::fs::write(&baseline_path, rendered) {
        eprintln!("could not write {}: {error}", baseline_path.display());
        return ExitCode::from(2);
    }
    println!("updated {}", baseline_path.display());
    let total: u64 = baseline.files.values().sum();
    println!("  {total} panics across {} files", baseline.files.len());

    let _ = BTreeMap::<String, u64>::new();
    ExitCode::SUCCESS
}
