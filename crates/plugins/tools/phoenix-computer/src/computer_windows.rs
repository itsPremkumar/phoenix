#[cfg(windows)]
use crate::computer::ObservedElement;
use crate::computer::{ElementAction, Observation};

#[cfg(windows)]
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
#[cfg(windows)]
use xcap::Monitor;

#[derive(Debug, Default, Clone)]
pub struct CaptureHandles {
    pub handles: Vec<isize>,
}

#[cfg(windows)]
#[derive(Default)]
struct CaptureState {
    handles: Vec<isize>,
    elements: Vec<ObservedElement>,
}

#[cfg(windows)]
thread_local! {
    static CAPTURE_STATE: std::cell::RefCell<CaptureState> =
        std::cell::RefCell::new(CaptureState::default());
}

#[cfg(windows)]
/// # Errors
///
/// Returns an error when the thread-local capture state is unavailable.
pub fn capture(
    include_screenshot: bool,
) -> Result<(Observation, CaptureHandles, Option<Vec<u8>>), String> {
    // The Win32 callback receives only an opaque `Lparam`, so the state travels
    // through this thread's TLS instead of a pointer cast. The callback is a safe
    // `extern "system" fn`: it handles every handle the OS supplies, and the
    // individual Win32 calls that do have pointer preconditions keep their own
    // `unsafe` blocks.
    extern "system" fn on_window(window: Hwnd, _state: Lparam) -> Bool {
        let continued = CAPTURE_STATE.try_with(|state| {
            let Ok(mut state) = state.try_borrow_mut() else {
                return 0;
            };
            // SAFETY: `window` is a valid window handle supplied by `EnumWindows`.
            if unsafe { IsWindowVisible(window) } == 0 {
                return 1;
            }
            let mut title = [0u16; 512];
            // SAFETY: `title` is a writable 512-element buffer and `window` is valid.
            let length = unsafe {
                GetWindowTextW(
                    window,
                    title.as_mut_ptr(),
                    i32::try_from(title.len()).unwrap_or(i32::MAX),
                )
            };
            if length <= 0 {
                return 1;
            }
            let text = String::from_utf16_lossy(
                title
                    .get(..usize::try_from(length).unwrap_or(0))
                    .unwrap_or_default(),
            );
            if text.trim().is_empty() {
                return 1;
            }
            let Some(rect) = window_rect(window) else {
                return 1;
            };
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            if width <= 0 || height <= 0 {
                return 1;
            }
            if rect.left <= -20000 && rect.top <= -20000 {
                return 1;
            }
            let index = state.elements.len();
            state
                .handles
                .push(isize::try_from(window.expose_provenance()).unwrap_or(isize::MAX));
            state.elements.push(ObservedElement {
                index,
                role: "window".into(),
                label: truncate_chars(&text, 120),
                actionable: true,
            });
            1
        });
        // A thread shutting down its TLS cannot be mid-`EnumWindows`; stopping the
        // enumeration is the only sensible fallback if it ever were.
        continued.unwrap_or(0)
    }
    let (handles, elements) = CAPTURE_STATE
        .try_with(|state| {
            *state.borrow_mut() = CaptureState::default();
            // SAFETY: `on_window` matches the callback ABI; it ignores the
            // `Lparam` and reads this thread's `CAPTURE_STATE` during the
            // synchronous enumeration, so no pointer crosses the boundary.
            unsafe { EnumWindows(Some(on_window), Lparam(0)) };
            let mut state = state.borrow_mut();
            (
                std::mem::take(&mut state.handles),
                std::mem::take(&mut state.elements),
            )
        })
        .map_err(|_| "the window capture state is unavailable".to_string())?;

    let sentinel = uuid::Uuid::new_v4().simple().to_string();
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        });
    // SAFETY: `GetForegroundWindow` has no preconditions.
    let foreground = unsafe { GetForegroundWindow() };
    let window = if foreground.is_null() {
        "desktop".into()
    } else {
        let mut title = [0u16; 256];
        // SAFETY: `title` is a writable 256-element buffer and `foreground` is a
        // valid window handle.
        let length = unsafe { GetWindowTextW(foreground, title.as_mut_ptr(), 256) };
        if length > 0 {
            String::from_utf16_lossy(
                title
                    .get(..usize::try_from(length).unwrap_or(0))
                    .unwrap_or_default(),
            )
        } else {
            "desktop".into()
        }
    };
    let observation = Observation::capture(&sentinel, at, &window, elements);
    let screenshot = if include_screenshot {
        capture_desktop_bmp().ok()
    } else {
        None
    };
    Ok((observation, CaptureHandles { handles }, screenshot))
}

#[cfg(windows)]
fn capture_desktop_bmp() -> Result<Vec<u8>, String> {
    // `xcap` owns the Win32 capture calls now; errors are folded into the three
    // documented messages this function has always returned, because the test
    // contract is environment-independent and must not change.
    let monitors =
        Monitor::all().map_err(|_| "could not access the desktop device context".to_string())?;
    // The old GDI path captured the primary screen; xcap enumerates every
    // display, so prefer the primary monitor and fall back to the first one.
    let monitor = monitors
        .iter()
        .find(|monitor| monitor.is_primary().unwrap_or(false))
        .or_else(|| monitors.first())
        .ok_or_else(|| "the desktop has no measurable size".to_string())?;
    let image = monitor
        .capture_image()
        .map_err(|_| "the desktop capture returned no pixels".to_string())?;
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return Err("the desktop has no measurable size".into());
    }
    // Convert RGBA rows to the 24-bit BGR rows (padded to four bytes) that
    // `bmp_bytes` writes.
    let mut pixels = Vec::new();
    let stride = usize::try_from(width)
        .unwrap_or(usize::MAX)
        .saturating_mul(4);
    for row in image.as_raw().chunks_exact(stride) {
        for pixel in row.chunks_exact(4) {
            let [red, green, blue, _] = *pixel else {
                continue;
            };
            pixels.push(blue);
            pixels.push(green);
            pixels.push(red);
        }
        while !pixels.len().is_multiple_of(4) {
            pixels.push(0);
        }
    }
    Ok(bmp_bytes(&pixels, width, height))
}

#[cfg(windows)]
fn bmp_bytes(pixels: &[u8], width: u32, height: u32) -> Vec<u8> {
    let row = usize::try_from(width)
        .unwrap_or(usize::MAX)
        .saturating_mul(3)
        .div_ceil(4)
        .saturating_mul(4);
    let image_size =
        u32::try_from(row.saturating_mul(usize::try_from(height).unwrap_or(usize::MAX)))
            .unwrap_or(u32::MAX);
    let header_size = 14u32 + 40u32;
    let mut file = Vec::with_capacity(
        usize::try_from(header_size)
            .unwrap_or(usize::MAX)
            .saturating_add(usize::try_from(image_size).unwrap_or(usize::MAX)),
    );
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&(header_size + image_size).to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&header_size.to_le_bytes());
    file.extend_from_slice(&40u32.to_le_bytes());
    file.extend_from_slice(&width.to_le_bytes());
    file.extend_from_slice(&height.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&24u16.to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&image_size.to_le_bytes());
    file.extend_from_slice(&2835u32.to_le_bytes());
    file.extend_from_slice(&2835u32.to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(pixels);
    file
}

#[cfg(windows)]
/// # Errors
///
/// Returns an error when paste is not allowed or the input backend refuses the
/// action.
pub fn perform(action: &ElementAction, handle: isize, allow_paste: bool) -> Result<(), String> {
    if matches!(action, ElementAction::PasteClipboard { .. }) && !allow_paste {
        return Err("paste through the model is not enabled".into());
    }
    let window: Hwnd =
        std::ptr::with_exposed_provenance_mut(usize::try_from(handle).unwrap_or_default());
    let Some(rect) = window_rect(window) else {
        return Err("the window is gone".into());
    };
    let x = rect.left.midpoint(rect.right);
    let y = rect.top.midpoint(rect.bottom);
    let mut enigo = input_backend()?;
    match action {
        ElementAction::Hover { .. } => {
            move_cursor(&mut enigo, x, y)?;
        }
        ElementAction::Click { .. } | ElementAction::Focus { .. } => {
            focus_window(window);
            click(&mut enigo, x, y, Button::Left)?;
        }
        ElementAction::RightClick { .. } => {
            click(&mut enigo, x, y, Button::Right)?;
        }
        ElementAction::Scroll { notches, .. } => {
            move_cursor(&mut enigo, x, y)?;
            enigo
                .scroll(-*notches, Axis::Vertical)
                .map_err(|_| "the scroll was not delivered".to_string())?;
        }
        ElementAction::PasteClipboard { .. } => {
            if focus_window(window) == 0 {
                return Err("could not focus the window for the paste".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(80));
            press(&mut enigo, Key::Control, Direction::Press)?;
            press(&mut enigo, Key::Unicode('v'), Direction::Click)?;
            press(&mut enigo, Key::Control, Direction::Release)?;
        }
    }
    Ok(())
}

/// Creates the synthetic-input backend for one action.
#[cfg(windows)]
fn input_backend() -> Result<Enigo, String> {
    Enigo::new(&Settings::default()).map_err(|_| "the input backend is unavailable".to_string())
}

#[cfg(windows)]
fn click(enigo: &mut Enigo, x: i32, y: i32, button: Button) -> Result<(), String> {
    move_cursor(enigo, x, y)?;
    enigo
        .button(button, Direction::Click)
        .map_err(|_| "the click was not delivered".to_string())
}

#[cfg(windows)]
fn press(enigo: &mut Enigo, key: Key, direction: Direction) -> Result<(), String> {
    enigo
        .key(key, direction)
        .map_err(|_| "the keystroke was not delivered".to_string())
}

#[cfg(windows)]
fn window_rect(window: Hwnd) -> Option<Rect> {
    let mut rect = Rect::default();
    // SAFETY: `rect` is a writable out-parameter and `window` is a handle the caller
    // obtained from the OS; `GetWindowRect` reports failure through its return value.
    if unsafe { GetWindowRect(window, std::ptr::from_mut(&mut rect)) } == 0 {
        return None;
    }
    Some(rect)
}

#[cfg(windows)]
fn move_cursor(enigo: &mut Enigo, x: i32, y: i32) -> Result<(), String> {
    enigo
        .move_mouse(x, y, Coordinate::Abs)
        .map_err(|_| "could not move the pointer".to_string())
}

#[cfg(windows)]
fn focus_window(window: Hwnd) -> Bool {
    // SAFETY: `window` is a top-level window handle supplied by the caller; the call
    // takes no pointers and has no memory-safety preconditions.
    unsafe { SetForegroundWindow(window) }
}

#[cfg(windows)]
fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or_default().to_string()
}

#[cfg(windows)]
mod ffi {
    pub(crate) type Bool = i32;
    pub(crate) type Hwnd = *mut core::ffi::c_void;
    #[repr(C)]
    pub(crate) struct Lparam(pub(crate) isize);
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    pub(crate) struct Rect {
        pub(crate) left: i32,
        pub(crate) top: i32,
        pub(crate) right: i32,
        pub(crate) bottom: i32,
    }

    #[link(name = "user32")]
    // SAFETY: Every declaration matches the documented Win32 C ABI; call sites pass
    // valid window handles and initialized out-parameters with their exact lengths.
    extern "system" {
        pub(crate) fn EnumWindows(
            callback: Option<extern "system" fn(Hwnd, Lparam) -> Bool>,
            state: Lparam,
        ) -> Bool;
        pub(crate) fn IsWindowVisible(window: Hwnd) -> Bool;
        pub(crate) fn GetWindowTextW(window: Hwnd, buffer: *mut u16, maximum: i32) -> i32;
        pub(crate) fn GetWindowRect(window: Hwnd, rect: *mut Rect) -> Bool;
        pub(crate) fn GetForegroundWindow() -> Hwnd;
        pub(crate) fn SetForegroundWindow(window: Hwnd) -> Bool;
    }
}

#[cfg(windows)]
use ffi::{
    Bool, EnumWindows, GetForegroundWindow, GetWindowRect, GetWindowTextW, Hwnd, IsWindowVisible,
    Lparam, Rect, SetForegroundWindow,
};

#[cfg(not(windows))]
/// # Errors
///
/// Always fails on non-Windows targets: the desktop backend is Windows-only.
pub fn capture(
    _include_screenshot: bool,
) -> Result<(Observation, CaptureHandles, Option<Vec<u8>>), String> {
    Err(
        "the desktop-control backend is compiled for Windows; this build has \
         the decision layer only"
            .into(),
    )
}

#[cfg(not(windows))]
/// # Errors
///
/// Always fails on non-Windows targets: the desktop backend is Windows-only.
pub fn perform(_action: &ElementAction, _handle: isize, _allow_paste: bool) -> Result<(), String> {
    Err("the desktop-control backend is compiled for Windows".into())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn bmp_bytes_writes_a_24_bit_header_and_appends_the_pixels() {
        let pixels = vec![1u8, 2, 3, 4, 5, 6, 7, 8];
        let file = bmp_bytes(&pixels, 1, 2);

        assert_eq!(file[0], b'B');
        assert_eq!(file[1], b'M');
        // File size, reserved word and pixel offset.
        assert_eq!(u32::from_le_bytes(file[2..6].try_into().unwrap()), 54 + 8);
        assert_eq!(u32::from_le_bytes(file[6..10].try_into().unwrap()), 0);
        assert_eq!(u32::from_le_bytes(file[10..14].try_into().unwrap()), 54);
        // DIB header: size, dimensions, planes, depth and compression.
        assert_eq!(u32::from_le_bytes(file[14..18].try_into().unwrap()), 40);
        assert_eq!(i32::from_le_bytes(file[18..22].try_into().unwrap()), 1);
        assert_eq!(i32::from_le_bytes(file[22..26].try_into().unwrap()), 2);
        assert_eq!(u16::from_le_bytes(file[26..28].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(file[28..30].try_into().unwrap()), 24);
        assert_eq!(u32::from_le_bytes(file[30..34].try_into().unwrap()), 0);
        // Image size, resolution and palette counts.
        assert_eq!(u32::from_le_bytes(file[34..38].try_into().unwrap()), 8);
        assert_eq!(u32::from_le_bytes(file[38..42].try_into().unwrap()), 2835);
        assert_eq!(u32::from_le_bytes(file[42..46].try_into().unwrap()), 2835);
        assert_eq!(u32::from_le_bytes(file[46..50].try_into().unwrap()), 0);
        assert_eq!(u32::from_le_bytes(file[50..54].try_into().unwrap()), 0);
        assert_eq!(&file[54..], pixels.as_slice());
    }

    #[test]
    fn bmp_bytes_pads_each_scan_line_to_a_four_byte_boundary() {
        // A 3-pixel-wide 24-bit row is 9 bytes and is padded to 12.
        let file = bmp_bytes(&[0u8; 12], 3, 1);
        assert_eq!(u32::from_le_bytes(file[34..38].try_into().unwrap()), 12);
        assert_eq!(file.len(), 54 + 12);
    }

    #[test]
    fn truncate_chars_keeps_text_at_or_below_the_limit() {
        assert_eq!(truncate_chars("", 3), "");
        assert_eq!(truncate_chars("short", 10), "short");
        assert_eq!(truncate_chars("exact", 5), "exact");
        assert_eq!(truncate_chars("héllo", 5), "héllo");
    }

    #[test]
    fn truncate_chars_never_splits_a_multibyte_character() {
        // `max` is a byte index once the text is longer than `max` characters;
        // the loop backs off to the previous character boundary.
        assert_eq!(truncate_chars("héllo", 2), "h");
        assert_eq!(truncate_chars("héllo", 3), "hé");
        assert_eq!(truncate_chars("a🚀b", 2), "a");
        assert_eq!(truncate_chars("abc", 0), "");
    }

    #[test]
    fn perform_reports_a_window_that_is_gone() {
        let error = perform(&ElementAction::Click { index: 0 }, 0, false).unwrap_err();
        assert_eq!(error, "the window is gone");
        let error = perform(&ElementAction::Hover { index: 0 }, 0, false).unwrap_err();
        assert_eq!(error, "the window is gone");
    }

    #[test]
    fn perform_refuses_paste_before_touching_the_window() {
        let error = perform(&ElementAction::PasteClipboard { index: 0 }, 0, false).unwrap_err();
        assert_eq!(error, "paste through the model is not enabled");
    }

    #[test]
    fn capture_enumerates_the_desktop_without_touching_input() {
        // Read-only enumeration: `EnumWindows` runs the `on_window` callback over the
        // current desktop and the test asserts the documented observation shape. It
        // moves no pointer and injects no input.
        let (observation, handles, screenshot) = capture(false).expect("enumerate the desktop");

        assert!(screenshot.is_none(), "no screenshot was requested");
        assert_eq!(
            handles.handles.len(),
            observation.elements.len(),
            "every captured window keeps its handle and its observed element"
        );
        for (index, element) in &observation.elements {
            assert_eq!(*index, element.index);
            assert_eq!(element.role, "window");
            assert!(element.actionable);
            assert_ne!(element.label.len(), 0);
            assert!(element.label.chars().count() <= 120);
        }
    }

    #[test]
    fn desktop_capture_returns_a_well_formed_bmp_or_a_documented_error() {
        // Pixel content depends on the visible desktop, so the test asserts the
        // environment-independent contract: a complete BMP on success, or one of the
        // documented errors when no desktop pixels can be read.
        match capture_desktop_bmp() {
            Ok(bmp) => {
                assert!(bmp.starts_with(b"BM"));
                let declared = usize::try_from(u32::from_le_bytes(bmp[2..6].try_into().unwrap()))
                    .unwrap_or(usize::MAX);
                assert_eq!(declared, bmp.len(), "the BMP header covers the whole file");
                assert!(bmp.len() > 54, "the capture carries pixel rows");
            }
            Err(message) => {
                assert!(
                    matches!(
                        message.as_str(),
                        "the desktop has no measurable size"
                            | "could not access the desktop device context"
                            | "the desktop capture returned no pixels"
                    ),
                    "unexpected error: {message}"
                );
            }
        }
    }
}
