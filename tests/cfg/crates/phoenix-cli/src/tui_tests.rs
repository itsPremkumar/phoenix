// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\tui.rs
// original inline module name: tests

    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    #[test]
    fn slash_commands_do_not_reach_the_model() {
        let mut app = App::new("m".into());
        assert!(app.submit("/help").is_none());
        assert!(app.submit("/quit").is_none());
        assert!(app.should_quit);
        assert_eq!(app.submit("/nope"), None);
        assert_eq!(app.submit("hello"), Some("hello".to_string()));
    }

    #[test]
    fn the_model_command_switches_only_to_a_known_model() {
        let mut app = App::new("m".into());
        app.set_known_models(vec!["m".into(), "other".into()]);
        assert_eq!(app.submit("/model other"), None);
        assert_eq!(app.take_requested_model(), Some("other".into()));
        assert_eq!(app.model, "other");
        // An unknown name is refused and does not queue a switch.
        assert_eq!(app.submit("/model nope"), None);
        assert_eq!(app.take_requested_model(), None);
        assert_eq!(app.model, "other");
    }

    #[test]
    fn the_insights_command_requests_a_report_without_a_turn() {
        let mut app = App::new("m".into());
        assert!(app.submit("/help").is_none());
        assert!(app
            .rows
            .iter()
            .any(|row| matches!(row, Row::Notice(text) if text.contains("/insights"))));
        assert_eq!(app.submit("/insights"), None);
        assert_eq!(app.take_insights_request(), Some(None));
        assert_eq!(app.take_insights_request(), None);
        assert_eq!(app.submit("/insights run_123"), None);
        assert_eq!(app.take_insights_request(), Some(Some("run_123".into())));
        // The command never becomes a model turn.
        assert_eq!(app.submit("/insights"), None);
        assert!(app.take_insights_request().is_some());
    }

    #[test]
    fn a_pending_approval_is_reported_in_the_status_line() {
        let mut app = App::new("m".into());
        assert!(app.pending_approval.is_none());
        app.pending_approval = Some(PendingApproval {
            id: "apr_1".into(),
            tool: "shell_exec".into(),
            detail: "{}".into(),
        });
        let backend = TestBackend::new(80, 10);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| draw(frame, &app)).unwrap();
        let buffer = terminal.backend().buffer();
        let rendered: String = buffer.content().iter().map(|cell| cell.symbol()).collect();
        assert!(rendered.contains("shell_exec"));
