//! Pure frame handling: RGB buffers, aspect-preserving downscale and BMP.
//!
//! The X11 capture path decodes server pixels into a [`Frame`] and hands it to
//! these functions, which never touch a display and are tested on every host.

use phoenix_desktop_types::DesktopError;

/// Bytes per pixel in a tightly packed RGB frame.
const RGB_BYTES_PER_PIXEL: u64 = 3;

/// Bytes per pixel in the X11 32-bit `ZPixmap` fast path.
const BGRX_BYTES_PER_PIXEL: usize = 4;

/// Size of the BMP file header plus the DIB header.
const BMP_HEADER_SIZE: u32 = 14 + 40;

/// Size of the `BITMAPINFOHEADER` that follows the file header.
const BMP_DIB_HEADER_SIZE: u32 = 40;

/// Bit depth of the encoded frame.
const BMP_BITS_PER_PIXEL: u16 = 24;

/// Planes written to the BMP header.
const BMP_PLANES: u16 = 1;

/// Nominal pixels per meter written to the BMP header (72 DPI).
const BMP_PIXELS_PER_METER: u32 = 2835;

/// A frame of tightly packed RGB bytes, rows top-down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Frame {
    /// Width in pixels.
    pub(crate) width: u32,
    /// Height in pixels.
    pub(crate) height: u32,
    /// `width * height * 3` bytes, red first.
    pub(crate) rgb: Vec<u8>,
}

impl Frame {
    /// Wrap RGB bytes, checking that they exactly cover the dimensions.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError::InvalidInput`] for empty dimensions or a byte
    /// count that does not match them.
    pub(crate) fn new(width: u32, height: u32, rgb: Vec<u8>) -> Result<Self, DesktopError> {
        if width == 0 || height == 0 {
            return Err(DesktopError::InvalidInput(
                "the captured frame has no pixels".into(),
            ));
        }
        let expected = u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|pixels| pixels.checked_mul(RGB_BYTES_PER_PIXEL))
            .and_then(|bytes| usize::try_from(bytes).ok())
            .ok_or_else(|| {
                DesktopError::InvalidInput(format!(
                    "the {width}x{height} frame does not fit in memory"
                ))
            })?;
        if rgb.len() != expected {
            return Err(DesktopError::InvalidInput(format!(
                "the frame has {} bytes; {expected} are required for {width}x{height}",
                rgb.len()
            )));
        }
        Ok(Self { width, height, rgb })
    }
}

/// One color channel of an X11 16-bit expanded component.
///
/// X11 expands a color component to 16 bits; the high byte is the 8-bit
/// channel value.
#[must_use]
pub(crate) fn channel(value: u16) -> u8 {
    let [_low, high] = value.to_le_bytes();
    high
}

/// Reorder 32-bit little-endian `BGRX` pixels to packed RGB.
///
/// # Errors
///
/// Returns [`DesktopError::InvalidInput`] when the data is not a whole number
/// of four-byte pixels.
pub(crate) fn bgrx_to_rgb(data: &[u8]) -> Result<Vec<u8>, DesktopError> {
    if !data.len().is_multiple_of(BGRX_BYTES_PER_PIXEL) {
        return Err(DesktopError::InvalidInput(format!(
            "the BGRX image has {} bytes, which is not a whole number of pixels",
            data.len()
        )));
    }
    let capacity = data
        .chunks_exact(BGRX_BYTES_PER_PIXEL)
        .len()
        .checked_mul(3)
        .ok_or_else(|| DesktopError::InvalidInput("the BGRX image is too large".into()))?;
    let mut rgb = Vec::with_capacity(capacity);
    for pixel in data.chunks_exact(BGRX_BYTES_PER_PIXEL) {
        let [blue, green, red, _unused] = pixel else {
            return Err(DesktopError::InvalidInput(
                "the BGRX image has a partial pixel".into(),
            ));
        };
        rgb.extend_from_slice(&[*red, *green, *blue]);
    }
    Ok(rgb)
}

/// Dimensions scaled down to fit `max_size`, never upscaled.
#[must_use]
pub(crate) fn fit_dimensions(width: u32, height: u32, max_size: (u32, u32)) -> (u32, u32) {
    let (max_width, max_height) = max_size;
    if width <= max_width && height <= max_height {
        return (width, height);
    }
    if width > max_width {
        let scaled = u64::from(height)
            .checked_mul(u64::from(max_width))
            .and_then(|pixels| pixels.checked_div(u64::from(width)));
        let height = scaled
            .and_then(|pixels| u32::try_from(pixels).ok())
            .unwrap_or(1)
            .max(1);
        (max_width, height)
    } else {
        let scaled = u64::from(width)
            .checked_mul(u64::from(max_height))
            .and_then(|pixels| pixels.checked_div(u64::from(height)));
        let width = scaled
            .and_then(|pixels| u32::try_from(pixels).ok())
            .unwrap_or(1)
            .max(1);
        (width, max_height)
    }
}

/// Shrink `frame` to fit `max_size` with nearest-neighbor sampling.
///
/// # Errors
///
/// Returns [`DesktopError::InvalidInput`] when the frame size or the target
/// size cannot be indexed.
pub(crate) fn downscale(frame: &Frame, max_size: (u32, u32)) -> Result<Frame, DesktopError> {
    let (width, height) = fit_dimensions(frame.width, frame.height, max_size);
    if (width, height) == (frame.width, frame.height) {
        return Ok(frame.clone());
    }
    let columns = source_indices(frame.width, width)?;
    let rows = source_indices(frame.height, height)?;
    let bytes_per_pixel = usize::try_from(RGB_BYTES_PER_PIXEL).map_err(|_| {
        DesktopError::InvalidInput("the RGB pixel size does not fit this host".into())
    })?;
    let stride = usize::try_from(u64::from(frame.width) * RGB_BYTES_PER_PIXEL)
        .map_err(|_| DesktopError::InvalidInput("the frame row is too large".into()))?;
    let capacity = usize::try_from(
        u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|pixels| pixels.checked_mul(RGB_BYTES_PER_PIXEL))
            .ok_or_else(|| DesktopError::InvalidInput("the scaled frame is too large".into()))?,
    )
    .map_err(|_| DesktopError::InvalidInput("the scaled frame is too large".into()))?;
    let mut rgb = Vec::with_capacity(capacity);
    for row in rows {
        let row_pixels = usize::try_from(u64::from(row) * u64::from(frame.width))
            .map_err(|_| DesktopError::InvalidInput("the frame row is too large".into()))?;
        let start = row_pixels
            .checked_mul(bytes_per_pixel)
            .ok_or_else(|| DesktopError::InvalidInput("the frame row is too large".into()))?;
        let end = start
            .checked_add(stride)
            .ok_or_else(|| DesktopError::InvalidInput("the frame row is too large".into()))?;
        let source = frame.rgb.get(start..end).ok_or_else(|| {
            DesktopError::InvalidInput("the frame is shorter than its rows".into())
        })?;
        for column in &columns {
            let offset = usize::try_from(u64::from(*column) * RGB_BYTES_PER_PIXEL)
                .map_err(|_| DesktopError::InvalidInput("the frame column is too large".into()))?;
            let pixel = source.get(offset..offset + 3).ok_or_else(|| {
                DesktopError::InvalidInput("the frame is shorter than its rows".into())
            })?;
            rgb.extend_from_slice(pixel);
        }
    }
    Frame::new(width, height, rgb)
}

/// For each target index, the source index it samples.
fn source_indices(source_extent: u32, target_extent: u32) -> Result<Vec<u32>, DesktopError> {
    (0..target_extent)
        .map(|index| {
            let scaled = u64::from(index)
                .checked_mul(u64::from(source_extent))
                .and_then(|value| value.checked_div(u64::from(target_extent)))
                .ok_or_else(|| DesktopError::InvalidInput("the frame scale overflows".into()))?;
            u32::try_from(scaled)
                .map_err(|_| DesktopError::InvalidInput("the frame scale overflows".into()))
        })
        .collect()
}

/// Encode `frame` as a bottom-up 24-bit BMP.
///
/// # Errors
///
/// Returns [`DesktopError::InvalidInput`] when the frame is empty or its BMP
/// encoding would overflow 32-bit sizes.
pub(crate) fn encode_bmp(frame: &Frame) -> Result<Vec<u8>, DesktopError> {
    let width = frame.width;
    let height = frame.height;
    if width == 0 || height == 0 {
        return Err(DesktopError::InvalidInput(
            "the captured frame has no pixels".into(),
        ));
    }
    let row_bytes = u64::from(width)
        .checked_mul(RGB_BYTES_PER_PIXEL)
        .ok_or_else(|| frame_too_large(width, height))?;
    let padded_row = row_bytes
        .checked_add(3)
        .map(|bytes| bytes.div_ceil(4))
        .and_then(|units| units.checked_mul(4))
        .ok_or_else(|| frame_too_large(width, height))?;
    let image_size = padded_row
        .checked_mul(u64::from(height))
        .ok_or_else(|| frame_too_large(width, height))?;
    let image_size = u32::try_from(image_size).map_err(|_| frame_too_large(width, height))?;
    let file_size = BMP_HEADER_SIZE
        .checked_add(image_size)
        .ok_or_else(|| frame_too_large(width, height))?;
    let padding = usize::try_from(padded_row.saturating_sub(row_bytes))
        .map_err(|_| frame_too_large(width, height))?;
    let stride = usize::try_from(row_bytes).map_err(|_| frame_too_large(width, height))?;

    let mut file = Vec::new();
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&file_size.to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&BMP_HEADER_SIZE.to_le_bytes());
    file.extend_from_slice(&BMP_DIB_HEADER_SIZE.to_le_bytes());
    file.extend_from_slice(&width.to_le_bytes());
    file.extend_from_slice(&height.to_le_bytes());
    file.extend_from_slice(&BMP_PLANES.to_le_bytes());
    file.extend_from_slice(&BMP_BITS_PER_PIXEL.to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&image_size.to_le_bytes());
    file.extend_from_slice(&BMP_PIXELS_PER_METER.to_le_bytes());
    file.extend_from_slice(&BMP_PIXELS_PER_METER.to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    // BMP rows are bottom-up, and each row is padded to a four-byte boundary.
    for row in frame.rgb.chunks_exact(stride).rev() {
        file.extend_from_slice(row);
        file.extend(std::iter::repeat_n(0, padding));
    }
    Ok(file)
}

/// A frame whose BMP encoding would overflow 32-bit sizes.
fn frame_too_large(width: u32, height: u32) -> DesktopError {
    DesktopError::InvalidInput(format!(
        "the {width}x{height} frame does not fit a BMP image"
    ))
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::DesktopError;

    use super::{bgrx_to_rgb, channel, downscale, encode_bmp, fit_dimensions, Frame};

    #[test]
    fn fitting_preserves_aspect_ratio_and_never_upscales() {
        assert_eq!(fit_dimensions(640, 480, (800, 600)), (640, 480));
        assert_eq!(fit_dimensions(1920, 1080, (800, 600)), (800, 450));
        assert_eq!(fit_dimensions(640, 480, (320, 600)), (320, 240));
        assert_eq!(fit_dimensions(100, 1000, (100, 100)), (10, 100));
    }

    #[test]
    fn a_frame_must_match_its_dimensions() {
        assert!(Frame::new(2, 2, vec![0; 12]).is_ok());
        assert!(Frame::new(0, 2, vec![]).is_err());
        assert!(Frame::new(2, 2, vec![0; 11]).is_err());
        assert!(Frame::new(2, 2, vec![0; 13]).is_err());
    }

    #[test]
    fn bgrx_pixels_are_reordered_to_rgb() -> Result<(), DesktopError> {
        let rgb = bgrx_to_rgb(&[10, 20, 30, 0, 40, 50, 60, 255])?;
        assert_eq!(rgb, vec![30, 20, 10, 60, 50, 40]);
        Ok(())
    }

    #[test]
    fn a_partial_bgrx_pixel_is_refused() {
        assert!(matches!(
            bgrx_to_rgb(&[1, 2, 3]),
            Err(DesktopError::InvalidInput(_))
        ));
    }

    #[test]
    fn channels_keep_the_high_byte() {
        assert_eq!(channel(0xabab), 0xab);
        assert_eq!(channel(0x00ff), 0x00);
        assert_eq!(channel(0xff00), 0xff);
    }

    #[test]
    fn downscaling_never_upscales() -> Result<(), DesktopError> {
        let frame = Frame::new(2, 2, vec![7; 12])?;
        let scaled = downscale(&frame, (10, 10))?;
        assert_eq!((scaled.width, scaled.height), (2, 2));
        assert_eq!(scaled, frame);
        Ok(())
    }

    #[test]
    fn downscaling_preserves_the_aspect_ratio() -> Result<(), DesktopError> {
        let frame = Frame::new(1920, 1080, vec![0; 1920 * 1080 * 3])?;
        let scaled = downscale(&frame, (800, 600))?;
        assert_eq!((scaled.width, scaled.height), (800, 450));
        assert_eq!(scaled.rgb.len(), 800 * 450 * 3);
        Ok(())
    }

    #[test]
    fn downscaling_samples_the_nearest_pixels() -> Result<(), DesktopError> {
        // A 4x2 frame where every pixel is its x coordinate.
        let mut rgb = Vec::new();
        for _row in 0..2 {
            for column in 0..4_u8 {
                rgb.extend_from_slice(&[column, column, column]);
            }
        }
        let frame = Frame::new(4, 2, rgb)?;
        let scaled = downscale(&frame, (2, 1))?;
        assert_eq!((scaled.width, scaled.height), (2, 1));
        // Target x 0 samples source 0, target x 1 samples source 2.
        assert_eq!(scaled.rgb, vec![0, 0, 0, 2, 2, 2]);
        Ok(())
    }

    #[test]
    fn the_bmp_header_covers_the_encoded_rows() -> Result<(), DesktopError> {
        let frame = Frame::new(3, 2, vec![9; 18])?;
        let bmp = encode_bmp(&frame)?;
        assert_eq!(bmp.get(..2), Some(b"BM".as_slice()));
        let declared = bmp
            .get(2..6)
            .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
            .map(u32::from_le_bytes);
        assert_eq!(declared, u32::try_from(bmp.len()).ok());
        let image_size = bmp
            .get(34..38)
            .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
            .map(u32::from_le_bytes);
        // A 3-pixel row is 9 bytes padded to 12; two rows are 24 bytes.
        assert_eq!(image_size, Some(24));
        assert_eq!(bmp.len(), 54 + 24);
        Ok(())
    }

    #[test]
    fn an_empty_frame_cannot_be_encoded() {
        let empty = Frame {
            width: 0,
            height: 0,
            rgb: Vec::new(),
        };
        assert!(matches!(
            encode_bmp(&empty),
            Err(DesktopError::InvalidInput(_))
        ));
    }
}
