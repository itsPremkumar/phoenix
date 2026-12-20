//! Monitor enumeration, screen capture and foreground-window queries.
//!
//! Every operation here is served by the safe `xcap` wrappers. Capture is the
//! primary monitor (or a named one), encoded as a 24-bit BMP frame.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use phoenix_desktop_types::{
    CaptureRequest, DesktopError, MonitorInfo, Observation, ObservationId, Rect, WindowInfo,
};
use xcap::image::{imageops, RgbaImage};
use xcap::{Monitor, Window};

use crate::title::bounded_title;

/// Bytes per pixel in the 24-bit BMP frame.
const BGR_BYTES_PER_PIXEL: u64 = 3;

/// Size of the BMP file header plus the DIB header.
const BMP_HEADER_SIZE: u32 = 14 + 40;

/// Size of the BITMAPINFOHEADER that follows the file header.
const BMP_DIB_HEADER_SIZE: u32 = 40;

/// Bit depth of the encoded frame.
const BGR_BITS_PER_PIXEL: u16 = 24;

/// Nominal pixels per meter written to the BMP header (72 DPI).
const BMP_PIXELS_PER_METER: u32 = 2835;

/// Turn an `xcap` failure into a typed desktop error.
fn platform_error(operation: &str, error: &xcap::XCapError) -> DesktopError {
    DesktopError::Io(std::io::Error::other(format!(
        "{operation} failed: {error}"
    )))
}

/// The monitored desktop geometry reported as typed monitor records.
///
/// # Errors
///
/// Returns [`DesktopError::Unsupported`] when the session has no desktop to
/// enumerate, and [`DesktopError::Io`] when a monitor property cannot be read.
pub(super) fn monitors() -> Result<Vec<MonitorInfo>, DesktopError> {
    let monitors = Monitor::all().map_err(|error| {
        DesktopError::Unsupported(format!("could not enumerate monitors: {error}"))
    })?;
    if monitors.is_empty() {
        return Err(DesktopError::Unsupported(
            "no monitors are attached to this desktop".into(),
        ));
    }
    monitors.iter().map(monitor_info).collect()
}

/// Describe one `xcap` monitor.
fn monitor_info(monitor: &Monitor) -> Result<MonitorInfo, DesktopError> {
    let scale = monitor
        .scale_factor()
        .map_err(|error| platform_error("monitor scale", &error))?;
    Ok(MonitorInfo {
        id: monitor
            .name()
            .map_err(|error| platform_error("monitor name", &error))?,
        bounds: monitor_bounds(monitor)?,
        scale: f64::from(scale),
    })
}

/// The pixel bounds of one `xcap` monitor.
fn monitor_bounds(monitor: &Monitor) -> Result<Rect, DesktopError> {
    Ok(Rect {
        x: monitor
            .x()
            .map_err(|error| platform_error("monitor x", &error))?,
        y: monitor
            .y()
            .map_err(|error| platform_error("monitor y", &error))?,
        width: monitor
            .width()
            .map_err(|error| platform_error("monitor width", &error))?,
        height: monitor
            .height()
            .map_err(|error| platform_error("monitor height", &error))?,
    })
}

/// Pick the named monitor, or the primary one when no id is given.
fn select_monitor<'a>(
    monitors: &'a [Monitor],
    monitor_id: Option<&str>,
) -> Result<&'a Monitor, DesktopError> {
    if let Some(id) = monitor_id {
        return monitors
            .iter()
            .find(|monitor| matches!(monitor.name(), Ok(name) if name == id))
            .ok_or_else(|| DesktopError::InvalidInput(format!("unknown monitor `{id}`")));
    }
    let primary = monitors
        .iter()
        .find(|monitor| matches!(monitor.is_primary(), Ok(true)));
    primary
        .or_else(|| monitors.first())
        .ok_or_else(|| DesktopError::Unsupported("no monitors are attached to this desktop".into()))
}

/// Capture one monitor and issue the next observation id.
///
/// # Errors
///
/// Returns [`DesktopError::InvalidInput`] for a zero-sized `max_size` or an
/// unknown monitor id, [`DesktopError::Unsupported`] when no desktop is
/// attached, and [`DesktopError::Io`] when pixels or window state cannot be
/// read.
pub(super) fn grab(
    next_id: &AtomicU64,
    request: &CaptureRequest,
) -> Result<Observation, DesktopError> {
    if let Some((width, height)) = request.max_size {
        if width == 0 || height == 0 {
            return Err(DesktopError::InvalidInput(
                "max_size must be at least 1x1 pixels".into(),
            ));
        }
    }
    let all_monitors = Monitor::all().map_err(|error| {
        DesktopError::Unsupported(format!("could not enumerate monitors: {error}"))
    })?;
    if all_monitors.is_empty() {
        return Err(DesktopError::Unsupported(
            "no monitors are attached to this desktop".into(),
        ));
    }
    let monitor = select_monitor(&all_monitors, request.monitor_id.as_deref())?;
    let bounds = monitor_bounds(monitor)?;
    let image = monitor
        .capture_image()
        .map_err(|error| platform_error("screen capture", &error))?;
    let image = match request.max_size {
        Some(max_size) => downscale(image, max_size),
        None => image,
    };
    let frame = encode_bmp(&image)?;
    let monitors = all_monitors
        .iter()
        .map(monitor_info)
        .collect::<Result<Vec<_>, _>>()?;
    let active_window = foreground_window()?;
    Ok(Observation {
        id: ObservationId(next_id.fetch_add(1, Ordering::Relaxed)),
        at_ms: now_ms(),
        monitors,
        bounds,
        frame: Some(frame),
        // The safe backend cannot read button state; see `super::input::pointer`.
        pointer: None,
        active_window,
    })
}

/// Visible top-level windows in z order.
///
/// # Errors
///
/// Returns [`DesktopError::Unsupported`] when the platform cannot enumerate
/// windows.
pub(super) fn windows() -> Result<Vec<Window>, DesktopError> {
    Window::all()
        .map_err(|error| DesktopError::Unsupported(format!("could not enumerate windows: {error}")))
}

/// Describe one `xcap` window.
///
/// # Errors
///
/// Returns [`DesktopError::Io`] when a window property cannot be read.
pub(super) fn window_info(window: &Window) -> Result<WindowInfo, DesktopError> {
    let title = window
        .title()
        .map_err(|error| platform_error("window title", &error))?;
    Ok(WindowInfo {
        title: bounded_title(&title),
        bounds: Rect {
            x: window
                .x()
                .map_err(|error| platform_error("window x", &error))?,
            y: window
                .y()
                .map_err(|error| platform_error("window y", &error))?,
            width: window
                .width()
                .map_err(|error| platform_error("window width", &error))?,
            height: window
                .height()
                .map_err(|error| platform_error("window height", &error))?,
        },
        focused: window
            .is_focused()
            .map_err(|error| platform_error("window focus state", &error))?,
    })
}

/// The focused window, if the desktop reports one.
///
/// # Errors
///
/// Returns [`DesktopError::Unsupported`] when windows cannot be enumerated and
/// [`DesktopError::Io`] when a window property cannot be read.
pub(super) fn foreground_window() -> Result<Option<WindowInfo>, DesktopError> {
    for window in windows()? {
        let info = window_info(&window)?;
        if info.focused {
            return Ok(Some(info));
        }
    }
    Ok(None)
}

/// Shrink `image` to fit `max_size` while preserving its aspect ratio.
fn downscale(image: RgbaImage, max_size: (u32, u32)) -> RgbaImage {
    let (width, height) = image.dimensions();
    let (max_width, max_height) = max_size;
    if width <= max_width && height <= max_height {
        return image;
    }
    let (width, height) = fit_dimensions(width, height, max_size);
    imageops::resize(&image, width, height, imageops::FilterType::Nearest)
}

/// Dimensions scaled down to fit `max_size`, never upscaled.
fn fit_dimensions(width: u32, height: u32, max_size: (u32, u32)) -> (u32, u32) {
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

/// A frame whose BMP encoding would overflow 32-bit sizes.
fn frame_too_large(width: u32, height: u32) -> DesktopError {
    DesktopError::InvalidInput(format!(
        "the {width}x{height} frame does not fit a BMP image"
    ))
}

/// Encode an RGBA frame as a bottom-up 24-bit BMP.
///
/// # Errors
///
/// Returns [`DesktopError::InvalidInput`] when the image is empty or its BMP
/// encoding would overflow 32-bit sizes.
fn encode_bmp(image: &RgbaImage) -> Result<Vec<u8>, DesktopError> {
    let width = image.width();
    let height = image.height();
    if width == 0 || height == 0 {
        return Err(DesktopError::InvalidInput(
            "the captured frame has no pixels".into(),
        ));
    }
    let row_bytes = u64::from(width)
        .checked_mul(BGR_BYTES_PER_PIXEL)
        .ok_or_else(|| frame_too_large(width, height))?;
    let padded_row = row_bytes
        .checked_add(3)
        .and_then(|bytes| bytes.checked_div(4))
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
    let stride = usize::try_from(width)
        .ok()
        .and_then(|width| width.checked_mul(4))
        .ok_or_else(|| frame_too_large(width, height))?;

    let mut file = Vec::new();
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&file_size.to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&BMP_HEADER_SIZE.to_le_bytes());
    file.extend_from_slice(&BMP_DIB_HEADER_SIZE.to_le_bytes());
    file.extend_from_slice(&width.to_le_bytes());
    file.extend_from_slice(&height.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&BGR_BITS_PER_PIXEL.to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&image_size.to_le_bytes());
    file.extend_from_slice(&BMP_PIXELS_PER_METER.to_le_bytes());
    file.extend_from_slice(&BMP_PIXELS_PER_METER.to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    // BMP rows are bottom-up, and each row is padded to a four-byte boundary.
    for row in image.as_raw().chunks_exact(stride).rev() {
        for pixel in row.chunks_exact(4) {
            if let [red, green, blue, _alpha] = pixel {
                file.push(*blue);
                file.push(*green);
                file.push(*red);
            }
        }
        file.extend(std::iter::repeat_n(0, padding));
    }
    Ok(file)
}

/// Milliseconds since the Unix epoch; a clock before the epoch reports zero.
fn now_ms() -> u64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        Err(_) => 0,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU64;

    use phoenix_desktop_types::{CaptureRequest, DesktopError, ObservationId};
    use xcap::image::RgbaImage;

    use super::{encode_bmp, fit_dimensions, grab, monitors};

    #[test]
    fn monitors_are_enumerable_or_the_desktop_is_unavailable() -> Result<(), DesktopError> {
        match monitors() {
            Ok(monitors) => {
                let mut checked = 0_usize;
                for monitor in monitors {
                    assert_ne!(monitor.id, "");
                    assert!(monitor.bounds.is_valid());
                    assert!(monitor.scale > 0.0);
                    checked += 1;
                }
                assert!(checked > 0, "the desktop reported no monitors");
            }
            Err(DesktopError::Unsupported(_)) => {}
            Err(error) => return Err(error),
        }
        Ok(())
    }

    #[test]
    fn capture_matches_the_requested_monitor_and_increments_ids() -> Result<(), DesktopError> {
        let next = AtomicU64::new(1);
        let monitors = match monitors() {
            Ok(monitors) => monitors,
            Err(DesktopError::Unsupported(_)) => {
                assert!(matches!(
                    grab(&next, &CaptureRequest::default()),
                    Err(DesktopError::Unsupported(_))
                ));
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let Some(monitor) = monitors.first() else {
            assert!(matches!(
                grab(&next, &CaptureRequest::default()),
                Err(DesktopError::Unsupported(_))
            ));
            return Ok(());
        };
        let request = CaptureRequest {
            monitor_id: Some(monitor.id.clone()),
            max_size: None,
        };
        let first = grab(&next, &request)?;
        assert_eq!(first.id, ObservationId(1));
        assert_eq!(first.bounds, monitor.bounds);
        assert!(first
            .frame
            .as_ref()
            .is_some_and(|frame| frame.starts_with(b"BM")));
        assert!(first
            .monitors
            .iter()
            .any(|candidate| candidate.id == monitor.id));
        let second = grab(&next, &request)?;
        assert_eq!(second.id, ObservationId(2));
        Ok(())
    }

    #[test]
    fn a_zero_sized_max_size_is_invalid_input_before_touching_the_desktop() {
        let next = AtomicU64::new(1);
        for max_size in [(0, 600), (800, 0)] {
            let request = CaptureRequest {
                monitor_id: None,
                max_size: Some(max_size),
            };
            assert!(matches!(
                grab(&next, &request),
                Err(DesktopError::InvalidInput(_))
            ));
        }
    }

    #[test]
    fn a_missing_monitor_is_a_typed_error() -> Result<(), DesktopError> {
        let next = AtomicU64::new(1);
        let request = CaptureRequest {
            monitor_id: Some("no-such-monitor".into()),
            max_size: None,
        };
        match grab(&next, &request) {
            Err(DesktopError::InvalidInput(_) | DesktopError::Unsupported(_)) => Ok(()),
            Ok(_) => Err(DesktopError::InvalidInput(
                "an unknown monitor was accepted".into(),
            )),
            Err(error) => Err(error),
        }
    }

    #[test]
    fn fitting_preserves_aspect_ratio_and_never_upscales() {
        assert_eq!(fit_dimensions(640, 480, (800, 600)), (640, 480));
        assert_eq!(fit_dimensions(1920, 1080, (800, 600)), (800, 450));
        assert_eq!(fit_dimensions(640, 480, (320, 600)), (320, 240));
        assert_eq!(fit_dimensions(100, 1000, (100, 100)), (10, 100));
    }

    #[test]
    fn the_bmp_header_covers_the_encoded_rows() -> Result<(), DesktopError> {
        let image = RgbaImage::from_pixel(3, 2, xcap::image::Rgba([1, 2, 3, 255]));
        let bmp = encode_bmp(&image)?;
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
        let image = RgbaImage::new(0, 0);
        assert!(matches!(
            encode_bmp(&image),
            Err(DesktopError::InvalidInput(_))
        ));
    }
}
