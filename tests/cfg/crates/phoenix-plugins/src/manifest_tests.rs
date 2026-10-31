// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-plugins\src\manifest.rs
// original inline module name: tests

    use super::*;

    fn write_manifest(directory: &Path, body: &str) {
        std::fs::create_dir_all(directory).unwrap();
        std::fs::write(directory.join(MANIFEST_FILE), body).unwrap();
    }

    /// Write a plugin whose directory is named after its id, as a real plugin directory is.
    fn write_plugin(root: &Path, id: &str, body: &str) -> std::path::PathBuf {
        let directory = root.join(id);
        write_manifest(&directory, body);
        directory.join(MANIFEST_FILE)
    }

    #[test]
    fn a_valid_manifest_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_plugin(
            dir.path(),
            "demo",
            r#"
id = "demo"
version = "1.0.0"
description = "A demo plugin."
command = "demo-server"

[[tools]]
name = "demo_tool"
description = "Does a demo thing."
"#,
        );
        let manifest = load_manifest(&path).unwrap();
        assert_eq!(manifest.id, "demo");
        assert_eq!(manifest.tools.len(), 1);
        assert_eq!(manifest.tools[0].name, "demo_tool");
        assert!(manifest.dependencies.is_empty());
    }

    #[test]
    fn external_manifest_dependencies_are_optional_and_validated() {
        let dir = tempfile::tempdir().unwrap();
        let valid = write_plugin(
            dir.path(),
            "consumer",
            r#"
id = "consumer"
version = "1.0.0"
command = "demo-server"
dependencies = ["demo.provider"]
"#,
        );
        let manifest = load_manifest(&valid).unwrap();
        assert_eq!(manifest.dependencies, vec!["demo.provider".to_string()]);

        for (directory, id, dependencies) in [
            ("self_dep", "self_dep", "[\"self_dep\"]"),
            ("dup_dep", "dup_dep", "[\"demo.provider\", \"demo.provider\"]"),
            ("bad_dep", "bad_dep", "[\"../provider\"]"),
        ] {
            let path = write_plugin(
                dir.path(),
                directory,
                &format!(
                    "id = {id:?}\nversion = \"1.0.0\"\ncommand = \"demo-server\"\ndependencies = {dependencies}\n"
                ),
            );
            assert!(matches!(
                load_manifest(&path),
                Err(ManifestError::InvalidDependency(_))
            ));
        }
