// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-terminal-workspace\src\workspace_map_widget.rs
// original inline module name: tests

    use super::{compute_workspace_tile_placements, render_workspace_map};
    use crate::workspace_map::{
        VisibleWorkspaceRow, WorkspaceSessionTile, WorkspaceSessionVisualState,
    };
    use ratatui::{buffer::Buffer, layout::Rect};

    fn row(
        workspace: i32,
        is_current: bool,
        focused_index: Option<usize>,
        sessions: Vec<WorkspaceSessionTile>,
    ) -> VisibleWorkspaceRow {
        VisibleWorkspaceRow {
            workspace,
            is_current,
            focused_index,
            sessions,
        }
    }

    #[test]
    fn placements_center_rows_and_preserve_order() {
        let rows = vec![row(
            0,
            true,
            Some(1),
            vec![
                WorkspaceSessionTile::new("fox"),
                WorkspaceSessionTile::new("bear"),
                WorkspaceSessionTile::new("owl"),
            ],
        )];
        let placements = compute_workspace_tile_placements(Rect::new(0, 0, 40, 8), &rows);
        assert_eq!(placements.len(), 3);
        assert!(placements[0].rect.x < placements[1].rect.x);
        assert!(placements[1].rect.x < placements[2].rect.x);
        assert!(placements[1].focused);
    }

    #[test]
    fn render_workspace_map_uses_square_for_focused_tile() {
        let rows = vec![row(
            0,
            true,
            Some(0),
            vec![WorkspaceSessionTile::new("fox")],
        )];
        let mut buf = Buffer::empty(Rect::new(0, 0, 20, 6));
        render_workspace_map(&mut buf, Rect::new(0, 0, 20, 6), &rows, 0);

        let symbols: String = buf
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<Vec<_>>()
            .join("");
        assert!(symbols.contains("■"));
    }

    #[test]
    fn render_workspace_map_colors_completed_tiles_green() {
        let rows = vec![row(
            0,
            true,
            Some(0),
            vec![WorkspaceSessionTile::with_state(
                "fox",
                WorkspaceSessionVisualState::Completed,
            )],
        )];
        let mut buf = Buffer::empty(Rect::new(0, 0, 20, 6));
        render_workspace_map(&mut buf, Rect::new(0, 0, 20, 6), &rows, 0);

        let has_greenish_fg = buf.content().iter().any(|cell| {
            matches!(cell.style().fg, Some(ratatui::style::Color::Rgb(r, g, b)) if g > r && g > b)
        });
        assert!(has_greenish_fg);
    }

    #[test]
    fn running_tile_uses_spinner_frames() {
        let rows = vec![row(
            0,
            true,
            Some(0),
            vec![WorkspaceSessionTile::with_state(
                "fox",
                WorkspaceSessionVisualState::Running,
            )],
        )];
        let mut buf_a = Buffer::empty(Rect::new(0, 0, 20, 6));
        render_workspace_map(&mut buf_a, Rect::new(0, 0, 20, 6), &rows, 0);
        let mut buf_b = Buffer::empty(Rect::new(0, 0, 20, 6));
        render_workspace_map(&mut buf_b, Rect::new(0, 0, 20, 6), &rows, 1);

        let symbols_a: String = buf_a
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<Vec<_>>()
            .join("");
        let symbols_b: String = buf_b
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<Vec<_>>()
            .join("");
        assert_ne!(symbols_a, symbols_b);
    }

    #[test]
    fn placements_clip_when_area_is_narrower_than_full_row() {
        let rows = vec![row(
            0,
            true,
            Some(0),
            vec![
                WorkspaceSessionTile::new("fox"),
                WorkspaceSessionTile::new("bear"),
                WorkspaceSessionTile::new("owl"),
            ],
        )];
        let area = Rect::new(0, 0, 12, 6);
        let placements = compute_workspace_tile_placements(area, &rows);
        assert!(!placements.is_empty());
        let right = area.x + area.width;
        assert!(placements.iter().all(|placement| placement.rect.x < right));
        assert!(
            placements
                .iter()
                .all(|placement| placement.rect.x + placement.rect.width <= right)
        );
    }
