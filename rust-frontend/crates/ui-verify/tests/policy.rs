//! Policy tests for the read-only guard and the hardcoded-value audit.

use std::path::{Path, PathBuf};

use ui_verify::hardcode::audit_source;
use ui_verify::readonly::{ReadonlyCheck, evaluate_status};

fn guarded_paths() -> Vec<String> {
    vec!["frontend".to_owned()]
}

fn patterns() -> Vec<String> {
    vec!["Color32::from_rgb".to_owned()]
}

#[test]
fn modified_reference_frontend_is_a_violation() {
    let check = evaluate_status(&guarded_paths(), " M frontend/src/App.tsx\n", "");
    assert!(
        matches!(check, ReadonlyCheck::Violations(ref files) if files == &["frontend/src/App.tsx"])
    );
}

#[test]
fn preexisting_change_in_baseline_is_not_a_violation() {
    let check = evaluate_status(
        &guarded_paths(),
        " M frontend/src/App.tsx\n",
        " M frontend/src/App.tsx\n",
    );
    assert_eq!(check, ReadonlyCheck::Clean);
}

#[test]
fn clean_status_passes() {
    assert_eq!(
        evaluate_status(&guarded_paths(), "", ""),
        ReadonlyCheck::Clean
    );
}

#[test]
fn entry_outside_guarded_paths_is_ignored() {
    let check = evaluate_status(
        &guarded_paths(),
        " M rust-frontend/crates/ui-core/src/lib.rs\n M frontend-other/x.ts\n",
        "",
    );
    assert_eq!(check, ReadonlyCheck::Clean);
}

#[test]
fn new_entry_after_baseline_is_a_violation() {
    let check = evaluate_status(
        &guarded_paths(),
        " M frontend/src/App.tsx\n?? frontend/src/new.ts\n",
        " M frontend/src/App.tsx\n",
    );
    assert!(
        matches!(check, ReadonlyCheck::Violations(ref files) if files == &["frontend/src/new.ts"])
    );
}

#[test]
fn renamed_entry_is_compared_by_destination() {
    let status = "R  frontend/src/old.tsx -> frontend/src/new.tsx\n";
    assert_eq!(
        evaluate_status(&guarded_paths(), status, status),
        ReadonlyCheck::Clean
    );
    let check = evaluate_status(&guarded_paths(), status, "");
    assert!(
        matches!(check, ReadonlyCheck::Violations(ref files) if files == &["frontend/src/new.tsx"])
    );
}

#[test]
fn arrow_in_path_without_rename_status_is_kept() {
    let check = evaluate_status(&guarded_paths(), "?? frontend/a -> b.ts\n", "");
    assert!(
        matches!(check, ReadonlyCheck::Violations(ref files) if files == &["frontend/a -> b.ts"])
    );
}

#[test]
fn banned_color_literal_is_found() {
    let findings = audit_source(
        Path::new("view.rs"),
        "let c = Color32::from_rgb(1,2,3);",
        &patterns(),
        &[],
    );
    assert_eq!(findings.len(), 1);
    if let Some(finding) = findings.first() {
        assert_eq!(finding.line, 1);
        assert_eq!(finding.pattern, "Color32::from_rgb");
        assert_eq!(finding.path, PathBuf::from("view.rs"));
    }
}

#[test]
fn findings_report_one_based_line_numbers() {
    let source = "fn a() {}\nfn b() {}\nlet c = Color32::from_rgb(1, 2, 3);\n";
    let findings = audit_source(Path::new("view.rs"), source, &patterns(), &[]);
    assert_eq!(findings.len(), 1);
    if let Some(finding) = findings.first() {
        assert_eq!(finding.line, 3);
    }
}

#[test]
fn allowlisted_path_is_skipped() {
    let findings = audit_source(
        Path::new("tokens_fixture.rs"),
        "Color32::from_rgb(1,2,3)",
        &patterns(),
        &["tokens_fixture.rs".to_owned()],
    );
    assert_eq!(findings, Vec::new());
}

#[test]
fn allow_prefix_covers_nested_paths() {
    let findings = audit_source(
        Path::new("src/generated/view.rs"),
        "Color32::from_rgb(1,2,3)",
        &patterns(),
        &["src/generated".to_owned()],
    );
    assert_eq!(findings, Vec::new());
}

#[test]
fn new_change_in_temporary_git_fixture_is_a_violation() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = std::env::temp_dir().join(format!(
        "phoenix-readonly-fixture-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let guarded = fixture.join("guarded");
    std::fs::create_dir_all(&guarded)?;
    std::fs::write(guarded.join("file.txt"), "original")?;
    run_git(&fixture, &["init", "--quiet"])?;
    run_git(&fixture, &["add", "."])?;
    run_git(
        &fixture,
        &[
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "user.name=fixture",
            "commit",
            "-m",
            "baseline",
            "--quiet",
        ],
    )?;
    std::fs::write(guarded.join("preexisting.txt"), "operator work")?;
    let baseline = run_git(&fixture, &["status", "--porcelain"])?;
    std::fs::write(guarded.join("file.txt"), "changed")?;
    let porcelain = run_git(&fixture, &["status", "--porcelain"])?;
    let check = evaluate_status(&["guarded".to_owned()], &porcelain, &baseline);
    std::fs::remove_dir_all(&fixture)?;
    assert!(
        matches!(check, ReadonlyCheck::Violations(ref files) if files == &["guarded/file.txt"])
    );
    Ok(())
}

fn run_git(dir: &Path, args: &[&str]) -> Result<String, Box<dyn std::error::Error>> {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()?;
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?)
}
