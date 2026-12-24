use std::collections::HashMap;

use super::*;

#[test]
fn attachment_debug_output_redacts_bytes() {
    let request = UploadRequest {
        thread_id: "thread-1".to_string(),
        ephemeral: false,
        file_name: Some("image.png".to_string()),
        tags: HashMap::new(),
        data: b"secret".to_vec(),
    };
    let result = UploadResult::Inline {
        bytes: b"secret".to_vec(),
    };

    assert_eq!(
        (format!("{request:?}"), format!("{result:?}")),
        (
            r#"UploadRequest { thread_id: "thread-1", ephemeral: false, file_name: Some("image.png"), tags: {}, data: "<redacted>" }"#.to_string(),
            r#"Inline { bytes: "<redacted>" }"#.to_string(),
        )
    );
}

#[test]
fn attachment_metadata_debug_output_redacts_file_url() {
    let metadata = AttachmentMetadata {
        file_url: Some("https://attachments.test/file?signed=secret".to_string()),
        ..AttachmentMetadata::default()
    };

    let debug = format!("{metadata:?}");

    assert!(!debug.contains("signed=secret"));
    assert!(debug.contains("<redacted>"));
}

#[tokio::test]
async fn inline_store_preserves_image_bytes() -> Result<(), Box<dyn std::error::Error>> {
    let cases: [(&str, &[u8]); 2] = [
        ("image.png", b"\x89PNG\r\n\x1a\n"),
        ("image.jpg", b"\xff\xd8\xff\xe0JFIF\x00\xff\xd9"),
    ];

    for (file_name, data) in cases {
        let attachment = InlineAttachmentStore
            .upload(UploadRequest {
                thread_id: "thread-1".to_string(),
                ephemeral: false,
                file_name: Some(file_name.to_string()),
                tags: HashMap::new(),
                data: data.to_vec(),
            })
            .await?;
        let bytes = match attachment {
            UploadResult::Inline { bytes } => bytes,
            UploadResult::File { .. } => {
                return Err(std::io::Error::other("inline store returned a file reference").into());
            }
        };

        assert_eq!(bytes, data);
    }
    Ok(())
}

#[tokio::test]
async fn inline_store_cannot_resolve_file_references() -> Result<(), Box<dyn std::error::Error>> {
    let result = InlineAttachmentStore
        .resolve(ResolveRequest {
            file_id: "file_123",
            thread_id: "thread-1",
            tags: HashMap::new(),
            download_url_ttl: None,
        })
        .await;
    let error = match result {
        Err(error) => error,
        Ok(_) => {
            return Err(std::io::Error::other("inline store resolved a file reference").into());
        }
    };

    assert_eq!(error.kind(), AttachmentStoreErrorKind::NotFound);
    Ok(())
}
