// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\code_index.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_rust_symbol_carries_its_documentation_and_position() {
        let content = "//! A crate.\n\n/// The answer.\npub fn answer() -> u32 {\n    42\n}\n";
        let symbols = extract(content, "src/lib.rs");
        assert_eq!(symbols.len(), 1);
        assert_eq!(symbols[0].name, "answer");
        assert_eq!(symbols[0].kind, SymbolKind::Function);
        assert_eq!(symbols[0].line, 4);
        assert_eq!(symbols[0].doc.as_deref(), Some("The answer."));
        // The body is never part of the record.
        assert!(!symbols[0].signature.contains("42"));
    }

    #[test]
    fn a_python_symbol_is_found() {
        let content = "def greet(name):\n    return name\n\n\nclass Bot:\n    pass\n";
        let symbols = extract(content, "bot.py");
        assert_eq!(symbols.len(), 2);
        assert_eq!(symbols[0].name, "greet");
        assert_eq!(symbols[0].kind, SymbolKind::Function);
        assert_eq!(symbols[1].name, "Bot");
        assert_eq!(symbols[1].kind, SymbolKind::Class);
    }

    #[test]
    fn a_typescript_symbol_is_found() {
        let content = "export function run(): void {}\nexport class Service {}\n";
        let symbols = extract(content, "app.ts");
        assert_eq!(symbols.len(), 2);
        assert_eq!(symbols[0].name, "run");
        assert_eq!(symbols[1].kind, SymbolKind::Class);
    }

    #[test]
    fn a_query_matches_the_name_the_path_and_the_documentation() {
        let content = "/// The store.\npub fn store() {}\n";
        let symbols = extract(content, "src/store.rs");
        assert!(matches_query(&symbols[0], "store"));
        assert!(matches_query(&symbols[0], "the store"));
        assert!(!matches_query(&symbols[0], "nothing"));
    }

    #[test]
    fn the_index_skips_the_build_directories() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("target")).unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("target/lib.rs"), "pub fn built() {}\n").unwrap();
        std::fs::write(dir.path().join("src/lib.rs"), "pub fn real() {}\n").unwrap();
        let limits = IndexLimits::default();
        let symbols = query(dir.path(), &[dir.path().to_path_buf()], "", None, &limits).unwrap();
        assert_eq!(symbols.len(), 1);
        assert_eq!(symbols[0].name, "real");
    }

    #[test]
    fn a_canonical_root_is_indexed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("src/lib.rs"),
            "/// The answer.\npub fn answer() -> u32 {\n    42\n}\n",
        )
        .unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let limits = IndexLimits::default();
        let symbols = query(&root, &[root.clone()], "answer", None, &limits).unwrap();
        assert_eq!(symbols.len(), 1, "{symbols:?}");
    }
