use lopdf::{content::Content as PdfContent, Dictionary, Document, Object, ObjectId};
use rmcp::model::{ContentBlock, ErrorCode, ErrorData};
use std::{fs, path::Path};

fn internal_error(message: impl Into<String>) -> ErrorData {
    ErrorData::new(ErrorCode::INTERNAL_ERROR, message.into(), None)
}

fn is_tj_word_break(element: &Object) -> bool {
    match element {
        Object::Integer(offset) => *offset < -100,
        Object::Real(offset) => *offset < -100.0,
        _ => false,
    }
}

fn append_tj_array_text(arr: &[Object], text: &mut String) {
    let mut last_was_text = false;
    for element in arr {
        if let Object::String(bytes, _) = element {
            if let Ok(s) = std::str::from_utf8(bytes) {
                if last_was_text {
                    text.push(' ');
                }
                text.push_str(s);
                last_was_text = true;
            }
            continue;
        }
        if is_tj_word_break(element) {
            text.push(' ');
            last_was_text = false;
        }
    }
}

fn append_page_text(doc: &Document, page_id: ObjectId, text: &mut String) {
    let Ok(page_obj) = doc.get_object(page_id) else {
        return;
    };
    let Ok(page_dict) = page_obj.as_dict() else {
        return;
    };
    let Ok(contents) = page_dict.get(b"Contents").and_then(Object::as_reference) else {
        return;
    };
    let Ok(content_obj) = doc.get_object(contents) else {
        return;
    };
    let Ok(stream) = content_obj.as_stream() else {
        return;
    };
    let Ok(content_data) = stream.get_plain_content() else {
        return;
    };
    let Ok(content) = PdfContent::decode(&content_data) else {
        return;
    };

    for operation in content.operations {
        match operation.operator.as_ref() {
            "Tj" => {
                for operand in operation.operands {
                    if let Object::String(ref bytes, _) = operand {
                        if let Ok(s) = std::str::from_utf8(bytes) {
                            text.push_str(s);
                        }
                    }
                }
                text.push(' ');
            }
            "TJ" => {
                if let Some(Object::Array(ref arr)) = operation.operands.first() {
                    append_tj_array_text(arr, text);
                    text.push(' ');
                }
            }
            _ => (),
        }
    }
}

fn extract_pdf_text(doc: &Document) -> String {
    let mut text = String::new();

    for (page_num, page_id) in doc.get_pages() {
        text.push_str("Page ");
        text.push_str(&page_num.to_string());
        text.push_str(":\n");
        append_page_text(doc, page_id, &mut text);
        text.push('\n');
    }

    if text.trim().is_empty() {
        "No text found in PDF".to_string()
    } else {
        format!("Extracted text from PDF:\n\n{text}")
    }
}

fn get_image_extension(dict: &Dictionary) -> &'static str {
    let Ok(filter) = dict.get(b"Filter") else {
        return ".raw";
    };
    match filter {
        Object::Name(name) => match name.as_slice() {
            b"DCTDecode" => ".jpg",
            b"JBIG2Decode" => ".jbig2",
            b"JPXDecode" => ".jp2",
            b"CCITTFaxDecode" => ".tiff",
            b"FlateDecode" => {
                if let Ok(cs) = dict.get(b"ColorSpace") {
                    if let Ok(name) = cs.as_name() {
                        if name == b"DeviceRGB" || name == b"DeviceGray" {
                            return ".png";
                        }
                    }
                }
                ".raw"
            }
            _ => ".raw",
        },
        Object::Array(filters) => {
            if let Some(Object::Name(name)) = filters.last() {
                match name.as_slice() {
                    b"DCTDecode" => return ".jpg",
                    b"JPXDecode" => return ".jp2",
                    _ => {}
                }
            }
            ".raw"
        }
        _ => ".raw",
    }
}

fn resolve_page_resources<'a>(
    doc: &'a Document,
    page_dict: &'a Dictionary,
) -> Result<&'a Dictionary, ErrorData> {
    let res = page_dict
        .get(b"Resources")
        .map_err(|e| internal_error(format!("Failed to get Resources: {e}")))?;
    match res {
        Object::Dictionary(dict) => Ok(dict),
        Object::Reference(id) => doc
            .get_object(*id)
            .map_err(|e| {
                ErrorData::new(
                    ErrorCode::RESOURCE_NOT_FOUND,
                    format!("Failed to get resource reference: {e}"),
                    None,
                )
            })
            .and_then(|obj| {
                obj.as_dict().map_err(|e| {
                    ErrorData::new(
                        ErrorCode::RESOURCE_NOT_FOUND,
                        format!("Resource reference is not a dictionary: {e}"),
                        None,
                    )
                })
            }),
        _ => Err(internal_error(
            "Resources is neither dictionary nor reference",
        )),
    }
}

fn resolve_page_xobjects<'a>(
    doc: &'a Document,
    resources: &'a Dictionary,
) -> Option<&'a Dictionary> {
    let Ok(xobj) = resources.get(b"XObject") else {
        return None;
    };
    match xobj {
        Object::Dictionary(dict) => Some(dict),
        Object::Reference(id) => {
            let Ok(obj) = doc.get_object(*id) else {
                return None;
            };
            let Ok(dict) = obj.as_dict() else {
                return None;
            };
            Some(dict)
        }
        _ => None,
    }
}

fn extract_page_images(
    doc: &Document,
    page_num: u32,
    page_id: ObjectId,
    cache_dir: &Path,
    images: &mut Vec<String>,
) -> Result<usize, ErrorData> {
    let page = doc
        .get_object(page_id)
        .map_err(|e| internal_error(format!("Failed to get page {page_num}: {e}")))?;

    let page_dict = page
        .as_dict()
        .map_err(|e| internal_error(format!("Failed to get page dict {page_num}: {e}")))?;

    let resources = resolve_page_resources(doc, page_dict)?;
    let Some(xobjects) = resolve_page_xobjects(doc, resources) else {
        return Ok(0);
    };

    let mut page_images = 0;
    for (name, xobject) in xobjects {
        let xobject_id = xobject
            .as_reference()
            .map_err(|_| internal_error("Failed to get XObject reference"))?;

        let xobject = doc
            .get_object(xobject_id)
            .map_err(|e| internal_error(format!("Failed to get XObject: {e}")))?;

        let Ok(stream) = xobject.as_stream() else {
            continue;
        };
        let Ok(subtype) = stream.dict.get(b"Subtype").and_then(|s| s.as_name()) else {
            continue;
        };
        if subtype != b"Image" {
            continue;
        }
        let Ok(data) = stream.get_plain_content() else {
            continue;
        };

        let extension = get_image_extension(&stream.dict);
        let width = stream
            .dict
            .get(b"Width")
            .and_then(Object::as_i64)
            .unwrap_or(0);
        let height = stream
            .dict
            .get(b"Height")
            .and_then(Object::as_i64)
            .unwrap_or(0);
        let bpc = stream
            .dict
            .get(b"BitsPerComponent")
            .and_then(Object::as_i64)
            .unwrap_or(0);

        let image_path = cache_dir.join(format!(
            "page{page_num}_obj{}_{}{extension}",
            xobject_id.0,
            String::from_utf8_lossy(name),
        ));

        fs::write(&image_path, &data)
            .map_err(|e| internal_error(format!("Failed to write image: {e}")))?;

        images.push(format!(
            "Saved image to: {} ({width}x{height}, {bpc} bits per component)",
            image_path.display(),
        ));
        page_images += 1;
    }

    Ok(page_images)
}

fn extract_pdf_images(doc: &Document, cache_dir: &Path) -> Result<String, ErrorData> {
    let cache_dir = cache_dir.join("pdf_images");
    fs::create_dir_all(&cache_dir)
        .map_err(|e| internal_error(format!("Failed to create image cache directory: {e}")))?;

    let mut images = Vec::new();
    let mut image_count = 0;

    for (page_num, page_id) in doc.get_pages() {
        image_count += extract_page_images(doc, page_num, page_id, &cache_dir, &mut images)?;
    }

    if images.is_empty() {
        Ok("No images found in PDF".to_string())
    } else {
        Ok(format!(
            "Found {image_count} images:\n{}",
            images.join("\n")
        ))
    }
}

pub(super) fn pdf_tool(
    path: &str,
    operation: &str,
    cache_dir: &Path,
) -> Result<Vec<ContentBlock>, ErrorData> {
    let doc = Document::load(path)
        .map_err(|e| internal_error(format!("Failed to open PDF file: {e}")))?;

    let result = match operation {
        "extract_text" => extract_pdf_text(&doc),
        "extract_images" => extract_pdf_images(&doc, cache_dir)?,
        _ => {
            return Err(ErrorData::new(
                ErrorCode::INVALID_PARAMS,
                format!(
                    "Invalid operation: {operation}. Valid operations are: 'extract_text', 'extract_images'"
                ),
                None,
            ));
        }
    };

    Ok(vec![ContentBlock::text(result)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_pdf_text_extraction() {
        let test_pdf_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../tests/fixtures/test.pdf");
        let cache_dir = tempfile::tempdir().unwrap().keep();

        println!("Testing text extraction from: {}", test_pdf_path.display());

        let result = pdf_tool(test_pdf_path.to_str().unwrap(), "extract_text", &cache_dir);

        assert!(result.is_ok(), "PDF text extraction should succeed");
        let content = result.unwrap();
        assert!(!content.is_empty(), "Extracted text should not be empty");
        let text = content[0].as_text().unwrap();
        println!("Extracted text:\n{}", text.text);
        assert!(text.text.contains("Page 1"), "Should contain page marker");
        assert!(
            text.text.contains("This is a test PDF"),
            "Should contain expected test content"
        );
    }

    #[test]
    fn test_pdf_image_extraction() {
        let test_pdf_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../tests/fixtures/test_image.pdf");
        let cache_dir = tempfile::tempdir().unwrap().keep();

        println!("Testing image extraction from: {}", test_pdf_path.display());

        let result = pdf_tool(
            test_pdf_path.to_str().unwrap(),
            "extract_images",
            &cache_dir,
        );

        println!("Image extraction result: {result:?}");
        assert!(result.is_ok(), "PDF image extraction should succeed");
        let content = result.unwrap();
        assert!(
            !content.is_empty(),
            "Image extraction result should not be empty"
        );
        let text = content[0].as_text().unwrap();
        println!("Extracted content: {}", text.text);

        assert!(
            text.text.contains("Saved image to:") || text.text.contains("No images found"),
            "Should either save images or report none found"
        );

        if text.text.contains("Saved image to:") {
            let file_path = text
                .text
                .lines()
                .find(|line| line.contains("Saved image to:"))
                .and_then(|line| line.split(": ").nth(1))
                .and_then(|path| path.split(" (").next())
                .expect("Should have a valid file path");

            println!("Verifying image file exists: {file_path}");
            assert!(PathBuf::from(file_path).exists(), "Image file should exist");
        }
    }

    #[test]
    fn test_pdf_invalid_path() {
        let cache_dir = tempfile::tempdir().unwrap().keep();
        let result = pdf_tool("nonexistent.pdf", "extract_text", &cache_dir);

        assert!(result.is_err(), "Should fail with invalid path");
    }

    #[test]
    fn test_pdf_invalid_operation() {
        let test_pdf_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../tests/fixtures/test.pdf");
        let cache_dir = tempfile::tempdir().unwrap().keep();

        let result = pdf_tool(
            test_pdf_path.to_str().unwrap(),
            "invalid_operation",
            &cache_dir,
        );

        assert!(result.is_err(), "Should fail with invalid operation");
    }
}
