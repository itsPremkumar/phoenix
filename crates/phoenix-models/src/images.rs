//! Image generation: an OpenAI-compatible `/v1/images/generations` transport.
//!
//! Phoenix's model layer is text/chat; this module adds the one non-text generation
//! surface that has a stable, widely implemented contract, so a provider that serves
//! images can be used without inventing a Phoenix-specific protocol.

use phoenix_core::{PhoenixError, Result};
use serde::Deserialize;
use serde_json::{json, Value};

/// An input image for an edit request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageSource {
    /// The encoded image bytes.
    pub bytes: Vec<u8>,
    /// The name sent in the multipart part.
    pub file_name: String,
    /// The part's media type, e.g. `image/png`.
    pub media_type: String,
}

impl ImageSource {
    pub fn new(
        bytes: impl Into<Vec<u8>>,
        file_name: impl Into<String>,
        media_type: impl Into<String>,
    ) -> Self {
        Self {
            bytes: bytes.into(),
            file_name: file_name.into(),
            media_type: media_type.into(),
        }
    }
}

/// A request for one or more images.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRequest {
    /// The upstream image model.
    pub model: String,
    /// What the image should show, or how it should be edited.
    pub prompt: String,
    /// The requested size, e.g. `1024x1024`.
    pub size: Option<String>,
    /// How many images to generate.
    pub count: u32,
    /// Whether the provider should not use its safety filter.
    pub skip_safety_filter: bool,
    /// An image to edit. When set, the transport uses `/images/edits` and sends multipart
    /// instead of the JSON generation body.
    pub source: Option<ImageSource>,
}

impl ImageRequest {
    /// A request with the default settings.
    pub fn new(model: impl Into<String>, prompt: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            prompt: prompt.into(),
            size: None,
            count: 1,
            skip_safety_filter: false,
            source: None,
        }
    }

    /// Whether this request edits an existing image.
    pub fn is_edit(&self) -> bool {
        self.source.is_some()
    }

    /// The JSON body the provider receives for a generation.
    pub fn body(&self) -> Value {
        let mut body = json!({
            "model": self.model,
            "prompt": self.prompt,
            "n": self.count.max(1),
        });
        if let Some(size) = &self.size {
            body["size"] = json!(size);
        }
        if self.skip_safety_filter {
            body["skip_safety_filter"] = json!(true);
        }
        body
    }

    /// The multipart body the provider receives for an edit. The returned content type
    /// carries the boundary.
    pub fn multipart_body(&self) -> Result<(String, Vec<u8>)> {
        let Some(source) = &self.source else {
            return Err(PhoenixError::Invalid(
                "an image edit needs a source image".into(),
            ));
        };
        let boundary = format!("phoenix-{}", uuid::Uuid::new_v4());
        let mut body = Vec::new();
        for (name, value) in [
            ("model", self.model.as_str()),
            ("prompt", self.prompt.as_str()),
        ] {
            body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
            body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
            );
            body.extend_from_slice(value.as_bytes());
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(b"Content-Disposition: form-data; name=\"n\"\r\n\r\n");
        body.extend_from_slice(self.count.max(1).to_string().as_bytes());
        body.extend_from_slice(b"\r\n");
        if let Some(size) = &self.size {
            body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
            body.extend_from_slice(b"Content-Disposition: form-data; name=\"size\"\r\n\r\n");
            body.extend_from_slice(size.as_bytes());
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!(
                "Content-Disposition: form-data; name=\"image\"; filename=\"{}\"\r\n",
                source.file_name.replace('"', "")
            )
            .as_bytes(),
        );
        body.extend_from_slice(format!("Content-Type: {}\r\n\r\n", source.media_type).as_bytes());
        body.extend_from_slice(&source.bytes);
        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        Ok((format!("multipart/form-data; boundary={boundary}"), body))
    }
}

/// One generated image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedImage {
    /// The inline base64 payload, when the provider returned one.
    pub data_base64: Option<String>,
    /// The URL, when the provider returned one instead.
    pub url: Option<String>,
    /// The provider's revision, when it reports one.
    pub revised_prompt: Option<String>,
}

impl GeneratedImage {
    /// A data URL for the image, when the provider returned inline data.
    pub fn data_url(&self, media_type: &str) -> Option<String> {
        self.data_base64
            .as_ref()
            .map(|data| format!("data:{media_type};base64,{data}"))
    }
}

/// The provider's answer.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImageResponse {
    pub images: Vec<GeneratedImage>,
    /// The provider's raw answer, kept for diagnostics.
    pub raw: Value,
}

#[derive(Debug, Deserialize)]
struct RawImageResponse {
    #[serde(default)]
    data: Vec<RawImage>,
}

#[derive(Debug, Deserialize)]
struct RawImage {
    #[serde(default)]
    b64_json: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    revised_prompt: Option<String>,
}

/// Parse a provider's answer.
pub fn parse_response(value: Value) -> Result<ImageResponse> {
    let raw: RawImageResponse = serde_json::from_value(value.clone()).map_err(|error| {
        PhoenixError::provider("image", format!("cannot read the image response: {error}"))
    })?;
    Ok(ImageResponse {
        images: raw
            .data
            .into_iter()
            .map(|image| GeneratedImage {
                data_base64: image.b64_json,
                url: image.url,
                revised_prompt: image.revised_prompt,
            })
            .collect(),
        raw: value,
    })
}

#[cfg(test)]
mod tests {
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
    }
}
