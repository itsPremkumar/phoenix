//! `multipart/form-data` request-body framing.
//!
//! The workspace-canonical builder (formerly re-rolled by the multimodal
//! audio path and the models image-edit path): fields first, then one
//! optional file part, then the closing boundary. The returned content type
//! carries the boundary.

/// Build a multipart form body. The returned content type carries the boundary.
#[must_use]
pub fn multipart_body(
    boundary: &str,
    fields: &[(&str, &str)],
    file: Option<(&str, &str, &str, &[u8])>,
) -> (String, Vec<u8>) {
    let mut body = Vec::new();
    for (name, value) in fields {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    if let Some((name, file_name, media_type, bytes)) = file {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!(
                "Content-Disposition: form-data; name=\"{name}\"; filename=\"{file_name}\"\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(format!("Content-Type: {media_type}\r\n\r\n").as_bytes());
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_only_body_frames_every_field() {
        let (content_type, body) =
            multipart_body("b1", &[("model", "m"), ("prompt", "p")], None);
        assert_eq!(content_type, "multipart/form-data; boundary=b1");
        let text = String::from_utf8(body).unwrap();
        assert!(text.starts_with("--b1\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\nm\r\n"));
        assert!(text.contains("--b1\r\nContent-Disposition: form-data; name=\"prompt\"\r\n\r\np\r\n"));
        assert!(text.ends_with("--b1--\r\n"));
    }

    #[test]
    fn file_part_carries_filename_and_content_type() {
        let (content_type, body) = multipart_body(
            "b2",
            &[],
            Some(("image", "pic.png", "image/png", b"png-bytes")),
        );
        assert_eq!(content_type, "multipart/form-data; boundary=b2");
        let text = String::from_utf8(body).unwrap();
        assert!(text.contains(
            "Content-Disposition: form-data; name=\"image\"; filename=\"pic.png\"\r\n"
        ));
        assert!(text.contains("Content-Type: image/png\r\n\r\n"));
        assert!(text.ends_with("png-bytes\r\n--b2--\r\n"));
    }
}
