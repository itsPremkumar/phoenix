// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\images.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_request_body_carries_the_prompt_and_the_count() {
        let mut request = ImageRequest::new("dall-e-3", "a red bicycle");
        request.size = Some("1024x1024".into());
        request.count = 2;
        let body = request.body();
        assert_eq!(body["model"], "dall-e-3");
        assert_eq!(body["prompt"], "a red bicycle");
        assert_eq!(body["size"], "1024x1024");
        assert_eq!(body["n"], 2);
    }

    #[test]
    fn an_edit_request_builds_a_multipart_body() {
        let mut request = ImageRequest::new("gpt-image-1", "make the sky blue");
        request.size = Some("1024x1024".into());
        request.source = Some(ImageSource::new(
            vec![0x89, b'P', b'N', b'G'],
            "input.png",
            "image/png",
        ));
        assert!(request.is_edit());
        let (content_type, body) = request.multipart_body().unwrap();
        assert!(content_type.starts_with("multipart/form-data; boundary="));
        let body = String::from_utf8_lossy(&body);
        assert!(body.contains("name=\"model\""));
        assert!(body.contains("gpt-image-1"));
        assert!(body.contains("name=\"prompt\""));
        assert!(body.contains("name=\"size\""));
        assert!(body.contains("name=\"image\"; filename=\"input.png\""));
        assert!(body.contains("Content-Type: image/png"));
        assert!(body.trim_end().ends_with("--"));
    }

    #[test]
    fn a_generation_has_no_source_and_an_edit_needs_one() {
        let request = ImageRequest::new("dall-e-3", "a red bicycle");
        assert!(!request.is_edit());
        assert!(request.multipart_body().is_err());
    }

    #[test]
    fn a_response_is_parsed_into_images() {
        let value = json!({
            "data": [
                { "b64_json": "AAAA", "revised_prompt": "a red bike" },
                { "url": "https://example.com/image.png" },
            ]
        });
        let response = parse_response(value).unwrap();
        assert_eq!(response.images.len(), 2);
        assert_eq!(response.images[0].data_base64.as_deref(), Some("AAAA"));
        assert_eq!(
            response.images[0].data_url("image/png").as_deref(),
            Some("data:image/png;base64,AAAA")
        );
        assert_eq!(
            response.images[1].url.as_deref(),
            Some("https://example.com/image.png")
        );
