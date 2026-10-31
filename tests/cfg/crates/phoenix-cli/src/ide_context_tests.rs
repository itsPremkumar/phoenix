// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\ide_context.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_context_is_rendered_as_untrusted_reference_data() {
        let context = IdeContext {
            editor: "vscode".into(),
            workspace: Some(PathBuf::from("/work")),
            open_files: vec![IdeFile {
                path: PathBuf::from("/work/main.rs"),
                selection: Some("fn main() {}".into()),
            }],
            diagnostics: vec![IdeDiagnostic {
                path: PathBuf::from("/work/main.rs"),
                line: Some(12),
                message: "unused variable".into(),
            }],
