// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\skill.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_frontmatter_is_split_from_the_body() {
        let raw =
            "---\nname: release\ndescription: cut a release\n---\n\nStep one.\nStep two.\n".into();
        let document = SkillDocument::parse(PathBuf::from("release/SKILL.md"), raw).unwrap();
        assert_eq!(document.name, "release");
        assert_eq!(document.description, "cut a release");
        assert_eq!(document.body, "Step one.\nStep two.");
        assert!(document.frontmatter.contains("name: release"));
    }

    #[test]
    fn a_quoted_description_is_unquoted() {
        let raw = "---\nname: 'release'\ndescription: \"cut a release\"\n---\n\nbody".into();
        let document = SkillDocument::parse(PathBuf::from("s/SKILL.md"), raw).unwrap();
        assert_eq!(document.name, "release");
        assert_eq!(document.description, "cut a release");
    }

    #[test]
    fn a_skill_without_frontmatter_is_rejected() {
        let raw = "no frontmatter here".into();
        let error = SkillDocument::parse(PathBuf::from("s/SKILL.md"), raw).unwrap_err();
        assert!(matches!(error, SkillParseError::MissingFrontmatter));
    }

    #[test]
    fn a_skill_without_a_name_is_rejected() {
        let raw = "---\ndescription: x\n---\n\nbody".into();
        let error = SkillDocument::parse(PathBuf::from("s/SKILL.md"), raw).unwrap_err();
        assert!(matches!(error, SkillParseError::MissingName));
    }

    #[test]
    fn reassembly_preserves_the_frontmatter() {
        let raw = "---\nname: release\ndescription: cut a release\n---\n\nold body".into();
        let document = SkillDocument::parse(PathBuf::from("s/SKILL.md"), raw).unwrap();
        let reassembled = document.reassemble("new body");
        assert!(reassembled.contains("name: release"));
        assert!(reassembled.contains("new body"));
        assert!(!reassembled.contains("old body"));
    }

    #[test]
    fn a_traversing_skill_name_is_refused() {
        for name in ["../etc/passwd", "a/b", "..", ".", "a\\b"] {
            assert!(
                validate_skill_name(name).is_err(),
                "`{name}` should be refused"
            );
        }
