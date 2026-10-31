// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-letta\src\frontmatter.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn reads_a_v2_header() {
        let content = "---\nname: persona\ndescription: Who I am.\n---\nI am Phoenix.\n";
        let parsed = parse("persona.md", content, Format::V2);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert_eq!(parsed.frontmatter.name.as_deref(), Some("persona"));
        assert_eq!(parsed.frontmatter.description.as_deref(), Some("Who I am."));
        assert_eq!(parsed.body.trim(), "I am Phoenix.");
    }

    #[test]
    fn refuses_a_file_with_no_header() {
        let parsed = parse("persona.md", "I am Phoenix.\n", Format::V2);
        assert_eq!(parsed.errors.len(), 1);
        assert!(parsed.errors[0].contains("missing frontmatter"));
    }

    #[test]
    fn refuses_an_unknown_key() {
        let content = "---\nname: persona\ndescription: d\nlimit: 10\n---\nbody\n";
        let parsed = parse("persona.md", content, Format::V2);
        assert!(parsed.errors[0].contains("unknown frontmatter key 'limit'"));
    }

    #[test]
    fn refuses_a_missing_name() {
        let content = "---\ndescription: d\n---\nbody\n";
        let parsed = parse("persona.md", content, Format::V2);
        assert!(parsed.errors[0].contains("missing required field 'name'"));
    }

    #[test]
    fn refuses_a_duplicate_key() {
        let content = "---\nname: a\nname: b\ndescription: d\n---\nbody\n";
        let parsed = parse("persona.md", content, Format::V2);
        assert!(parsed.errors[0].contains("duplicate frontmatter key 'name'"));
    }

    #[test]
    fn the_index_carries_no_header() {
        let parsed = parse("MEMORY.md", "---\nname: x\n---\n", Format::V2);
        assert!(parsed.errors[0].contains("must not have frontmatter"));
    }

    #[test]
    fn a_read_only_file_cannot_be_changed() {
        let previous = "---\ndescription: d\nread_only: true\n---\nbody\n";
        let proposed = "---\ndescription: d\nread_only: false\n---\nother\n";
        let errors = validate_protected("persona.md", Some(previous), proposed, Format::Legacy);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("read_only and cannot be modified"));
    }

    #[test]
    fn read_only_cannot_be_set_by_the_agent() {
        let proposed = "---\ndescription: d\nread_only: true\n---\nbody\n";
        let errors = validate_protected("persona.md", None, proposed, Format::Legacy);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("cannot be set by the agent"));
    }
