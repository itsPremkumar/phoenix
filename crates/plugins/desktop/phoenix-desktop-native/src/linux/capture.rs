//! Monitor enumeration, screen capture and window queries over X11.
//!
//! Monitors come from `RandR` when the server supports it and from the X screen
//! geometry otherwise. Pixels come from MIT-SHM when the server offers
//! fd-passing segments and from the core `GetImage` request otherwise; both
//! decode through `x11rb`'s image helper. Frames are encoded as 24-bit BMP,
//! matching the Windows backend.

use std::borrow::Cow;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use phoenix_desktop_types::{
    CaptureRequest, DesktopError, MonitorInfo, Observation, ObservationId, PointerState, Rect,
    WindowInfo,
};
use x11rb::connection::Connection;
use x11rb::cookie::Cookie;
use x11rb::errors::{ConnectionError, ReplyError};
use x11rb::image::{BitsPerPixel, Image, ImageOrder, PixelLayout, ScanlinePad};
use x11rb::protocol::randr::ConnectionExt as RandrExt;
use x11rb::protocol::shm::{self, ConnectionExt as ShmExt};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as XprotoExt, ImageFormat, KeyButMask, MapState,
    QueryPointerReply, Visualtype, Window,
};
use x11rb::rust_connection::RustConnection;
use x11rb::x11_utils::TryParse;

use super::connection::{connection_error, id_error, reply, reply_error, X11Client};
use super::pixels::{self, Frame};
use super::util::{first_u32, Region};
use crate::title::bounded_title;

/// Upper bound on the monitors one enumeration describes.
const MAX_MONITORS: usize = 32;

/// Upper bound on the windows one enumeration describes.
const MAX_WINDOWS: usize = 64;

/// The MIT-SHM minor version that added fd-passing segments.
const SHM_FD_PASSING_MINOR: u16 = 2;

/// Long length of a property read, in 32-bit units.
const PROPERTY_LONG_LENGTH: u32 = 64;

/// The property format of byte strings.
const PROPERTY_FORMAT_BYTES: u8 = 8;

/// The number of bits in one byte.
const BITS_PER_BYTE: u64 = 8;

/// The title and bounds of one X11 window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowDetails {
    /// Window title, possibly empty.
    pub(crate) title: String,
    /// Window bounds in root coordinates.
    pub(crate) bounds: Rect,
}

/// The monitors attached to the desktop.
///
/// # Errors
///
/// Returns [`DesktopError`] when the connection fails; `RandR` failures fall
/// back to the X screen geometry.
pub(crate) fn monitors(client: &X11Client) -> Result<Vec<MonitorInfo>, DesktopError> {
    if client.extensions().randr {
        match randr_monitors(client) {
            Ok(monitors) if !monitors.is_empty() => return Ok(monitors),
            Ok(_) => tracing::debug!("RandR reported no monitors; using the X screen"),
            Err(error) => {
                tracing::debug!(%error, "RandR monitor enumeration failed; using the X screen");
            }
        }
    }
    screen_monitors(client)
}

/// The monitors `RandR` reports, primary first.
fn randr_monitors(client: &X11Client) -> Result<Vec<MonitorInfo>, DesktopError> {
    let reply = reply(
        "RandR monitor query",
        client.connection().randr_get_monitors(client.root(), true),
    )?;
    let mut described = Vec::new();
    for (index, monitor) in reply.monitors.iter().take(MAX_MONITORS).enumerate() {
        let bounds = Rect {
            x: i32::from(monitor.x),
            y: i32::from(monitor.y),
            width: u32::from(monitor.width),
            height: u32::from(monitor.height),
        };
        if !bounds.is_valid() {
            continue;
        }
        let id = if monitor.name == x11rb::NONE {
            format!("monitor-{index}")
        } else {
            atom_name(client, monitor.name)?
        };
        described.push((
            monitor.primary,
            MonitorInfo {
                id,
                bounds,
                // X11 has no per-monitor scale factor: coordinates are
                // already device pixels, and Xft DPI is global.
                scale: 1.0,
            },
        ));
    }
    // The primary monitor is listed first so an unnamed capture request
    // selects it.
    described.sort_by_key(|(primary, _monitor)| !*primary);
    Ok(described
        .into_iter()
        .map(|(_primary, monitor)| monitor)
        .collect())
}

/// The name of an atom.
fn atom_name(client: &X11Client, atom: Atom) -> Result<String, DesktopError> {
    let reply = reply("atom name", client.connection().get_atom_name(atom))?;
    Ok(String::from_utf8_lossy(&reply.name).into_owned())
}

/// The whole X screen as one monitor.
fn screen_monitors(client: &X11Client) -> Result<Vec<MonitorInfo>, DesktopError> {
    let screen = client.screen()?;
    Ok(vec![MonitorInfo {
        id: format!("screen{}", client.screen_num()),
        bounds: Rect {
            x: 0,
            y: 0,
            width: u32::from(screen.width_in_pixels),
            height: u32::from(screen.height_in_pixels),
        },
        scale: 1.0,
    }])
}

/// Pick the named monitor, or the first (primary) one when no id is given.
fn select_monitor<'a>(
    monitors: &'a [MonitorInfo],
    monitor_id: Option<&str>,
) -> Result<&'a MonitorInfo, DesktopError> {
    if let Some(id) = monitor_id {
        return monitors
            .iter()
            .find(|monitor| monitor.id == id)
            .ok_or_else(|| DesktopError::InvalidInput(format!("unknown monitor `{id}`")));
    }
    monitors
        .first()
        .ok_or_else(|| DesktopError::Unsupported("no monitors are attached to this desktop".into()))
}

/// Reject a zero-sized `max_size` before any display work.
fn checked_max_size(max_size: Option<(u32, u32)>) -> Result<(), DesktopError> {
    match max_size {
        Some((width, height)) if width == 0 || height == 0 => Err(DesktopError::InvalidInput(
            "max_size must be at least 1x1 pixels".into(),
        )),
        _ => Ok(()),
    }
}

/// Capture one monitor and issue the next observation id.
///
/// # Errors
///
/// Returns [`DesktopError::InvalidInput`] for a zero-sized `max_size` or an
/// unknown monitor id and [`DesktopError`] when the desktop cannot be read.
pub(crate) fn grab(
    client: &X11Client,
    next_id: &AtomicU64,
    request: &CaptureRequest,
) -> Result<Observation, DesktopError> {
    checked_max_size(request.max_size)?;
    let monitors = monitors(client)?;
    let monitor = select_monitor(&monitors, request.monitor_id.as_deref())?;
    let bounds = monitor.bounds;
    let frame = capture_bounds(client, bounds, request.max_size)?;
    let pointer = pointer(client)?;
    let active_window = active_window(client)?;
    Ok(Observation {
        id: ObservationId(next_id.fetch_add(1, Ordering::Relaxed)),
        at_ms: now_ms(),
        monitors,
        bounds,
        frame: Some(frame),
        pointer,
        active_window,
    })
}

/// Capture `bounds`, downscale to `max_size` and encode as BMP.
fn capture_bounds(
    client: &X11Client,
    bounds: Rect,
    max_size: Option<(u32, u32)>,
) -> Result<Vec<u8>, DesktopError> {
    let screen = client.screen()?;
    let screen_bounds = Rect {
        x: 0,
        y: 0,
        width: u32::from(screen.width_in_pixels),
        height: u32::from(screen.height_in_pixels),
    };
    let region = Region::new(bounds, screen_bounds)?;
    let image = read_image(client, region)?;
    let mut frame = decode(client, &image)?;
    if let Some(max_size) = max_size {
        frame = pixels::downscale(&frame, max_size)?;
    }
    pixels::encode_bmp(&frame)
}

/// Read the pixels of `region`, preferring MIT-SHM.
fn read_image(client: &X11Client, region: Region) -> Result<Image<'static>, DesktopError> {
    if client.extensions().shm {
        match shm_image(client, region) {
            Ok(image) => return Ok(image),
            Err(error) => tracing::debug!(%error, "MIT-SHM capture failed; using GetImage"),
        }
    }
    core_image(client, region)
}

/// Read the pixels with the core `GetImage` request.
fn core_image(client: &X11Client, region: Region) -> Result<Image<'static>, DesktopError> {
    let (image, _visual) = Image::get(
        client.connection(),
        client.root(),
        region.x,
        region.y,
        region.width,
        region.height,
    )
    .map_err(|error| reply_error("GetImage capture", &error))?;
    Ok(image)
}

/// A MIT-SHM segment that detaches from the server when dropped.
struct Segment<'a> {
    id: shm::Seg,
    file: File,
    connection: &'a RustConnection,
}

impl Drop for Segment<'_> {
    fn drop(&mut self) {
        match self.connection.shm_detach(self.id) {
            Ok(cookie) => cookie.ignore_error(),
            Err(error) => {
                tracing::warn!(?error, "the MIT-SHM segment could not be detached");
            }
        };
    }
}
/// Read the pixels through a fd-passing MIT-SHM segment.
fn shm_image(client: &X11Client, region: Region) -> Result<Image<'static>, DesktopError> {
    let connection = client.connection();
    let version = reply("MIT-SHM version query", connection.shm_query_version())?;
    if version.minor_version < SHM_FD_PASSING_MINOR {
        return Err(DesktopError::Unsupported(format!(
            "MIT-SHM {}.{} does not support fd-passing segments",
            version.major_version, version.minor_version
        )));
    }
    let (bits_per_pixel, scanline_pad) = pixmap_format(client)?;
    let row_bits = u64::from(region.width).checked_mul(u64::from(bits_per_pixel));
    let row_bits = row_bits
        .ok_or_else(|| DesktopError::InvalidInput("the capture region is too large".into()))?;
    let pad = u64::from(scanline_pad);
    let bytes_per_unit = pad
        .checked_div(BITS_PER_BYTE)
        .ok_or_else(|| DesktopError::InvalidInput("the X11 scanline padding is zero".into()))?;
    let stride = row_bits
        .div_ceil(pad)
        .checked_mul(bytes_per_unit)
        .ok_or_else(|| DesktopError::InvalidInput("the capture region is too large".into()))?;
    let size = stride
        .checked_mul(u64::from(region.height))
        .ok_or_else(|| DesktopError::InvalidInput("the capture region is too large".into()))?;
    let size = u32::try_from(size)
        .map_err(|_| DesktopError::InvalidInput("the capture region is too large".into()))?;
    let id = connection
        .generate_id()
        .map_err(|error| id_error("MIT-SHM segment", &error))?;
    let created = connection
        .shm_create_segment(id, size, false)
        .map_err(|error| connection_error("MIT-SHM segment", &error))?
        .reply()
        .map_err(|error| reply_error("MIT-SHM segment", &error))?;
    if created.nfd != 1 {
        return Err(DesktopError::Unsupported(format!(
            "the MIT-SHM segment reply carried {} file descriptors",
            created.nfd
        )));
    }
    let segment = Segment {
        id,
        file: File::from(created.shm_fd),
        connection,
    };
    let image_reply = reply(
        "MIT-SHM image",
        connection.shm_get_image(
            client.root(),
            region.x,
            region.y,
            region.width,
            region.height,
            u32::MAX,
            ImageFormat::Z_PIXMAP.into(),
            segment.id,
            0,
        ),
    )?;
    if image_reply.size > size {
        return Err(DesktopError::Io(std::io::Error::other(format!(
            "the shared-memory image is {} bytes but the segment holds {size}",
            image_reply.size
        ))));
    }
    let length = usize::try_from(image_reply.size)
        .map_err(|_| DesktopError::InvalidInput("the shared-memory image is too large".into()))?;
    let mut data = vec![0; length];
    segment.file.read_exact_at(&mut data, 0)?;
    // `segment` detaches from the server when it drops at the end of scope.
    build_image(client, region.width, region.height, image_reply.depth, data)
}

/// The root depth's bits per pixel and scanline padding.
fn pixmap_format(client: &X11Client) -> Result<(u8, u8), DesktopError> {
    let depth = client.screen()?.root_depth;
    client
        .connection()
        .setup()
        .pixmap_formats
        .iter()
        .find(|format| format.depth == depth)
        .map(|format| (format.bits_per_pixel, format.scanline_pad))
        .ok_or_else(|| {
            DesktopError::Unsupported(format!(
                "the X server does not describe a pixmap format for depth {depth}"
            ))
        })
}

/// Build an image from raw server pixels.
fn build_image(
    client: &X11Client,
    width: u16,
    height: u16,
    depth: u8,
    data: Vec<u8>,
) -> Result<Image<'static>, DesktopError> {
    let (bits_per_pixel, scanline_pad) = pixmap_format(client)?;
    let scanline_pad = ScanlinePad::try_from(scanline_pad).map_err(|error| {
        DesktopError::Unsupported(format!(
            "the X11 scanline padding is not supported: {error}"
        ))
    })?;
    let bits_per_pixel = BitsPerPixel::try_from(bits_per_pixel).map_err(|error| {
        DesktopError::Unsupported(format!("the X11 pixel size is not supported: {error}"))
    })?;
    let byte_order =
        ImageOrder::try_from(client.connection().setup().image_byte_order).map_err(|error| {
            DesktopError::Unsupported(format!(
                "the X11 image byte order is not supported: {error}"
            ))
        })?;
    Image::new(
        width,
        height,
        scanline_pad,
        depth,
        bits_per_pixel,
        byte_order,
        Cow::Owned(data),
    )
    .map_err(|error| DesktopError::Unsupported(format!("the captured image is malformed: {error}")))
}

/// The root window's visual description.
fn root_visual(client: &X11Client) -> Result<Visualtype, DesktopError> {
    let screen = client.screen()?;
    screen
        .allowed_depths
        .iter()
        .flat_map(|depth| &depth.visuals)
        .find(|visual| visual.visual_id == screen.root_visual)
        .copied()
        .ok_or_else(|| {
            DesktopError::Unsupported(
                "the X server does not describe the root window visual".into(),
            )
        })
}

/// True when the image is 32-bit little-endian `BGRX`, which needs no decoding.
fn is_bgrx(visual: &Visualtype, image: &Image<'_>) -> bool {
    image.bits_per_pixel() == BitsPerPixel::B32
        && image.byte_order() == ImageOrder::LsbFirst
        && visual.red_mask == 0x00ff_0000
        && visual.green_mask == 0x0000_ff00
        && visual.blue_mask == 0x0000_00ff
}

/// Decode an image into an RGB frame.
fn decode(client: &X11Client, image: &Image<'_>) -> Result<Frame, DesktopError> {
    let visual = root_visual(client)?;
    let layout = PixelLayout::from_visual_type(visual).map_err(|error| {
        DesktopError::Unsupported(format!("the X11 root visual cannot be decoded: {error}"))
    })?;
    let width = u32::from(image.width());
    let height = u32::from(image.height());
    if is_bgrx(&visual, image) {
        let rgb = pixels::bgrx_to_rgb(image.data())?;
        return Frame::new(width, height, rgb);
    }
    let capacity = usize::try_from(
        u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|pixels| pixels.checked_mul(3))
            .ok_or_else(|| DesktopError::InvalidInput("the captured frame is too large".into()))?,
    )
    .map_err(|_| DesktopError::InvalidInput("the captured frame is too large".into()))?;
    let mut rgb = Vec::with_capacity(capacity);
    for y in 0..image.height() {
        for x in 0..image.width() {
            let (red, green, blue) = layout.decode(image.get_pixel(x, y));
            rgb.extend_from_slice(&[
                pixels::channel(red),
                pixels::channel(green),
                pixels::channel(blue),
            ]);
        }
    }
    Frame::new(width, height, rgb)
}

/// The root pointer location and button mask.
///
/// # Errors
///
/// Returns [`DesktopError`] when the pointer query fails.
pub(crate) fn query_pointer(client: &X11Client) -> Result<QueryPointerReply, DesktopError> {
    reply(
        "pointer query",
        client.connection().query_pointer(client.root()),
    )
}

/// The pointer state.
///
/// # Errors
///
/// Returns [`DesktopError`] when the pointer query fails.
pub(crate) fn pointer(client: &X11Client) -> Result<Option<PointerState>, DesktopError> {
    let reply = query_pointer(client)?;
    if !reply.same_screen {
        return Ok(None);
    }
    Ok(Some(PointerState {
        x: i32::from(reply.root_x),
        y: i32::from(reply.root_y),
        left: reply.mask.contains(KeyButMask::BUTTON1),
        right: reply.mask.contains(KeyButMask::BUTTON3),
    }))
}

/// The id of the active window, if the desktop reports one.
///
/// Reads `_NET_ACTIVE_WINDOW` from the root and falls back to the keyboard
/// focus.
///
/// # Errors
///
/// Returns [`DesktopError`] when the property or focus query fails.
pub(crate) fn active_window_id(client: &X11Client) -> Result<Option<Window>, DesktopError> {
    if let Some(window) = root_window_property(client, client.atoms().net_active_window)? {
        if window != x11rb::NONE {
            return Ok(Some(window));
        }
    }
    let reply = reply("input focus", client.connection().get_input_focus())?;
    if reply.focus == x11rb::NONE || reply.focus == client.root() {
        return Ok(None);
    }
    Ok(Some(reply.focus))
}

/// The first window id stored in a root-window property.
fn root_window_property(
    client: &X11Client,
    property: Atom,
) -> Result<Option<Window>, DesktopError> {
    let reply = reply(
        "root window property",
        client
            .connection()
            .get_property(false, client.root(), property, AtomEnum::WINDOW, 0, 1),
    )?;
    Ok(first_u32(&reply.value))
}

/// The active window described for the contract.
///
/// # Errors
///
/// Returns [`DesktopError`] when the active window cannot be queried.
pub(crate) fn active_window(client: &X11Client) -> Result<Option<WindowInfo>, DesktopError> {
    let Some(window) = active_window_id(client)? else {
        return Ok(None);
    };
    let Some(details) = window_details(client, window)? else {
        return Ok(None);
    };
    Ok(Some(WindowInfo {
        title: details.title,
        bounds: details.bounds,
        focused: true,
    }))
}

/// Run one request against a window that may vanish, treating an X error as
/// absence.
fn window_request<T>(
    operation: &str,
    cookie: Result<Cookie<'_, RustConnection, T>, ConnectionError>,
) -> Result<Option<T>, DesktopError>
where
    T: TryParse,
{
    let cookie = cookie.map_err(|error| connection_error(operation, &error))?;
    match cookie.reply() {
        Ok(reply) => Ok(Some(reply)),
        Err(ReplyError::X11Error(error)) => {
            tracing::debug!(
                ?error,
                operation,
                "the window disappeared during the request"
            );
            Ok(None)
        }
        Err(error) => Err(reply_error(operation, &error)),
    }
}

/// The title and bounds of `window`, if it still exists.
///
/// # Errors
///
/// Returns [`DesktopError`] for transport failures; a window that disappeared
/// is reported as `None`.
pub(crate) fn window_details(
    client: &X11Client,
    window: Window,
) -> Result<Option<WindowDetails>, DesktopError> {
    let connection = client.connection();
    let Some(geometry) = window_request("window geometry", connection.get_geometry(window))? else {
        return Ok(None);
    };
    let Some(translated) = window_request(
        "window translation",
        connection.translate_coordinates(window, client.root(), 0, 0),
    )?
    else {
        return Ok(None);
    };
    let bounds = Rect {
        x: i32::from(translated.dst_x),
        y: i32::from(translated.dst_y),
        width: u32::from(geometry.width),
        height: u32::from(geometry.height),
    };
    if !bounds.is_valid() {
        return Ok(None);
    }
    Ok(Some(WindowDetails {
        title: window_title(client, window)?,
        bounds,
    }))
}

/// The title of `window`, preferring `_NET_WM_NAME` over `WM_NAME`.
fn window_title(client: &X11Client, window: Window) -> Result<String, DesktopError> {
    let atoms = client.atoms();
    if let Some(title) = window_property(client, window, atoms.net_wm_name, atoms.utf8_string)? {
        return Ok(bounded_title(&String::from_utf8_lossy(&title)));
    }
    let Some(title) = window_property(
        client,
        window,
        AtomEnum::WM_NAME.into(),
        AtomEnum::ANY.into(),
    )?
    else {
        return Ok(String::new());
    };
    Ok(bounded_title(&String::from_utf8_lossy(&title)))
}

/// One byte-string property of `window`.
fn window_property(
    client: &X11Client,
    window: Window,
    property: Atom,
    type_: Atom,
) -> Result<Option<Vec<u8>>, DesktopError> {
    let Some(reply) = window_request(
        "window property",
        client
            .connection()
            .get_property(false, window, property, type_, 0, PROPERTY_LONG_LENGTH),
    )?
    else {
        return Ok(None);
    };
    if reply.format == PROPERTY_FORMAT_BYTES && !reply.value.is_empty() {
        Ok(Some(reply.value))
    } else {
        Ok(None)
    }
}

/// True when `window` is viewable.
///
/// # Errors
///
/// Returns [`DesktopError`] when the attributes cannot be queried.
pub(crate) fn is_viewable(client: &X11Client, window: Window) -> Result<bool, DesktopError> {
    let Some(attributes) = window_request(
        "window attributes",
        client.connection().get_window_attributes(window),
    )?
    else {
        return Ok(false);
    };
    Ok(attributes.map_state == MapState::VIEWABLE)
}

/// The viewable top-level windows, in server stacking order.
///
/// # Errors
///
/// Returns [`DesktopError`] when the window tree or the active window cannot
/// be queried.
pub(crate) fn top_level_windows(client: &X11Client) -> Result<Vec<WindowInfo>, DesktopError> {
    let tree = reply("window tree", client.connection().query_tree(client.root()))?;
    let active = active_window_id(client)?;
    let mut described = Vec::new();
    for child in tree.children.iter().take(MAX_WINDOWS) {
        if !is_viewable(client, *child)? {
            continue;
        }
        if let Some(details) = window_details(client, *child)? {
            described.push(WindowInfo {
                title: details.title,
                bounds: details.bounds,
                focused: active == Some(*child),
            });
        }
    }
    Ok(described)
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

    use phoenix_desktop_types::{CaptureRequest, DesktopError, MonitorInfo, ObservationId, Rect};

    use super::{active_window, checked_max_size, grab, monitors, pointer, select_monitor};
    use crate::linux::connection::X11Client;
    use crate::linux::connection::X11Connection;

    /// Run `operation` on a fresh, non-shared connection.
    fn with_connection<T>(
        operation: impl FnOnce(&X11Client) -> Result<T, DesktopError>,
    ) -> Result<T, DesktopError> {
        X11Connection::new().with_client(operation)
    }

    fn sample_monitor(id: &str, x: i32) -> MonitorInfo {
        MonitorInfo {
            id: id.into(),
            bounds: Rect {
                x,
                y: 0,
                width: 100,
                height: 100,
            },
            scale: 1.0,
        }
    }

    #[test]
    fn monitor_selection_prefers_the_named_monitor() {
        let monitors = vec![sample_monitor("first", 0), sample_monitor("second", 100)];
        assert!(matches!(
            select_monitor(&monitors, Some("second")),
            Ok(monitor) if monitor.id == "second"
        ));
        assert!(matches!(
            select_monitor(&monitors, None),
            Ok(monitor) if monitor.id == "first"
        ));
        assert!(matches!(
            select_monitor(&monitors, Some("missing")),
            Err(DesktopError::InvalidInput(_))
        ));
        assert!(matches!(
            select_monitor(&[], None),
            Err(DesktopError::Unsupported(_))
        ));
    }

    #[test]
    fn a_zero_sized_max_size_is_invalid() {
        for max_size in [(0, 600), (800, 0), (0, 0)] {
            assert!(matches!(
                checked_max_size(Some(max_size)),
                Err(DesktopError::InvalidInput(_))
            ));
        }
        assert!(checked_max_size(None).is_ok());
        assert!(checked_max_size(Some((1, 1))).is_ok());
    }

    #[test]
    fn monitors_are_enumerable_or_the_desktop_is_unavailable() -> Result<(), DesktopError> {
        match with_connection(monitors) {
            Ok(monitors) => {
                assert_ne!(monitors, Vec::new());
                for monitor in monitors {
                    assert_ne!(monitor.id, "");
                    assert!(monitor.bounds.is_valid());
                    assert!(monitor.scale > 0.0);
                }
            }
            Err(
                DesktopError::Unsupported(_)
                | DesktopError::Io(_)
                | DesktopError::PermissionDenied(_),
            ) => {}
            Err(error) => return Err(error),
        }
        Ok(())
    }

    #[test]
    fn capture_is_a_bmp_frame_or_a_typed_error() -> Result<(), DesktopError> {
        let next = AtomicU64::new(1);
        match with_connection(|client| grab(client, &next, &CaptureRequest::default())) {
            Ok(observation) => {
                assert_eq!(observation.id, ObservationId(1));
                assert!(observation.bounds.is_valid());
                assert!(observation
                    .frame
                    .as_ref()
                    .is_some_and(|frame| frame.starts_with(b"BM")));
            }
            Err(
                DesktopError::Unsupported(_)
                | DesktopError::Io(_)
                | DesktopError::PermissionDenied(_),
            ) => {}
            Err(error) => return Err(error),
        }
        Ok(())
    }

    #[test]
    fn an_unknown_monitor_is_a_typed_error() -> Result<(), DesktopError> {
        let next = AtomicU64::new(1);
        let request = CaptureRequest {
            monitor_id: Some("no-such-monitor".into()),
            max_size: None,
        };
        match with_connection(|client| grab(client, &next, &request)) {
            Err(DesktopError::InvalidInput(_) | DesktopError::Unsupported(_)) => Ok(()),
            Ok(_) => Err(DesktopError::InvalidInput(
                "an unknown monitor was accepted".into(),
            )),
            Err(error) => Err(error),
        }
    }

    #[test]
    fn the_active_window_is_typed() -> Result<(), DesktopError> {
        match with_connection(active_window) {
            Ok(Some(window)) => {
                assert!(window.focused);
                assert!(window.bounds.is_valid());
            }
            Ok(None)
            | Err(
                DesktopError::Unsupported(_)
                | DesktopError::Io(_)
                | DesktopError::PermissionDenied(_),
            ) => {}
            Err(error) => return Err(error),
        }
        Ok(())
    }

    #[test]
    fn the_pointer_is_typed() -> Result<(), DesktopError> {
        match with_connection(pointer) {
            Ok(Some(state)) => {
                // Root coordinates are never negative.
                assert!(state.x >= 0);
                assert!(state.y >= 0);
            }
            Ok(None)
            | Err(
                DesktopError::Unsupported(_)
                | DesktopError::Io(_)
                | DesktopError::PermissionDenied(_),
            ) => {}
            Err(error) => return Err(error),
        }
        Ok(())
    }
}
