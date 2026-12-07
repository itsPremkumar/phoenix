use crate::computer::{ElementAction, Observation, ObservedElement};

#[derive(Debug, Default, Clone)]
pub struct CaptureHandles {
    pub handles: Vec<isize>,
}

#[cfg(windows)]
pub fn capture(
    include_screenshot: bool,
) -> Result<(Observation, CaptureHandles, Option<Vec<u8>>), String> {
    struct State {
        handles: Vec<isize>,
        elements: Vec<ObservedElement>,
    }
    // SAFETY: C callback ABI: `EnumWindows` invokes this synchronously with the
    // `LPARAM` supplied below and a valid window handle; returning 1 continues
    // enumeration.
    unsafe extern "system" fn on_window(window: HWND, state: LPARAM) -> BOOL {
        // SAFETY: `EnumWindows` hands back exactly the `LPARAM` supplied by
        // `capture`, which points to a live `State` for the synchronous call.
        let state = unsafe { &mut *(state.0 as *mut State) };
        // SAFETY: `window` is a valid window handle supplied by `EnumWindows`.
        if unsafe { IsWindowVisible(window) } == 0 {
            return 1;
        }
        let mut title = [0u16; 512];
        // SAFETY: `title` is a writable 512-element buffer and `window` is valid.
        let length = unsafe { GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32) };
        if length <= 0 {
            return 1;
        }
        let text = String::from_utf16_lossy(&title[..length as usize]);
        if text.trim().is_empty() {
            return 1;
        }
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: `rect` is a writable `RECT` and `window` is valid.
        if unsafe { GetWindowRect(window, &mut rect) } == 0 {
            return 1;
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 {
            return 1;
        }
        if rect.left <= -20000 && rect.top <= -20000 {
            return 1;
        }
        state.handles.push(window as isize);
        state.elements.push(ObservedElement {
            index: state.elements.len(),
            role: "window".into(),
            label: truncate_chars(&text, 120),
            actionable: true,
        });
        1
    }
    let mut state = State {
        handles: Vec::new(),
        elements: Vec::new(),
    };
    // SAFETY: `on_window` matches the callback ABI and `state` lives on this stack
    // frame for the whole synchronous enumeration.
    unsafe { EnumWindows(Some(on_window), LPARAM(&mut state as *mut State as isize)) };
    let handles = state.handles;
    let elements = state.elements;

    let sentinel = uuid::Uuid::new_v4().simple().to_string();
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0);
    // SAFETY: `GetForegroundWindow` has no preconditions.
    let foreground = unsafe { GetForegroundWindow() };
    let window = if !foreground.is_null() {
        let mut title = [0u16; 256];
        // SAFETY: `title` is a writable 256-element buffer and `foreground` is a
        // valid window handle.
        let length = unsafe { GetWindowTextW(foreground, title.as_mut_ptr(), 256) };
        if length > 0 {
            String::from_utf16_lossy(&title[..length as usize])
        } else {
            "desktop".into()
        }
    } else {
        "desktop".into()
    };
    let observation = Observation::capture(&sentinel, at, &window, elements);
    let screenshot = if include_screenshot {
        capture_desktop_bmp().map(Some).unwrap_or(None)
    } else {
        None
    };
    Ok((observation, CaptureHandles { handles }, screenshot))
}

#[cfg(windows)]
fn capture_desktop_bmp() -> Result<Vec<u8>, String> {
    // SAFETY: `GetSystemMetrics` has no pointer preconditions.
    let screen_width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    // SAFETY: `GetSystemMetrics` has no pointer preconditions.
    let screen_height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    if screen_width <= 0 || screen_height <= 0 {
        return Err("the desktop has no measurable size".into());
    }
    // SAFETY: `GetDC` has no pointer preconditions; a null window requests the
    // desktop context and the result is checked for null next.
    let desktop = unsafe { GetDC(HWND::default()) };
    if desktop.is_null() {
        return Err("could not access the desktop device context".into());
    }
    // SAFETY: `desktop` is a live device context; the memory DC is compatible with it.
    let memory = unsafe { CreateCompatibleDC(desktop) };
    // SAFETY: `desktop` is live; the bitmap is created compatible with it at the
    // measured screen size.
    let bitmap = unsafe { CreateCompatibleBitmap(desktop, screen_width, screen_height) };
    // SAFETY: `memory` is a live DC and `bitmap` is a valid bitmap; the previous object
    // is restored below.
    let previous = unsafe { SelectObject(memory, bitmap) };
    // SAFETY: `memory` holds the selected bitmap and `desktop` is the source DC; both
    // are live and the requested rectangle is the bitmap's size.
    let copied = unsafe {
        BitBlt(
            memory,
            0,
            0,
            screen_width,
            screen_height,
            desktop,
            0,
            0,
            SRCCOPY | CAPTUREBLT,
        )
    };
    let mut pixels: Vec<u8> = Vec::new();
    if copied != 0 {
        let mut info = BITMAPINFO {
            bmi_header: BITMAPINFOHEADER {
                bi_size: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                bi_width: screen_width,
                bi_height: -screen_height,
                bi_planes: 1,
                bi_bit_count: 24,
                bi_compression: 0,
                bi_size_image: 0,
                bi_x_pels_per_meter: 0,
                bi_y_pels_per_meter: 0,
                bi_clr_used: 0,
                bi_clr_important: 0,
            },
            bmi_colors: [RGBQUAD {
                rgb_blue: 0,
                rgb_green: 0,
                rgb_red: 0,
                rgb_reserved: 0,
            }],
        };
        let row = ((screen_width as usize * 3 + 3) / 4) * 4;
        let mut buffer = vec![0u8; row * screen_height as usize];
        // SAFETY: `memory`/`bitmap` are live, `info` describes the 24-bit layout, and
        // `buffer` is exactly the destination size for the requested scan lines.
        if unsafe {
            GetDIBits(
                memory,
                bitmap,
                0,
                screen_height as u32,
                buffer.as_mut_ptr().cast(),
                &mut info,
                DIB_RGB_COLORS,
            )
        } != 0
        {
            pixels = buffer;
        }
    }
    // SAFETY: `bitmap` is the object selected above; restoring `previous` releases it
    // from the DC.
    unsafe { SelectObject(memory, previous) };
    // SAFETY: `bitmap` is no longer selected and is deleted exactly once here.
    unsafe { DeleteObject(bitmap) };
    // SAFETY: `memory` is the DC created above and is deleted exactly once here.
    unsafe { DeleteDC(memory) };
    // SAFETY: `desktop` is the DC obtained above and is released exactly once here.
    unsafe { ReleaseDC(HWND::default(), desktop) };
    if pixels.is_empty() {
        return Err("the desktop capture returned no pixels".into());
    }
    Ok(bmp_bytes(pixels, screen_width as u32, screen_height as u32))
}

#[cfg(windows)]
fn bmp_bytes(pixels: Vec<u8>, width: u32, height: u32) -> Vec<u8> {
    let row = ((width as usize * 3 + 3) / 4) * 4;
    let image_size = (row * height as usize) as u32;
    let header_size = 14u32 + 40u32;
    let mut file = Vec::with_capacity(header_size as usize + image_size as usize);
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
    file.extend_from_slice(&pixels);
    file
}

#[cfg(windows)]
pub fn perform(action: &ElementAction, handle: isize, allow_paste: bool) -> Result<(), String> {
    if matches!(action, ElementAction::PasteClipboard { .. }) && !allow_paste {
        return Err("paste through the model is not enabled".into());
    }
    let window: HWND = handle as *mut core::ffi::c_void;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `handle` is an HWND produced by `capture` from a live top-level window
    // and `rect` is a valid out-parameter.
    if unsafe { GetWindowRect(window, &mut rect) } == 0 {
        return Err("the window is gone".into());
    }
    let x = (rect.left + rect.right) / 2;
    let y = (rect.top + rect.bottom) / 2;
    match action {
        ElementAction::Hover { .. } => {
            // SAFETY: `SetCursorPos` has no pointer preconditions.
            if unsafe { SetCursorPos(x, y) } == 0 {
                return Err("could not move the pointer".into());
            }
        }
        ElementAction::Click { .. } | ElementAction::Focus { .. } => {
            // SAFETY: `window` is the live HWND supplied by the caller.
            if unsafe { SetForegroundWindow(window) } == 0 {}
            send_mouse(x, y, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)?;
        }
        ElementAction::RightClick { .. } => {
            send_mouse(x, y, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)?;
        }
        ElementAction::Scroll { notches, .. } => {
            // SAFETY: `SetCursorPos` has no pointer preconditions.
            if unsafe { SetCursorPos(x, y) } == 0 {
                return Err("could not move the pointer".into());
            }
            let input = INPUT {
                type_: INPUT_MOUSE,
                anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouse_data: (-*notches) * WHEEL_DELTA,
                        dw_flags: MOUSEEVENTF_WHEEL,
                        time: 0,
                        dw_extra_info: 0,
                    },
                },
            };
            // SAFETY: `input` is fully initialized on this stack frame and the
            // pointer/length pair passed to `SendInput` describes exactly it.
            if unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) } != 1 {
                return Err("the scroll was not delivered".into());
            }
        }
        ElementAction::PasteClipboard { .. } => {
            // SAFETY: `window` is the live HWND supplied by the caller.
            if unsafe { SetForegroundWindow(window) } == 0 {
                return Err("could not focus the window for the paste".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(80));
            send_key(0x11, true)?;
            send_key(0x56, true)?;
            send_key(0x56, false)?;
            send_key(0x11, false)?;
        }
    }
    Ok(())
}

#[cfg(windows)]
fn send_mouse(x: i32, y: i32, down: u32, up: u32) -> Result<(), String> {
    // SAFETY: `SetCursorPos` has no pointer preconditions.
    if unsafe { SetCursorPos(x, y) } == 0 {
        return Err("could not move the pointer".into());
    }
    let press = INPUT {
        type_: INPUT_MOUSE,
        anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouse_data: 0,
                dw_flags: down | MOUSEEVENTF_ABSOLUTE,
                time: 0,
                dw_extra_info: 0,
            },
        },
    };
    let release = INPUT {
        type_: INPUT_MOUSE,
        anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouse_data: 0,
                dw_flags: up,
                time: 0,
                dw_extra_info: 0,
            },
        },
    };
    let inputs = [press, release];
    // SAFETY: Both `INPUT` values are fully initialized on this stack frame and the
    // pointer/length pair passed to `SendInput` describes exactly those two elements.
    let delivered = unsafe { SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
    if delivered != 2 {
        return Err("the click was not delivered".into());
    }
    Ok(())
}

#[cfg(windows)]
fn send_key(virtual_key: u16, down: bool) -> Result<(), String> {
    // SAFETY: The `INPUT` is fully initialized on this stack frame; the pointer/length
    // pair passed to `SendInput` describes exactly that one element.
    unsafe {
        let input = INPUT {
            type_: INPUT_KEYBOARD,
            anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    w_vk: virtual_key,
                    w_scan: 0,
                    dw_flags: if down { 0 } else { KEYEVENTF_KEYUP },
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        };
        if SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) != 1 {
            return Err("the keystroke was not delivered".into());
        }
        Ok(())
    }
}

#[cfg(windows)]
fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

#[cfg(windows)]
mod ffi {
    pub type BOOL = i32;
    pub type HWND = *mut core::ffi::c_void;
    pub type HDC = *mut core::ffi::c_void;
    pub type HBITMAP = *mut core::ffi::c_void;
    pub type HGDIOBJ = *mut core::ffi::c_void;
    #[repr(C)]
    pub struct LPARAM(pub isize);
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    pub struct RECT {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct RGBQUAD {
        pub rgb_blue: u8,
        pub rgb_green: u8,
        pub rgb_red: u8,
        pub rgb_reserved: u8,
    }
    #[repr(C)]
    pub struct BITMAPINFOHEADER {
        pub bi_size: u32,
        pub bi_width: i32,
        pub bi_height: i32,
        pub bi_planes: u16,
        pub bi_bit_count: u16,
        pub bi_compression: u32,
        pub bi_size_image: u32,
        pub bi_x_pels_per_meter: i32,
        pub bi_y_pels_per_meter: i32,
        pub bi_clr_used: u32,
        pub bi_clr_important: u32,
    }
    #[repr(C)]
    pub struct BITMAPINFO {
        pub bmi_header: BITMAPINFOHEADER,
        pub bmi_colors: [RGBQUAD; 1],
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct MOUSEINPUT {
        pub dx: i32,
        pub dy: i32,
        pub mouse_data: i32,
        pub dw_flags: u32,
        pub time: u32,
        pub dw_extra_info: usize,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct KEYBDINPUT {
        pub w_vk: u16,
        pub w_scan: u16,
        pub dw_flags: u32,
        pub time: u32,
        pub dw_extra_info: usize,
    }
    #[repr(C)]
    pub union INPUT_0 {
        pub mi: MOUSEINPUT,
        pub ki: KEYBDINPUT,
    }
    #[repr(C)]
    pub struct INPUT {
        pub type_: u32,
        pub anonymous: INPUT_0,
    }

    pub const SM_CXSCREEN: i32 = 0;
    pub const SM_CYSCREEN: i32 = 1;
    pub const SRCCOPY: u32 = 0x00CC_0020;
    pub const CAPTUREBLT: u32 = 0x4000_0000;
    pub const DIB_RGB_COLORS: u32 = 0;
    pub const INPUT_MOUSE: u32 = 0;
    pub const INPUT_KEYBOARD: u32 = 1;
    pub const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
    pub const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
    pub const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
    pub const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
    pub const MOUSEEVENTF_WHEEL: u32 = 0x0800;
    pub const MOUSEEVENTF_ABSOLUTE: u32 = 0x8000;
    pub const KEYEVENTF_KEYUP: u32 = 0x0002;
    pub const WHEEL_DELTA: i32 = 120;

    #[link(name = "user32")]
    // SAFETY: Every declaration matches the documented Win32 C ABI; call sites pass
    // valid handles, initialized structures and buffers with their exact lengths.
    extern "system" {
        pub fn EnumWindows(
            callback: Option<unsafe extern "system" fn(HWND, LPARAM) -> BOOL>,
            state: LPARAM,
        ) -> BOOL;
        pub fn IsWindowVisible(window: HWND) -> BOOL;
        pub fn GetWindowTextW(window: HWND, buffer: *mut u16, maximum: i32) -> i32;
        pub fn GetWindowRect(window: HWND, rect: *mut RECT) -> BOOL;
        pub fn GetForegroundWindow() -> HWND;
        pub fn SetForegroundWindow(window: HWND) -> BOOL;
        pub fn SetCursorPos(x: i32, y: i32) -> BOOL;
        pub fn SendInput(count: u32, inputs: *const INPUT, size: i32) -> u32;
        pub fn GetSystemMetrics(index: i32) -> i32;
        pub fn GetDC(window: HWND) -> HDC;
        pub fn ReleaseDC(window: HWND, context: HDC) -> i32;
    }
    #[link(name = "gdi32")]
    // SAFETY: Every declaration matches the documented GDI C ABI; call sites pass
    // valid device-context/bitmap handles and buffers with their exact lengths.
    extern "system" {
        pub fn CreateCompatibleDC(context: HDC) -> HDC;
        pub fn DeleteDC(context: HDC) -> BOOL;
        pub fn CreateCompatibleBitmap(context: HDC, width: i32, height: i32) -> HBITMAP;
        pub fn SelectObject(context: HDC, object: HGDIOBJ) -> HGDIOBJ;
        pub fn DeleteObject(object: HGDIOBJ) -> BOOL;
        pub fn BitBlt(
            target: HDC,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            source: HDC,
            source_x: i32,
            source_y: i32,
            operation: u32,
        ) -> BOOL;
        pub fn GetDIBits(
            context: HDC,
            bitmap: HBITMAP,
            start: u32,
            lines: u32,
            buffer: *mut u8,
            info: *mut BITMAPINFO,
            usage: u32,
        ) -> i32;
    }
}

#[cfg(windows)]
use ffi::*;

#[cfg(not(windows))]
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
pub fn perform(_action: &ElementAction, _handle: isize, _allow_paste: bool) -> Result<(), String> {
    Err("the desktop-control backend is compiled for Windows".into())
}
