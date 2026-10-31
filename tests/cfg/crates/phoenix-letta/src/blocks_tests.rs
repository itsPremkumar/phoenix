// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-letta\src\blocks.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_key_is_derived_from_the_triple() {
        let first = block_key("owner", "workspace", "persona");
        let second = block_key("owner", "workspace", "persona");
        let third = block_key("owner", "workspace", "human");
        let fourth = block_key("other", "workspace", "persona");
        assert_eq!(first, second);
        assert_ne!(first, third);
        assert_ne!(first, fourth);
    }

    #[test]
    fn characters_are_counted_not_bytes() {
        assert_eq!(character_count("abc"), 3);
        assert_eq!(character_count("naïve"), 5);
        assert_eq!(character_count("🎉"), 1);
    }

    #[test]
    fn the_rendering_names_every_block() {
        let blocks = vec![MemoryBlock {
            label: "persona".into(),
            value: "I am Phoenix.".into(),
            description: "Who I am.".into(),
            limit: Some(100),
            read_only: true,
            version: 1,
            owner_id: "owner".into(),
            scope: "workspace".into(),
            metadata: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }];
        let rendered = render_blocks(&blocks);
        assert!(rendered.contains("## persona (read-only)"));
        assert!(rendered.contains("I am Phoenix."));
        assert!(rendered.contains("Who I am."));
    }

    #[test]
    fn no_blocks_render_to_nothing() {
        assert_eq!(render_blocks(&[]), "");
    }
