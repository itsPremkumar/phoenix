// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-terminal-workspace\src\workspace_map.rs
// original inline module name: tests

    use super::{WorkspaceMapModel, WorkspaceSessionTile, WorkspaceSessionVisualState};

    #[test]
    fn add_session_grows_current_row_to_the_right() {
        let mut map = WorkspaceMapModel::new();
        map.add_session_to_current_workspace(WorkspaceSessionTile::new("fox"));
        map.add_session_to_current_workspace(WorkspaceSessionTile::new("bear"));
        map.add_session_to_current_workspace(WorkspaceSessionTile::new("owl"));

        let row = map.current_row().expect("current row");
        let ids: Vec<_> = row.sessions.iter().map(|t| t.session_id.as_str()).collect();
        assert_eq!(ids, vec!["fox", "bear", "owl"]);
        assert_eq!(row.focused_index(), Some(2));
    }

    #[test]
    fn inserting_after_refocusing_places_new_session_to_the_right_of_focus() {
        let mut map = WorkspaceMapModel::new();
        map.add_session_to_current_workspace(WorkspaceSessionTile::new("fox"));
        map.add_session_to_current_workspace(WorkspaceSessionTile::new("bear"));
        map.add_session_to_current_workspace(WorkspaceSessionTile::new("owl"));

        assert!(map.focus_session_in_workspace(0, 0));
        map.add_session_to_current_workspace(WorkspaceSessionTile::new("ibis"));

        let row = map.current_row().expect("current row");
        let ids: Vec<_> = row.sessions.iter().map(|t| t.session_id.as_str()).collect();
        assert_eq!(ids, vec!["fox", "ibis", "bear", "owl"]);
        assert_eq!(row.focused_index(), Some(1));
    }

    #[test]
    fn moving_between_workspaces_remembers_last_focus_per_workspace() {
        let mut map = WorkspaceMapModel::new();
        map.add_session_to_current_workspace(WorkspaceSessionTile::new("fox"));
        map.add_session_to_current_workspace(WorkspaceSessionTile::new("bear"));
        assert!(map.move_left());
        assert_eq!(
            map.current_row().and_then(|row| row.focused_index()),
            Some(0)
        );

        map.move_up();
        map.add_session_to_current_workspace(WorkspaceSessionTile::new("owl"));
        map.add_session_to_current_workspace(WorkspaceSessionTile::new("ibis"));
        assert!(map.move_left());
        assert_eq!(map.current_workspace(), 1);
        assert_eq!(
            map.current_row().and_then(|row| row.focused_index()),
            Some(0)
        );

        map.move_down();
        assert_eq!(map.current_workspace(), 0);
        assert_eq!(
            map.current_row().and_then(|row| row.focused_index()),
            Some(0)
        );

        map.move_up();
        assert_eq!(map.current_workspace(), 1);
        assert_eq!(
            map.current_row().and_then(|row| row.focused_index()),
            Some(0)
        );
    }

    #[test]
    fn visible_rows_only_include_populated_rows_and_current_workspace() {
        let mut map = WorkspaceMapModel::new();
        map.add_session_to_current_workspace(WorkspaceSessionTile::new("fox"));
        map.move_up();
        map.move_up();
        map.add_session_to_current_workspace(WorkspaceSessionTile::new("owl"));
        map.move_down();

        let rows = map.visible_rows(5);
        let workspaces: Vec<_> = rows.iter().map(|row| row.workspace).collect();
        assert_eq!(workspaces, vec![2, 1, 0]);
        assert!(rows.iter().any(|row| row.workspace == 1 && row.is_current));
        assert!(
            rows.iter()
                .find(|row| row.workspace == 1)
                .expect("current workspace row")
                .sessions
                .is_empty()
        );
    }

    #[test]
    fn session_tiles_preserve_visual_state() {
        let mut map = WorkspaceMapModel::new();
        map.add_session_to_current_workspace(WorkspaceSessionTile::with_state(
            "fox",
            WorkspaceSessionVisualState::Running,
        ));
        let row = map.current_row().expect("current row");
        assert_eq!(row.sessions[0].state, WorkspaceSessionVisualState::Running);
    }
