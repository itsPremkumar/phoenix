// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-office\src\layout.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_slug_is_lowercase_and_hyphenated() {
        assert_eq!(slugify("Ship The Release").unwrap(), "ship-the-release");
        assert_eq!(slugify("  Fix  the   bug ").unwrap(), "fix-the-bug");
        assert_eq!(slugify("feature/Thing").unwrap(), "feature-thing");
    }

    #[test]
    fn a_title_that_reduces_to_nothing_is_an_error() {
        assert!(slugify("!!!").is_err());
        assert!(slugify("   ").is_err());
    }

    #[test]
    fn an_over_long_slug_is_refused_rather_than_truncated() {
        let long = "a".repeat(MAX_SLUG_LENGTH + 1);
        assert!(slugify(&long).is_err());
    }

    #[test]
    fn the_layout_places_records_at_the_convention_paths() {
        let layout = OfficeLayout::new("/workspace");
        assert!(layout.open_dir().ends_with("projects/commitments/open"));
        assert!(layout
            .calibration_file()
            .ends_with("projects/commitments/calibration.md"));
        let path = layout.record_path(OPEN, "Ship the release").unwrap();
        assert!(path.ends_with("projects/commitments/open/ship-the-release.md"));
    }

    #[test]
    fn a_readiness_path_names_the_project_and_the_branch() {
        let layout = OfficeLayout::new("/workspace");
        let path = layout
            .readiness_path("nearai", "ironclaw", "feature/Thing")
            .unwrap();
        assert!(path.ends_with("projects/nearai-ironclaw/readiness/feature-thing.md"));
    }
