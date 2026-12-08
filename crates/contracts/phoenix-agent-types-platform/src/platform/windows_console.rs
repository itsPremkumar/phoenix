#[cfg(windows)]
#[derive(Clone, Copy)]
struct OriginalConsole {
    output_mode: u32,
}

#[cfg(windows)]
static ORIGINAL: std::sync::OnceLock<OriginalConsole> = std::sync::OnceLock::new();

#[cfg(windows)]
mod winapi {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;

    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;

    type Handle = *mut c_void;

    // SAFETY: These are the documented Win32 console entry points; every call site
    // below passes a standard-stream handle and valid out-parameters.
    unsafe extern "system" {
        #[link_name = "GetConsoleMode"]
        fn get_console_mode(handle: Handle, mode: *mut u32) -> i32;
        #[link_name = "SetConsoleMode"]
        fn set_console_mode(handle: Handle, mode: u32) -> i32;
        #[cfg(test)]
        #[link_name = "GetConsoleOutputCP"]
        fn get_console_output_cp() -> u32;
        #[cfg(test)]
        #[link_name = "GetConsoleCP"]
        fn get_console_cp() -> u32;
    }

    pub(crate) fn stdout_handle() -> Handle {
        // `AsRawHandle for Stdout` is std's safe wrapper around
        // `GetStdHandle(STD_OUTPUT_HANDLE)`.
        std::io::stdout().as_raw_handle()
    }

    pub(crate) fn output_mode(handle: Handle) -> Option<u32> {
        let mut mode = 0;
        // SAFETY: `mode` is a live `u32` out-parameter; `handle` is used only for this
        // console query and `GetConsoleMode` writes at most one `u32` into it.
        let ok = unsafe { get_console_mode(handle, std::ptr::from_mut(&mut mode)) };
        (ok != 0).then_some(mode)
    }

    pub(crate) fn set_output_mode(handle: Handle, mode: u32) -> bool {
        // SAFETY: `SetConsoleMode` only consumes the handle and a plain mode value.
        unsafe { set_console_mode(handle, mode) != 0 }
    }

    #[cfg(test)]
    pub(crate) fn output_codepage() -> u32 {
        // SAFETY: `GetConsoleOutputCP` takes no arguments and has no preconditions.
        unsafe { get_console_output_cp() }
    }

    #[cfg(test)]
    pub(crate) fn input_codepage() -> u32 {
        // SAFETY: `GetConsoleCP` takes no arguments and has no preconditions.
        unsafe { get_console_cp() }
    }

    pub(crate) const fn enable_vt() -> u32 {
        ENABLE_VIRTUAL_TERMINAL_PROCESSING
    }
}

pub fn init() {
    #[cfg(windows)]
    {
        let handle = winapi::stdout_handle();
        let Some(original_mode) = winapi::output_mode(handle) else {
            return;
        };
        let _ = ORIGINAL.set(OriginalConsole {
            output_mode: original_mode,
        });
        let _ = winapi::set_output_mode(handle, original_mode | winapi::enable_vt());
    }
}

pub fn restore() {
    #[cfg(windows)]
    {
        let Some(original) = ORIGINAL.get() else {
            return;
        };
        let handle = winapi::stdout_handle();
        let Some(current) = winapi::output_mode(handle) else {
            return;
        };
        if current & winapi::enable_vt() != 0 && original.output_mode & winapi::enable_vt() == 0 {
            let _ = winapi::set_output_mode(handle, current & !winapi::enable_vt());
        }
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    struct ConsoleRestoreOnPanic;
    impl Drop for ConsoleRestoreOnPanic {
        fn drop(&mut self) {
            restore();
        }
    }

    #[test]
    fn init_preserves_codepages_and_restores_vt() {
        let handle = winapi::stdout_handle();
        let Some(original_mode) = winapi::output_mode(handle) else {
            let before = (winapi::output_codepage(), winapi::input_codepage());
            init();
            assert_eq!(
                (winapi::output_codepage(), winapi::input_codepage()),
                before,
                "a non-console stdout must not be prepared"
            );
            return;
        };
        let original_output_cp = winapi::output_codepage();
        let original_input_cp = winapi::input_codepage();

        let _console_restore = ConsoleRestoreOnPanic;

        init();
        assert_eq!(winapi::output_codepage(), original_output_cp);
        assert_eq!(winapi::input_codepage(), original_input_cp);
        let mode = winapi::output_mode(handle).expect("the console mode");
        assert_ne!(
            mode & winapi::enable_vt(),
            0,
            "the VT bit rides the output mode: {mode:#x}"
        );

        restore();
        assert_eq!(
            winapi::output_codepage(),
            original_output_cp,
            "the output codepage stays unchanged"
        );
        assert_eq!(
            winapi::input_codepage(),
            original_input_cp,
            "the input codepage stays unchanged"
        );
        let back = winapi::output_mode(handle).expect("the console mode");
        assert_eq!(
            back & winapi::enable_vt(),
            original_mode & winapi::enable_vt(),
            "the restore hands back the original mode's VT state"
        );
    }
}

#[cfg(all(test, not(windows)))]
mod portable_tests {
    use super::*;

    #[test]
    fn the_no_windows_arms_are_no_ops() {
        init();
        restore();
    }
}
