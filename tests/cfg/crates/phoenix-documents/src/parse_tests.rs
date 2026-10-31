// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-documents\src\parse.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_format_of_a_path_is_recognised() {
        assert_eq!(
            DocumentFormat::of(Path::new("a.pdf")),
            Some(DocumentFormat::Pdf)
        );
        assert_eq!(
            DocumentFormat::of(Path::new("a.xlsx")),
            Some(DocumentFormat::Spreadsheet)
        );
        assert_eq!(
            DocumentFormat::of(Path::new("a.ods")),
            Some(DocumentFormat::Spreadsheet)
        );
        assert_eq!(DocumentFormat::of(Path::new("a.exe")), None);
    }

    #[test]
    fn a_text_document_is_read_unchanged() {
        let document = parse_bytes(DocumentFormat::PlainText, b"hello\nworld").expect("parsed");
        assert_eq!(document.text, "hello\nworld");
    }

    #[test]
    fn a_json_document_is_read_unchanged() {
        let document = parse_bytes(DocumentFormat::Json, b"{\"a\":1}").expect("parsed");
        assert_eq!(document.text, "{\"a\":1}");
    }

    #[test]
    fn a_malformed_pdf_is_reported_rather_than_panicking() {
        let error = parse_bytes(DocumentFormat::Pdf, b"not a pdf").expect_err("must fail");
        assert!(matches!(error, ParseError::Malformed(_)));
    }

    #[test]
    fn a_malformed_docx_is_reported_rather_than_panicking() {
        let error = parse_bytes(DocumentFormat::Docx, b"not a docx").expect_err("must fail");
        assert!(matches!(error, ParseError::Malformed(_)));
    }
