// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\operations\portable.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_bundle_serializes_round_trip() {
        let bundle = MemoryBundle {
            version: BUNDLE_VERSION,
            owner_id: "o".into(),
            scope: "s".into(),
            exported_at: "2026-01-01T00:00:00Z".into(),
            graph: crate::types::GraphSnapshot::default(),
            skills: vec![],
            hierarchy: vec![],
            profiles: vec![],
            reflections: vec![],
            unknowns: vec![],
        };
        let json = serde_json::to_string(&bundle).expect("serializes");
        let back: MemoryBundle = serde_json::from_str(&json).expect("parses");
        assert_eq!(back.version, BUNDLE_VERSION);
        assert!(back.graph.nodes.is_empty());
    }

    #[test]
    fn the_import_report_counts_skip_and_import() {
        let mut report = ImportReport::default();
        report.skipped += 1;
        report.imported += 2;
        assert_eq!(report.skipped, 1);
        assert_eq!(report.imported, 2);
    }
