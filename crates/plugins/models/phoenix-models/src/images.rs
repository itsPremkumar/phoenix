use phoenix_core::{PhoenixError, Result};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageSource {
    pub bytes: Vec<u8>,
    pub file_name: String,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRequest {
    pub model: String,
    pub prompt: String,
    pub size: Option<String>,
    pub count: u32,
    pub skip_safety_filter: bool,
    pub source: Option<ImageSource>,
}

impl ImageRequest {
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

    pub fn is_edit(&self) -> bool {
        self.source.is_some()
    }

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

    pub fn multipart_body(&self) -> Result<(String, Vec<u8>)> {
        let Some(source) = &self.source else {
            return Err(PhoenixError::Invalid(
                "an image edit needs a source image".into(),
            ));
        };
        let boundary = format!("phoenix-{}", uuid::Uuid::new_v4());
        let n = self.count.max(1).to_string();
        let mut fields: Vec<(&str, &str)> = vec![
            ("model", self.model.as_str()),
            ("prompt", self.prompt.as_str()),
            ("n", n.as_str()),
        ];
        if let Some(size) = &self.size {
            fields.push(("size", size.as_str()));
        }
        let file_name = source.file_name.replace('"', "");
        Ok(phoenix_utils::multipart::multipart_body(
            &boundary,
            &fields,
            Some(("image", &file_name, &source.media_type, &source.bytes)),
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedImage {
    pub data_base64: Option<String>,
    pub url: Option<String>,
    pub revised_prompt: Option<String>,
}

impl GeneratedImage {
    pub fn data_url(&self, media_type: &str) -> Option<String> {
        self.data_base64
            .as_ref()
            .map(|data| format!("data:{media_type};base64,{data}"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImageResponse {
    pub images: Vec<GeneratedImage>,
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
