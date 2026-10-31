// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-letta\src\git.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_repository_is_created_with_a_commit() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let repository = directory.path().join("memory");
        init(&repository).expect("the repository is created");
        assert!(is_repository(&repository));
        let commits = log(&repository, 10).expect("the history is readable");
        assert_eq!(commits.len(), 1);
    }

    #[test]
    fn a_change_is_committed_and_the_history_grows() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let repository = directory.path().join("memory");
        init(&repository).expect("the repository is created");

        std::fs::write(repository.join("persona.md"), "I am Phoenix.")
            .expect("the file is written");
        let revision = commit(&repository, "Add a persona", "agent")
            .expect("the commit succeeds")
            .expect("there was something to commit");
        assert_eq!(revision.len(), 40);

        let commits = log(&repository, 10).expect("the history is readable");
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].message, "Add a persona");
        assert_eq!(commits[0].author, "agent");
    }

    #[test]
    fn nothing_to_commit_is_not_a_failure() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let repository = directory.path().join("memory");
        init(&repository).expect("the repository is created");
        let outcome = commit(&repository, "Nothing", "agent").expect("the command succeeds");
        assert!(outcome.is_none());
    }

    #[test]
    fn a_changed_file_is_reported() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let repository = directory.path().join("memory");
        init(&repository).expect("the repository is created");
        std::fs::write(repository.join("persona.md"), "I am Phoenix.")
            .expect("the file is written");
        let paths = changed_paths(&repository).expect("the status is readable");
        assert!(paths.iter().any(|path| path.contains("persona.md")));
    }

    #[test]
    fn a_failing_command_is_an_error() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let error =
            run_checked(directory.path(), &["rev-parse", "HEAD"]).expect_err("the command fails");
        assert!(error.to_string().contains("git rev-parse HEAD"));
    }
