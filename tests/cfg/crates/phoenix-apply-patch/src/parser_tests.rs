// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-apply-patch\src\parser.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn parses_add_delete_and_update_hunks() {
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Add File: path/add.py\n",
            "+abc\n",
            "+def\n",
            "*** Delete File: path/delete.py\n",
            "*** Update File: path/update.py\n",
            "*** Move to: path/update2.py\n",
            "@@ def f():\n",
            "-    pass\n",
            "+    return 123\n",
            "*** End Patch"
        );
        let parsed = parse_patch(patch).unwrap();
        assert_eq!(
            parsed.hunks,
            vec![
                Hunk::AddFile {
                    path: "path/add.py".into(),
                    contents: "abc\ndef\n".into(),
                },
                Hunk::DeleteFile {
                    path: "path/delete.py".into(),
                },
                Hunk::UpdateFile {
                    path: "path/update.py".into(),
                    move_path: Some("path/update2.py".into()),
                    chunks: vec![UpdateFileChunk {
                        change_context: Some("def f():".into()),
                        old_lines: vec!["    pass".into()],
                        new_lines: vec!["    return 123".into()],
                        context_line_indices: vec![],
                        is_end_of_file: false,
                    }],
                },
            ]
        );
