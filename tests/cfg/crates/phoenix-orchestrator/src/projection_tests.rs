// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\projection.rs
// original inline module name: tests

    use super::*;

    fn task(id: &str, title: &str, depends_on: &[&str]) -> PlanTask {
        PlanTask {
            id: id.to_string(),
            title: title.to_string(),
            depends_on: depends_on.iter().map(|value| value.to_string()).collect(),
            role: Some("coder".to_string()),
            acceptance: Some("the tests pass".to_string()),
        }
    }

    #[test]
    fn the_projection_measures_the_critical_path_and_the_width() {
        let tasks = vec![
            task("a", "read the sources", &[]),
            task("b", "read the tests", &[]),
            task("c", "write the fix", &["a", "b"]),
        ];
        let projection = PlanProjection::of(&tasks).unwrap();
        assert_eq!(projection.task_count, 3);
        assert_eq!(projection.depth, 2);
        assert_eq!(projection.width, 2);
        assert_eq!(projection.steps, 2);
        assert_eq!(
            projection.critical_path.last().map(String::as_str),
            Some("c")
        );
        assert!((projection.speedup - 1.5).abs() < f64::EPSILON);
    }

    #[test]
    fn a_plan_with_a_cycle_is_refused() {
        let tasks = vec![
            task("a", "read the sources", &["b"]),
            task("b", "read the tests", &["a"]),
        ];
        assert!(PlanProjection::of(&tasks).is_err());
    }

    #[test]
    fn a_task_without_acceptance_criteria_refuses_the_plan() {
        let mut without = task("a", "read the sources", &[]);
        without.acceptance = None;
        let findings = lint_plan(&[without], None);
        assert!(refuses(&findings));
        assert!(findings
            .iter()
            .any(|finding| finding.rule.contains("acceptable")));
    }

    #[test]
    fn a_vague_directive_warns_but_does_not_refuse() {
        let mut vague = task("a", "fix", &[]);
        vague.title = "fix".into();
        let findings = lint_plan(&[vague], None);
        assert!(!refuses(&findings));
        assert!(findings
            .iter()
            .any(|finding| finding.severity == LintSeverity::Warn));
    }

    #[test]
    fn two_tasks_with_the_same_directive_warn() {
        let findings = lint_plan(
            &[
                task("a", "read the sources carefully", &[]),
                task("b", "read the sources carefully", &[]),
            ],
            None,
        );
        assert!(findings
            .iter()
            .any(|finding| finding.message.contains("share the directive")));
    }
