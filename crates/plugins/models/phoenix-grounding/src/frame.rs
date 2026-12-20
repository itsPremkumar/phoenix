//! Checked cropping of encoded observation frames.
//!
//! Capture encodes an observation as one 24-bit uncompressed BMP image whose
//! pixel dimensions equal the observation bounds. Cropping is therefore a
//! checked byte copy of the requested rows and columns, not a decode: the
//! header is validated, every offset is computed with checked arithmetic, and
//! a fresh BMP carrying only the region of interest is written. A frame that
//! is not exactly that encoding is refused with a typed error; the full frame
//! is never sent in place of a crop.

use crate::crop::CropTransform;
use crate::error::GroundingError;

/// Bytes per pixel of a 24-bit BMP frame.
const BYTES_PER_PIXEL: u32 = 3;

/// Bits per pixel of the BMP frames capture produces.
const BITS_PER_PIXEL: u16 = 24;

/// Size of the BMP file header, in bytes.
const FILE_HEADER_SIZE: u32 = 14;

/// Size of the `BITMAPINFOHEADER`, in bytes.
const DIB_HEADER_SIZE: u32 = 40;

/// Offset of the pixel array in the frames capture produces.
const HEADER_SIZE: u32 = FILE_HEADER_SIZE + DIB_HEADER_SIZE;

/// Nominal pixels per meter written to the header (72 DPI), as capture does.
const PIXELS_PER_METER: u32 = 2835;

/// Refuse a frame with `reason`.
fn invalid_frame(reason: impl Into<String>) -> GroundingError {
    GroundingError::InvalidFrame {
        reason: reason.into(),
    }
}

/// Read the little-endian `u16` field at `offset`.
fn field_u16(frame: &[u8], offset: usize) -> Result<u16, GroundingError> {
    let end = offset
        .checked_add(2)
        .ok_or_else(|| invalid_frame("the header offset overflows"))?;
    let bytes = frame
        .get(offset..end)
        .ok_or_else(|| invalid_frame("the frame is shorter than its header"))?;
    let field =
        <[u8; 2]>::try_from(bytes).map_err(|_| invalid_frame("the header field is truncated"))?;
    Ok(u16::from_le_bytes(field))
}

/// Read the little-endian `u32` field at `offset`.
fn field_u32(frame: &[u8], offset: usize) -> Result<u32, GroundingError> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| invalid_frame("the header offset overflows"))?;
    let bytes = frame
        .get(offset..end)
        .ok_or_else(|| invalid_frame("the frame is shorter than its header"))?;
    let field =
        <[u8; 4]>::try_from(bytes).map_err(|_| invalid_frame("the header field is truncated"))?;
    Ok(u32::from_le_bytes(field))
}

/// Read the little-endian `i32` field at `offset`.
fn field_i32(frame: &[u8], offset: usize) -> Result<i32, GroundingError> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| invalid_frame("the header offset overflows"))?;
    let bytes = frame
        .get(offset..end)
        .ok_or_else(|| invalid_frame("the frame is shorter than its header"))?;
    let field =
        <[u8; 4]>::try_from(bytes).map_err(|_| invalid_frame("the header field is truncated"))?;
    Ok(i32::from_le_bytes(field))
}

/// Checked byte length of one BMP row, padded to a four-byte boundary.
fn padded_row(width: u32) -> Result<u64, GroundingError> {
    let row = u64::from(width)
        .checked_mul(u64::from(BYTES_PER_PIXEL))
        .ok_or_else(|| invalid_frame("the row extent overflows"))?;
    // Round the row up to the next multiple of four, exactly as capture pads it.
    row.checked_add(3)
        .and_then(|bytes| bytes.checked_div(4))
        .and_then(|units| units.checked_mul(4))
        .ok_or_else(|| invalid_frame("the padded row extent overflows"))
}

/// Convert a checked byte offset into a slice index.
fn index(offset: u64) -> Result<usize, GroundingError> {
    usize::try_from(offset).map_err(|_| invalid_frame("a frame offset does not fit memory"))
}

/// The validated geometry of one 24-bit bottom-up BMP frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BmpHeader {
    /// Pixel width.
    width: u32,
    /// Pixel height; rows are stored bottom-up.
    height: u32,
    /// Byte offset of the pixel array.
    pixel_offset: u32,
}

/// Validate `frame` as the BMP encoding capture produces.
///
/// Only a 24-bit, uncompressed, bottom-up image with a 40-byte
/// `BITMAPINFOHEADER` is accepted; anything else is refused instead of being
/// guessed at.
fn parse_bmp(frame: &[u8]) -> Result<BmpHeader, GroundingError> {
    if !frame.starts_with(b"BM") {
        return Err(invalid_frame("it is not a BMP image"));
    }
    if field_u32(frame, 14)? != DIB_HEADER_SIZE {
        return Err(invalid_frame("it does not use a 40-byte BITMAPINFOHEADER"));
    }
    let width = field_i32(frame, 18)?;
    if width <= 0 {
        return Err(invalid_frame("its width is not positive"));
    }
    let height = field_i32(frame, 22)?;
    if height <= 0 {
        return Err(invalid_frame("it is not a bottom-up image"));
    }
    if field_u16(frame, 26)? != 1 {
        return Err(invalid_frame("it does not have exactly one color plane"));
    }
    if field_u16(frame, 28)? != BITS_PER_PIXEL {
        return Err(invalid_frame("it is not a 24-bit image"));
    }
    if field_u32(frame, 30)? != 0 {
        return Err(invalid_frame("it is compressed"));
    }
    let pixel_offset = field_u32(frame, 10)?;
    if pixel_offset < HEADER_SIZE {
        return Err(invalid_frame("its pixel array overlaps the header"));
    }
    let width = u32::try_from(width).map_err(|_| invalid_frame("its width does not fit"))?;
    let height = u32::try_from(height).map_err(|_| invalid_frame("its height does not fit"))?;
    let stride = padded_row(width)?;
    let image_bytes = u64::from(height)
        .checked_mul(stride)
        .ok_or_else(|| invalid_frame("its pixel array size overflows"))?;
    let pixels_end = u64::from(pixel_offset)
        .checked_add(image_bytes)
        .ok_or_else(|| invalid_frame("its pixel array end overflows"))?;
    let length = u64::try_from(frame.len())
        .map_err(|_| invalid_frame("its length does not fit a byte offset"))?;
    if pixels_end > length {
        return Err(invalid_frame("its pixel array is truncated"));
    }
    Ok(BmpHeader {
        width,
        height,
        pixel_offset,
    })
}

/// Crop `frame` to the region of interest of `transform`.
///
/// The frame must be the 24-bit BMP capture of exactly the observation bounds
/// the transform maps; its pixels are copied row by row into a new BMP with the
/// crop's own dimensions. When the region of interest is the whole source the
/// frame is returned unchanged, whatever its encoding.
///
/// # Errors
///
/// Returns [`GroundingError::InvalidFrame`] when the frame is not a 24-bit
/// bottom-up BMP, is truncated, or its dimensions disagree with the source
/// bounds.
pub(crate) fn crop_frame(
    frame: &[u8],
    transform: CropTransform,
) -> Result<Vec<u8>, GroundingError> {
    if transform.crop() == transform.source() {
        return Ok(frame.to_vec());
    }
    let header = parse_bmp(frame)?;
    let source = transform.source();
    if header.width != source.width || header.height != source.height {
        return Err(invalid_frame(format!(
            "its {}x{} pixels do not match the {}x{} observation bounds",
            header.width, header.height, source.width, source.height
        )));
    }
    let roi = transform.crop();
    let left = u32::try_from(i64::from(roi.x) - i64::from(source.x))
        .map_err(|_| invalid_frame("the region of interest starts left of the source"))?;
    let top = u32::try_from(i64::from(roi.y) - i64::from(source.y))
        .map_err(|_| invalid_frame("the region of interest starts above the source"))?;

    let source_stride = padded_row(header.width)?;
    let crop_stride = padded_row(roi.width)?;
    let crop_row = u64::from(roi.width)
        .checked_mul(u64::from(BYTES_PER_PIXEL))
        .ok_or_else(|| invalid_frame("the cropped row extent overflows"))?;
    let crop_height = u64::from(roi.height);
    let image_size = crop_stride
        .checked_mul(crop_height)
        .ok_or_else(|| invalid_frame("the cropped image size overflows"))?;
    let header_size = u64::from(HEADER_SIZE);
    let file_size = header_size
        .checked_add(image_size)
        .ok_or_else(|| invalid_frame("the cropped file size overflows"))?;
    let file_size_field = u32::try_from(file_size)
        .map_err(|_| invalid_frame("the cropped file size does not fit the BMP header"))?;
    let image_size_field = u32::try_from(image_size)
        .map_err(|_| invalid_frame("the cropped image size does not fit the BMP header"))?;
    let width_field = i32::try_from(roi.width)
        .map_err(|_| invalid_frame("the cropped width does not fit the BMP header"))?;
    let height_field = i32::try_from(roi.height)
        .map_err(|_| invalid_frame("the cropped height does not fit the BMP header"))?;
    let padding = index(
        crop_stride
            .checked_sub(crop_row)
            .ok_or_else(|| invalid_frame("the cropped row padding underflows"))?,
    )?;
    let crop_row = index(crop_row)?;

    let mut cropped = Vec::with_capacity(index(file_size)?);
    cropped.extend_from_slice(b"BM");
    cropped.extend_from_slice(&file_size_field.to_le_bytes());
    cropped.extend_from_slice(&0u32.to_le_bytes());
    cropped.extend_from_slice(&HEADER_SIZE.to_le_bytes());
    cropped.extend_from_slice(&DIB_HEADER_SIZE.to_le_bytes());
    cropped.extend_from_slice(&width_field.to_le_bytes());
    cropped.extend_from_slice(&height_field.to_le_bytes());
    cropped.extend_from_slice(&1u16.to_le_bytes());
    cropped.extend_from_slice(&BITS_PER_PIXEL.to_le_bytes());
    cropped.extend_from_slice(&0u32.to_le_bytes());
    cropped.extend_from_slice(&image_size_field.to_le_bytes());
    cropped.extend_from_slice(&PIXELS_PER_METER.to_le_bytes());
    cropped.extend_from_slice(&PIXELS_PER_METER.to_le_bytes());
    cropped.extend_from_slice(&0u32.to_le_bytes());
    cropped.extend_from_slice(&0u32.to_le_bytes());

    for row in (0..roi.height).rev() {
        let top_row = top
            .checked_add(row)
            .ok_or_else(|| invalid_frame("the cropped row index overflows"))?;
        let source_row = header
            .height
            .checked_sub(1)
            .and_then(|last| last.checked_sub(top_row))
            .ok_or_else(|| invalid_frame("the cropped row lies outside the frame"))?;
        let row_offset = u64::from(source_row)
            .checked_mul(source_stride)
            .ok_or_else(|| invalid_frame("the source row offset overflows"))?;
        let column_offset = u64::from(left)
            .checked_mul(u64::from(BYTES_PER_PIXEL))
            .ok_or_else(|| invalid_frame("the source column offset overflows"))?;
        let start = index(
            u64::from(header.pixel_offset)
                .checked_add(row_offset)
                .and_then(|offset| offset.checked_add(column_offset))
                .ok_or_else(|| invalid_frame("the source pixel offset overflows"))?,
        )?;
        let end = start
            .checked_add(crop_row)
            .ok_or_else(|| invalid_frame("the source row end overflows"))?;
        let row_bytes = frame
            .get(start..end)
            .ok_or_else(|| invalid_frame("the source row is truncated"))?;
        cropped.extend_from_slice(row_bytes);
        cropped.extend(std::iter::repeat_n(0u8, padding));
    }
    if cropped.len() != index(file_size)? {
        return Err(invalid_frame(
            "the cropped image length does not match its header",
        ));
    }
    Ok(cropped)
}

/// Deterministic BMP fixtures and a decoder shared by the crate's unit tests.
#[cfg(test)]
pub(crate) mod test_support {
    use phoenix_desktop_types::Rect;

    /// One decoded 24-bit BMP frame in top-down order.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct DecodedFrame {
        /// Pixel width.
        pub(crate) width: u32,
        /// Pixel height.
        pub(crate) height: u32,
        /// RGB pixels in top-down, left-to-right order.
        pub(crate) pixels: Vec<[u8; 3]>,
    }

    impl DecodedFrame {
        /// The RGB value at `(x, y)`, or `None` outside the image.
        pub(crate) fn pixel(&self, x: u32, y: u32) -> Option<[u8; 3]> {
            let index = u64::from(y)
                .checked_mul(u64::from(self.width))?
                .checked_add(u64::from(x))?;
            self.pixels.get(usize::try_from(index).ok()?).copied()
        }
    }

    /// Deterministic color of one source pixel.
    pub(crate) fn pixel(x: u32, y: u32) -> [u8; 3] {
        [
            u8::try_from((x * 7 + y) % 256).unwrap_or(0),
            u8::try_from((x + y * 11) % 256).unwrap_or(0),
            u8::try_from((x * 13 + y * 3) % 256).unwrap_or(0),
        ]
    }

    /// Encode a 24-bit bottom-up BMP whose pixel `(x, y)` is [`pixel`].
    pub(crate) fn sample_frame(bounds: Rect) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let width = bounds.width;
        let height = bounds.height;
        let row = u64::from(width) * 3;
        let stride = row.div_ceil(4) * 4;
        let image_size = stride * u64::from(height);
        let file_size = 54 + image_size;
        let mut frame = Vec::new();
        frame.extend_from_slice(b"BM");
        frame.extend_from_slice(&u32::try_from(file_size)?.to_le_bytes());
        frame.extend_from_slice(&0u32.to_le_bytes());
        frame.extend_from_slice(&54u32.to_le_bytes());
        frame.extend_from_slice(&40u32.to_le_bytes());
        frame.extend_from_slice(&i32::try_from(width)?.to_le_bytes());
        frame.extend_from_slice(&i32::try_from(height)?.to_le_bytes());
        frame.extend_from_slice(&1u16.to_le_bytes());
        frame.extend_from_slice(&24u16.to_le_bytes());
        frame.extend_from_slice(&0u32.to_le_bytes());
        frame.extend_from_slice(&u32::try_from(image_size)?.to_le_bytes());
        frame.extend_from_slice(&2835u32.to_le_bytes());
        frame.extend_from_slice(&2835u32.to_le_bytes());
        frame.extend_from_slice(&0u32.to_le_bytes());
        frame.extend_from_slice(&0u32.to_le_bytes());
        for y in (0..height).rev() {
            for x in 0..width {
                let [red, green, blue] = pixel(x, y);
                frame.extend_from_slice(&[blue, green, red]);
            }
            frame.extend(std::iter::repeat_n(0u8, usize::try_from(stride - row)?));
        }
        Ok(frame)
    }

    /// Decode a 24-bit bottom-up BMP into top-down RGB pixels.
    pub(crate) fn decode_frame(frame: &[u8]) -> Option<DecodedFrame> {
        if !frame.starts_with(b"BM") {
            return None;
        }
        let field = |offset: usize| -> Option<[u8; 4]> {
            frame.get(offset..offset.checked_add(4)?)?.try_into().ok()
        };
        let pixel_offset = usize::try_from(u32::from_le_bytes(field(10)?)).ok()?;
        let width = u32::try_from(i32::from_le_bytes(field(18)?)).ok()?;
        let height = u32::try_from(i32::from_le_bytes(field(22)?)).ok()?;
        let row = u64::from(width).checked_mul(3)?;
        let stride = usize::try_from(row.div_ceil(4).checked_mul(4)?).ok()?;
        let mut pixels = Vec::new();
        for y in 0..height {
            let row = height.checked_sub(1)?.checked_sub(y)?;
            let row_start = usize::try_from(row).ok()?.checked_mul(stride)?;
            for x in 0..width {
                let column = usize::try_from(x).ok()?.checked_mul(3)?;
                let start = pixel_offset.checked_add(row_start)?.checked_add(column)?;
                let rgb = frame.get(start..start.checked_add(3)?)?;
                // BMP stores pixels as blue, green, red.
                pixels.push([*rgb.get(2)?, *rgb.get(1)?, *rgb.first()?]);
            }
        }
        Some(DecodedFrame {
            width,
            height,
            pixels,
        })
    }
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::Rect;

    use super::crop_frame;
    use super::test_support::{decode_frame, pixel, sample_frame};
    use crate::crop::CropTransform;
    use crate::error::GroundingError;

    fn source() -> Rect {
        Rect {
            x: -2,
            y: 3,
            width: 5,
            height: 4,
        }
    }

    #[test]
    fn a_crop_carries_exactly_the_roi_pixels() -> Result<(), Box<dyn std::error::Error>> {
        let source = source();
        let roi = Rect {
            x: 0,
            y: 4,
            width: 3,
            height: 2,
        };
        let transform = CropTransform::new(source, roi)?;
        let cropped = crop_frame(&sample_frame(source)?, transform)?;
        // A 3-pixel row is 9 bytes, padded to 12; two rows follow a 54-byte header.
        assert_eq!(cropped.len(), 54 + 12 * 2);
        let decoded = decode_frame(&cropped).ok_or("the crop must decode as a BMP")?;
        assert_eq!((decoded.width, decoded.height), (roi.width, roi.height));
        for y in 0..roi.height {
            for x in 0..roi.width {
                // The ROI starts two pixels right and one pixel down in the source.
                assert_eq!(decoded.pixel(x, y), Some(pixel(2 + x, 1 + y)));
            }
        }
        Ok(())
    }

    #[test]
    fn the_full_observation_frame_is_returned_unchanged() -> Result<(), Box<dyn std::error::Error>>
    {
        let bounds = source();
        let transform = CropTransform::new(bounds, bounds)?;
        // The identity crop never parses the frame, whatever its encoding.
        let frame = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        assert_eq!(crop_frame(&frame, transform)?, frame);
        Ok(())
    }

    #[test]
    fn a_frame_that_is_not_bmp_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let source = source();
        let roi = Rect {
            x: 0,
            y: 4,
            width: 3,
            height: 2,
        };
        let transform = CropTransform::new(source, roi)?;
        let error = crop_frame(b"not an image", transform)
            .err()
            .ok_or("expected the frame to be refused")?;
        assert!(matches!(error, GroundingError::InvalidFrame { reason } if reason.contains("BMP")));
        Ok(())
    }

    #[test]
    fn a_frame_whose_dimensions_disagree_with_the_bounds_is_refused(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let source = source();
        let roi = Rect {
            x: 0,
            y: 4,
            width: 3,
            height: 2,
        };
        let transform = CropTransform::new(source, roi)?;
        let smaller = Rect {
            width: 4,
            height: 3,
            ..source
        };
        let error = crop_frame(&sample_frame(smaller)?, transform)
            .err()
            .ok_or("expected the mismatched frame to be refused")?;
        assert!(matches!(
            error,
            GroundingError::InvalidFrame { reason } if reason.contains("do not match")
        ));
        Ok(())
    }

    #[test]
    fn a_truncated_pixel_array_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let source = source();
        let roi = Rect {
            x: 0,
            y: 4,
            width: 3,
            height: 2,
        };
        let transform = CropTransform::new(source, roi)?;
        let full = sample_frame(source)?;
        let truncated = full
            .get(..full.len().saturating_sub(1))
            .ok_or("the sample frame is empty")?;
        let error = crop_frame(truncated, transform)
            .err()
            .ok_or("expected the truncated frame to be refused")?;
        assert!(matches!(
            error,
            GroundingError::InvalidFrame { reason } if reason.contains("truncated")
        ));
        Ok(())
    }
}
