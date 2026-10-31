// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\repo_map.rs
// original inline module name: tests

    use super::*;
    use tempfile::tempdir;

    fn write(root: &Path, path: &str, content: &str) {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, content).unwrap();
    }

    #[test]
    fn the_imports_of_each_language_are_read() {
        let rust = extract_imports(
            "use crate::quality::check_plan;\nmod helpers;\n",
            Language::Rust,
        );
        assert!(rust.contains(&"crate::quality::check_plan".to_string()));
        assert!(rust.contains(&"mod:helpers".to_string()));

        let python = extract_imports("from a.b import c\nimport d.e\n", Language::Python);
        assert!(python.contains(&"a.b".to_string()));
        assert!(python.contains(&"d.e".to_string()));

        let script = extract_imports(
            "import { a } from './a.js';\nconst b = require('./b');\n",
            Language::JavaScript,
        );
        assert!(script.contains(&"./a.js".to_string()));
        assert!(script.contains(&"./b".to_string()));

        let go = extract_imports("import \"fmt\"\n", Language::Go);
        assert!(go.contains(&"fmt".to_string()));
    }

    #[test]
    fn a_comment_is_not_read_as_an_import() {
        let imports = extract_imports("// use crate::nope::Nope;\n", Language::Rust);
        assert!(imports.is_empty());
    }

    #[test]
    fn the_map_resolves_the_dependencies_of_a_workspace() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        write(root, "crates/a/src/lib.rs", "use crate::b::thing;\n");
        write(root, "crates/a/src/b.rs", "pub fn thing() {}\n");
        write(root, "crates/b/src/lib.rs", "pub fn other() {}\n");
        let map = build(root, &[root.to_path_buf()], &MapLimits::default()).unwrap();
        assert_eq!(map.nodes.len(), 3);
        let a = map
            .nodes
            .iter()
            .find(|node| node.path == "crates/a/src/lib.rs")
            .unwrap();
        assert_eq!(a.depends_on, vec!["crates/a/src/b.rs".to_string()]);
    }

    #[test]
    fn a_cycle_is_reported() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        write(root, "a.rs", "use crate::b::thing;\n");
        write(root, "b.rs", "use crate::a::thing;\n");
        let map = build(root, &[root.to_path_buf()], &MapLimits::default()).unwrap();
        assert_eq!(map.cycles.len(), 1);
        assert_eq!(map.cycles[0], vec!["a.rs".to_string(), "b.rs".to_string()]);
    }

    #[test]
    fn an_import_that_names_nothing_in_the_map_is_external() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        write(root, "a.rs", "use serde::Serialize;\n");
        let map = build(root, &[root.to_path_buf()], &MapLimits::default()).unwrap();
        assert_eq!(map.external.len(), 1);
        assert_eq!(map.external[0].1, "serde::Serialize");
    }
