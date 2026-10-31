// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-documents\src\generate.rs
// original inline module name: tests

    use super::*;

    fn temp_path(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-documents-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir.join(name)
    }

    fn spec() -> DocumentSpec {
        DocumentSpec::new("Q3 sales")
            .with(Section::Heading {
                text: "Summary".into(),
            })
            .with(Section::Paragraph {
                text: "Revenue grew 12%.".into(),
            })
            .with(Section::Bullets {
                items: vec!["EMEA up".into(), "AMER flat".into()],
            })
            .with(Section::Table {
                headers: vec!["Region".into(), "Revenue".into()],
                rows: vec![vec!["EMEA".into(), "1.2M".into()]],
            })
    }

    #[test]
    fn a_spreadsheet_is_written_and_is_a_zip() {
        let path = temp_path("out.xlsx");
        generate(&path, &spec()).expect("written");
        let bytes = std::fs::read(&path).expect("read back");
        assert!(bytes.starts_with(b"PK"), "an xlsx is a zip");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_word_document_is_written_and_is_a_zip() {
        let path = temp_path("out.docx");
        generate(&path, &spec()).expect("written");
        let bytes = std::fs::read(&path).expect("read back");
        assert!(bytes.starts_with(b"PK"), "a docx is a zip");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_pdf_is_written_and_has_a_header() {
        let path = temp_path("out.pdf");
        generate(&path, &spec()).expect("written");
        let bytes = std::fs::read(&path).expect("read back");
        assert!(bytes.starts_with(b"%PDF"), "a pdf starts with its magic");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_unsupported_extension_is_refused() {
        let path = temp_path("out.rtf");
        assert!(matches!(
            generate(&path, &spec()),
            Err(GenerateError::UnsupportedFormat)
        ));
    }

    #[test]
    fn the_xml_is_escaped() {
        assert_eq!(escape_xml("a & b < c"), "a &amp; b &lt; c");
    }

    #[test]
    fn a_long_line_is_wrapped() {
        let lines = wrap("one two three four five six", 9);
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|line| line.chars().count() <= 9));
    }

    #[test]
    fn the_specification_counts_the_table_rows() {
        assert_eq!(spec().table_rows(), 1);
    }
