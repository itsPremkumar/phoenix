//! The Windows desktop backend for computer control.
//!
//! This module is the *address half* of [`crate::computer`]: it captures what
//! is on screen (the observation) and performs the input a resolved dispatch
//! allows — and it is the only place in the computer-control stack where a
//! coordinate, a window handle or a keystroke exists. The decision layer in
//! `computer.rs` never sees one, so the model can never name one.
//!
//! The element granularity is the **visible top-level window**: every element
//! the observation numbers is a real on-screen window with a title and a
//! rectangle, re-resolved from a fresh capture at dispatch time. The action
//! set is exactly the decision layer's — hover, click, right-click, focus,
//! scroll and paste-the-operator's-clipboard — there is deliberately no
//! `type` and no raw `key`: nothing the model writes can become keystrokes,
//! only the operator's own clipboard can, and only when the policy allows it.
//!
//! A capture can also return a full-desktop screenshot as BMP bytes; the
//! vision tool accepts `image/bmp`, so the model may look before it acts.
//!
//! Windows-only. Other platforms keep the (fully tested) decision layer and
//! report that no backend is compiled in.

use crate::computer::{ElementAction, Observation, ObservedElement};

/// The window handles of the *same capture* an observation came from. Kept
/// beside the observation, never inside it: the observation is data for the
/// model, the handles are addresses for the platform.
#[derive(Debug, Default, Clone)]
pub struct CaptureHandles {
    /// HWND (as isize) per element index, from the capture pass.
    pub handles: Vec<isize>,
}

/// Capture the current desktop state: one element per visible top-level
/// window, plus optional BMP bytes of the whole desktop.
#[cfg(windows)]
pub fn capture(
    include_screenshot: bool,
) -> Result<(Observation, CaptureHandles, Option<Vec<u8>>), String> {
    unsafe {
        let mut handles: Vec<isize> = Vec::new();
        let mut elements: Vec<ObservedElement> = Vec::new();
        // EnumWindows gives us every top-level window; we keep the visible,
        // titled ones, front-to-back order as the OS reports them.
        struct State {
            handles: Vec<isize>,
            elements: Vec<ObservedElement>,
        }
        let mut state = State {
            handles: Vec::new(),
            elements: Vec::new(),
        };
        unsafe extern "system" fn on_window(window: HWND, state: LPARAM) -> BOOL {
            let state = &mut *(state.0 as *mut State);
            if IsWindowVisible(window) == 0 {
                return 1;
            }
            let mut title = [0u16; 512];
            let length = GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32);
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
            if GetWindowRect(window, &mut rect) == 0 {
                return 1;
            }
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            if width <= 0 || height <= 0 {
                return 1;
            }
            // Minimized windows live at (-32000, -32000); they are not on screen.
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
        EnumWindows(Some(on_window), LPARAM(&mut state as *mut State as isize));
        handles = state.handles;
        elements = state.elements;

        let sentinel = uuid::Uuid::new_v4().simple().to_string();
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis() as i64)
            .unwrap_or(0);
        let foreground = GetForegroundWindow();
        let window = if !foreground.is_null() {
            let mut title = [0u16; 256];
            let length = GetWindowTextW(foreground, title.as_mut_ptr(), 256);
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
}

/// Capture the whole desktop as 24-bit BMP bytes via GDI.
#[cfg(windows)]
unsafe fn capture_desktop_bmp() -> Result<Vec<u8>, String> {
    unsafe {
        let screen_width = GetSystemMetrics(SM_CXSCREEN);
        let screen_height = GetSystemMetrics(SM_CYSCREEN);
        if screen_width <= 0 || screen_height <= 0 {
            return Err("the desktop has no measurable size".into());
        }
        let desktop = GetDC(HWND::default());
        if desktop.is_null() {
            return Err("could not access the desktop device context".into());
        }
        let memory = CreateCompatibleDC(desktop);
        let bitmap = CreateCompatibleBitmap(desktop, screen_width, screen_height);
        let previous = SelectObject(memory, bitmap);
        let copied = BitBlt(
            memory,
            0,
            0,
            screen_width,
            screen_height,
            desktop,
            0,
            0,
            SRCCOPY | CAPTUREBLT,
        );
        let mut pixels: Vec<u8> = Vec::new();
        if copied != 0 {
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: screen_width,
                    biHeight: -screen_height, // top-down rows
                    biPlanes: 1,
                    biBitCount: 24,
                    biCompression: 0,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [RGBQUAD {
                    rgbBlue: 0,
                    rgbGreen: 0,
                    rgbRed: 0,
                    rgbReserved: 0,
                }],
            };
            let row = ((screen_width as usize * 3 + 3) / 4) * 4;
            let mut buffer = vec![0u8; row * screen_height as usize];
            if GetDIBits(
                memory,
                bitmap,
                0,
                screen_height as u32,
                buffer.as_mut_ptr().cast(),
                &mut info,
                DIB_RGB_COLORS,
            ) != 0
            {
                pixels = buffer;
            }
        }
        SelectObject(memory, previous);
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(HWND::default(), desktop);
        if pixels.is_empty() {
            return Err("the desktop capture returned no pixels".into());
        }
        Ok(bmp_bytes(pixels, screen_width as u32, screen_height as u32))
    }
}

/// Wrap raw 24-bit top-down BGR rows (rows padded to 4 bytes) in a BMP file.
fn bmp_bytes(pixels: Vec<u8>, width: u32, height: u32) -> Vec<u8> {
    let row = ((width as usize * 3 + 3) / 4) * 4;
    let image_size = (row * height as usize) as u32;
    let header_size = 14u32 + 40u32;
    let mut file = Vec::with_capacity(header_size as usize + image_size as usize);
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&(header_size + image_size).to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&header_size.to_le_bytes());
    // BITMAPINFOHEADER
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

/// Perform a resolved action against a window handle from the *fresh*
/// capture. The address is computed here, from the fresh rectangle only.
#[cfg(windows)]
pub fn perform(action: &ElementAction, handle: isize, allow_paste: bool) -> Result<(), String> {
    if matches!(action, ElementAction::PasteClipboard { .. }) && !allow_paste {
        return Err("paste through the model is not enabled".into());
    }
    unsafe {
        let window: HWND = handle as *mut core::ffi::c_void;
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(window, &mut rect) == 0 {
            return Err("the window is gone".into());
        }
        let x = (rect.left + rect.right) / 2;
        let y = (rect.top + rect.bottom) / 2;
        match action {
            ElementAction::Hover { .. } => {
                if SetCursorPos(x, y) == 0 {
                    return Err("could not move the pointer".into());
                }
            }
            ElementAction::Click { .. } | ElementAction::Focus { .. } => {
                // Focus rides a real click on the element: synthetic focus
                // without input is invisible to most applications.
                if SetForegroundWindow(window) == 0 {
                    // A refusal of foreground is common for background
                    // windows; the click still lands where the window is.
                }
                send_mouse(x, y, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)?;
            }
            ElementAction::RightClick { .. } => {
                send_mouse(x, y, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)?;
            }
            ElementAction::Scroll { notches, .. } => {
                if SetCursorPos(x, y) == 0 {
                    return Err("could not move the pointer".into());
                }
                let input = INPUT {
                    type_: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx: 0,
                            dy: 0,
                            mouseData: (-*notches) * WHEEL_DELTA,
                            dwFlags: MOUSEEVENTF_WHEEL,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                };
                if SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) != 1 {
                    return Err("the scroll was not delivered".into());
                }
            }
            ElementAction::PasteClipboard { .. } => {
                if SetForegroundWindow(window) == 0 {
                    return Err("could not focus the window for the paste".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(80));
                send_key(0x11, true)?; // Ctrl
                send_key(0x56, true)?; // V
                send_key(0x56, false)?;
                send_key(0x11, false)?;
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
unsafe fn send_mouse(x: i32, y: i32, down: u32, up: u32) -> Result<(), String> {
    unsafe {
        if SetCursorPos(x, y) == 0 {
            return Err("could not move the pointer".into());
        }
        let press = INPUT {
            type_: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: 0,
                    dwFlags: down | MOUSEEVENTF_ABSOLUTE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let release = INPUT {
            type_: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: 0,
                    dwFlags: up,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let inputs = [press, release];
        let delivered = SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
        if delivered != 2 {
            return Err("the click was not delivered".into());
        }
        Ok(())
    }
}

#[cfg(windows)]
unsafe fn send_key(virtual_key: u16, down: bool) -> Result<(), String> {
    unsafe {
        let input = INPUT {
            type_: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: virtual_key,
                    wScan: 0,
                    dwFlags: if down { 0 } else { KEYEVENTF_KEYUP },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        if SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) != 1 {
            return Err("the keystroke was not delivered".into());
        }
        Ok(())
    }
}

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

// ---- the minimal Win32 surface, declared here so no dependency is added ----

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
        pub rgbBlue: u8,
        pub rgbGreen: u8,
        pub rgbRed: u8,
        pub rgbReserved: u8,
    }
    #[repr(C)]
    pub struct BITMAPINFOHEADER {
        pub biSize: u32,
        pub biWidth: i32,
        pub biHeight: i32,
        pub biPlanes: u16,
        pub biBitCount: u16,
        pub biCompression: u32,
        pub biSizeImage: u32,
        pub biXPelsPerMeter: i32,
        pub biYPelsPerMeter: i32,
        pub biClrUsed: u32,
        pub biClrImportant: u32,
    }
    #[repr(C)]
    pub struct BITMAPINFO {
        pub bmiHeader: BITMAPINFOHEADER,
        pub bmiColors: [RGBQUAD; 1],
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct MOUSEINPUT {
        pub dx: i32,
        pub dy: i32,
        pub mouseData: i32,
        pub dwFlags: u32,
        pub time: u32,
        pub dwExtraInfo: usize,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct KEYBDINPUT {
        pub wVk: u16,
        pub wScan: u16,
        pub dwFlags: u32,
        pub time: u32,
        pub dwExtraInfo: usize,
    }
    #[repr(C)]
    pub union INPUT_0 {
        pub mi: MOUSEINPUT,
        pub ki: KEYBDINPUT,
    }
    #[repr(C)]
    pub struct INPUT {
        pub type_: u32,
        pub Anonymous: INPUT_0,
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

// ---- non-Windows stubs: the decision layer stays, the backend reports absent ----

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
